import Combine
import MtrxFFI
import SwiftUI

/// The app: the library, and whether an account is signed in.
@MainActor
final class AppModel: ObservableObject {
    enum Phase {
        /// Restoring the saved session.
        case starting
        case signedOut(SignInModel)
        case signedIn(SessionModel)
        /// The saved session could not be opened.
        case failed(String)
    }

    @Published private(set) var phase = Phase.starting
    @Published private(set) var signingOut = false

    /// Push notifications of the account signed in.
    let push: PushModel

    private let core: Mtrx
    private let browser: BrowserSignIn
    /// The app is in the foreground (sync runs).
    private var foreground = false
    /// The room of a notification tapped before the session was open.
    private var tapped: (room: String, kind: RoomKind?)?
    /// The open room, whose notifications go.
    private var following: AnyCancellable?
    /// Opening the saved session, signing out.
    private let work = Work()

    init(core: Mtrx, browser: BrowserSignIn, push: PushModel) {
        self.core = core
        self.browser = browser
        self.push = push
    }

    /// The library with the app's directories and the Keychain.
    static func live() -> AppModel {
        #if DEBUG
            if UITesting.on { return UITesting.app() }
        #endif
        initLogging(filter: "info,matrix_sdk=warn")
        let defaults = UserDefaults.standard
        if !defaults.bool(forKey: "installed") {
            // A new install: secrets left by an earlier one belong to data
            // that was deleted with it.
            KeychainSecrets().deleteAll()
            defaults.set(true, forKey: "installed")
        }
        return AppModel(core: AppGroup.library(), browser: WebAuthenticator(), push: PushModel(system: PushCenter()))
    }

    /// Open the saved session, or ask to sign in.
    @discardableResult
    func start() -> Task<Void, Never>? {
        switch phase {
        case .starting, .failed: break
        case .signedIn, .signedOut: return nil
        }
        phase = .starting
        let core = self.core
        return work.load("start") { [weak self] in
            do {
                let session = try await core.restore()
                guard let self else { return }
                if let session {
                    signedIn(session)
                } else {
                    showSignIn()
                }
            } catch {
                self?.phase = .failed(errorMessage(error) ?? "Could not open the account.")
            }
        }
    }

    func scenePhaseChanged(_ scenePhase: ScenePhase) {
        switch scenePhase {
        case .active: foreground = true
        case .background: foreground = false
        default: return
        }
        if case .signedIn(let model) = phase {
            model.setForeground(foreground)
            if foreground {
                push.refresh()
                roomShown(model.home.openRoom)
            }
        }
    }

    /// A notification was tapped: open its room, once signed in. `kind` for
    /// a room the lists may not have yet.
    func open(room: String, kind: RoomKind?) {
        if case .signedIn(let model) = phase {
            model.home.open(room, kind: kind)
        } else {
            tapped = (room, kind)
        }
    }

    /// Whether to show a notification of `room` while the app is open: not
    /// for the room on screen.
    func shows(notificationOf room: String?) -> Bool {
        guard let room, case .signedIn(let model) = phase else { return true }
        return model.home.openRoom != room
    }

    private func roomShown(_ room: String?) {
        if let room, foreground {
            push.clear(rooms: [room])
        }
    }

    @discardableResult
    func signOut() -> Task<Void, Never>? {
        guard case .signedIn(let model) = phase, !signingOut else { return nil }
        signingOut = true
        return work.request {
            defer { self.signingOut = false }
            await self.push.closing()
            try await model.logout()
            self.showSignIn()
        } failed: { message in
            // Still signed in.
            self.push.opened(model.session)
            model.error = message
        }
    }

    /// The server no longer accepts the session: delete it, to sign in again.
    @discardableResult
    func forgetSession() -> Task<Void, Never>? {
        guard case .signedIn(let model) = phase else { return nil }
        return work.request {
            self.push.forget()
            try await model.forget()
            self.showSignIn()
        } failed: { message in
            self.showSignIn(error: message)
        }
    }

    private func signedIn(_ session: Session) {
        let model = SessionModel(session: session)
        model.roomsRead = { [push] in push.clear(rooms: $0) }
        model.unreadRooms = { [push] in push.setBadge($0) }
        model.start()
        model.setForeground(foreground)
        phase = .signedIn(model)
        push.opened(session)
        following = model.home.openRoomChanges.sink { [weak self] room in
            MainActor.assumeIsolated { self?.roomShown(room) }
        }
        if let tapped {
            self.tapped = nil
            model.home.open(tapped.room, kind: tapped.kind)
        }
    }

    private func showSignIn(error: String? = nil) {
        following = nil
        phase = .signedOut(SignInModel(core: core, browser: browser, error: error) { [weak self] session in
            self?.signedIn(session)
        })
    }
}
