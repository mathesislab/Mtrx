import MtrxFFI
import SwiftUI
import UserNotifications

@main
struct MtrxApp: App {
    @UIApplicationDelegateAdaptor private var delegate: AppDelegate
    @StateObject private var app = AppModel.live()
    @Environment(\.scenePhase) private var scenePhase

    var body: some Scene {
        WindowGroup {
            RootView()
                .environmentObject(app)
                .task {
                    delegate.connect(app)
                    app.start()
                }
                .onAppear { app.scenePhaseChanged(scenePhase) }
                .onChange(of: scenePhase) { app.scenePhaseChanged($0) }
        }
    }
}

/// What only an app delegate gets: the device token, and notifications
/// tapped or arriving while the app is open. Hands them to the model.
@MainActor
final class AppDelegate: NSObject, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    private weak var app: AppModel?
    /// Tapped before the model was there: the app starts with it.
    private var tapped: (room: String, kind: RoomKind?)?

    func connect(_ app: AppModel) {
        self.app = app
        if let tapped {
            self.tapped = nil
            app.open(room: tapped.room, kind: tapped.kind)
        }
    }

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        UNUserNotificationCenter.current().delegate = self
        return true
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken token: Data) {
        app?.push.received(token)
    }

    func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: Error) {
        app?.push.failed(error)
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        let room = notification.request.content.userInfo["room_id"] as? String
        let shows = await MainActor.run { app?.shows(notificationOf: room) ?? true }
        return shows ? [.banner, .list, .sound, .badge] : [.badge]
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse
    ) async {
        let info = response.notification.request.content.userInfo
        guard let room = info["room_id"] as? String else { return }
        // Set by the extension.
        let kind = (info["direct"] as? Bool).map { $0 ? RoomKind.direct : .room }
        await MainActor.run {
            if let app {
                app.open(room: room, kind: kind)
            } else {
                tapped = (room, kind)
            }
        }
    }
}
