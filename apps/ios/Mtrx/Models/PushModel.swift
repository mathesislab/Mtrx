import Foundation
import MtrxFFI
import UIKit
import UserNotifications

/// iOS's side of push notifications, as the app uses it.
@MainActor
protocol PushSystem {
    /// Whether the user allows notifications; nil if never asked.
    func allowed() async -> Bool?
    /// Ask; whether they do.
    func ask() async -> Bool
    /// Ask Apple for the device token: `PushModel.received` or `failed`
    /// follows.
    func register()
    func unregister()
    /// Clear the notifications of these rooms.
    func clear(rooms: Set<String>)
    func clearAll()
    /// The number on the app's icon.
    func setBadge(_ count: Int)
}

/// Push notifications on this iPhone: with a session open and the Settings
/// switch on, asks for permission and Apple for a device token, and has the
/// account's server push to it through our relay (push-relay/). Changes run
/// one after another.
@MainActor
final class PushModel: ObservableObject {
    enum State: Equatable {
        /// Turned off here, or not signed in.
        case off
        /// Not allowed in iOS's Settings.
        case denied
        case registering
        case registered
        case failed(String)
    }

    /// The Settings switch; kept at sign-out.
    @Published private(set) var enabled: Bool
    @Published private(set) var state = State.off

    static let gateway = "https://mtrx-push.mathesislab.workers.dev/_matrix/push/v1/notify"

    private let system: PushSystem
    private let defaults: UserDefaults
    /// The relay's name for this build (`PushEnvironment`).
    private let appId: String
    private var session: Session?
    /// The last change; the next waits for it.
    private var change: Task<Void, Never>?
    private var badge: Int?
    private static let enabledKey = "push"
    private static let tokenKey = "pushToken"

    init(system: PushSystem, defaults: UserDefaults = .standard, appId: String = PushEnvironment.appId) {
        self.system = system
        self.defaults = defaults
        self.appId = appId
        enabled = defaults.object(forKey: Self.enabledKey) as? Bool ?? true
    }

    /// The token the server pushes to (the pusher's pushkey).
    private var token: String? {
        get { defaults.string(forKey: Self.tokenKey) }
        set { defaults.set(newValue, forKey: Self.tokenKey) }
    }

    /// A session opened, restored or signed in.
    @discardableResult
    func opened(_ session: Session) -> Task<Void, Never> {
        self.session = session
        return then { await $0.register() }
    }

    /// The app is in front again: notifications may have been allowed, or
    /// not, in iOS's Settings; and a failure is tried again.
    @discardableResult
    func refresh() -> Task<Void, Never> {
        then { model in
            guard let allowed = await model.system.allowed() else { return }
            switch model.state {
            case .denied, .failed: await model.register()
            case .registered, .registering:
                if !allowed { await model.register() }
            case .off: break
            }
        }
    }

    /// The Settings switch.
    @discardableResult
    func setEnabled(_ on: Bool) -> Task<Void, Never> {
        enabled = on
        defaults.set(on, forKey: Self.enabledKey)
        return then { model in
            if model.enabled {
                await model.register()
            } else {
                await model.stop()
            }
        }
    }

    /// Before signing out: no more pushes to this iPhone.
    func closing() async {
        await then { model in
            await model.stop()
            model.session = nil
            model.system.clearAll()
        }.value
    }

    /// The server no longer accepts the session: it has dropped the pusher.
    func forget() {
        session = nil
        token = nil
        state = .off
        system.unregister()
        system.clearAll()
        setBadge(0)
    }

    /// Apple's token for this iPhone; it changes now and then.
    @discardableResult
    func received(_ data: Data) -> Task<Void, Never> {
        let new = data.map { String(format: "%02x", $0) }.joined()
        return then { model in
            guard model.enabled, let session = model.session else { return }
            do {
                if let old = model.token, old != new {
                    try? await session.deletePusher(pushkey: old)
                }
                try await session.setPusher(
                    gatewayUrl: Self.gateway, pushkey: new, appId: model.appId, appName: "Mtrx",
                    deviceName: UIDevice.current.name, lang: Locale.preferredLanguages.first ?? "en")
                model.token = new
                model.state = .registered
            } catch {
                model.state = .failed(errorMessage(error) ?? "The server did not accept it.")
            }
        }
    }

    func failed(_ error: Error) {
        state = .failed(error.localizedDescription)
    }

    /// These rooms were read.
    func clear(rooms: [String]) {
        system.clear(rooms: Set(rooms))
    }

    func setBadge(_ count: Int) {
        guard count != badge else { return }
        badge = count
        system.setBadge(count)
    }

    private func register() async {
        guard enabled, session != nil else { return }
        var allowed = await system.allowed()
        if allowed == nil {
            allowed = await system.ask()
        }
        guard allowed == true else {
            await stop()
            state = .denied
            return
        }
        state = .registering
        system.register()
    }

    private func stop() async {
        if let token, let session {
            // Else the relay tells the server once Apple knows the token is
            // gone.
            try? await session.deletePusher(pushkey: token)
        }
        token = nil
        system.unregister()
        setBadge(0)
        state = .off
    }

    private func then(_ body: @escaping @MainActor (PushModel) async -> Void) -> Task<Void, Never> {
        let previous = change
        let task = Task { @MainActor in
            await previous?.value
            await body(self)
        }
        change = task
        return task
    }
}

/// Which of Apple's push services this build's tokens belong to. A build
/// from Xcode is signed with a profile that says so; one from the App Store
/// or TestFlight has no profile in it.
enum PushEnvironment {
    static let appId = appId(profile: profile)

    static func appId(profile: String?) -> String {
        let app = "org.mathesislab.mtrx"
        guard let profile else { return app }
        let sandbox = profile.range(
            of: #"<key>aps-environment</key>\s*<string>development</string>"#, options: .regularExpression)
        return sandbox == nil ? app : app + ".dev"
    }

    private static var profile: String? {
        guard let url = Bundle.main.url(forResource: "embedded", withExtension: "mobileprovision"),
            let data = try? Data(contentsOf: url)
        else { return nil }
        // A property list inside a binary signature.
        return String(data: data, encoding: .isoLatin1)
    }
}

/// iOS itself.
@MainActor
struct PushCenter: PushSystem {
    private var center: UNUserNotificationCenter { .current() }

    func allowed() async -> Bool? {
        switch await center.notificationSettings().authorizationStatus {
        case .notDetermined: return nil
        case .denied: return false
        default: return true
        }
    }

    func ask() async -> Bool {
        (try? await center.requestAuthorization(options: [.alert, .sound, .badge])) ?? false
    }

    func register() {
        UIApplication.shared.registerForRemoteNotifications()
    }

    func unregister() {
        UIApplication.shared.unregisterForRemoteNotifications()
    }

    func clear(rooms: Set<String>) {
        Task {
            let shown = await center.deliveredNotifications().filter {
                rooms.contains($0.request.content.userInfo["room_id"] as? String ?? "")
            }
            center.removeDeliveredNotifications(withIdentifiers: shown.map(\.request.identifier))
        }
    }

    func clearAll() {
        center.removeAllDeliveredNotifications()
    }

    func setBadge(_ count: Int) {
        center.setBadgeCount(count)
    }
}
