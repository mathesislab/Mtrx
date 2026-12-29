import MtrxFFI
import UserNotifications

/// Writes what a push is about: the push has only the event and room IDs,
/// so this fetches and decrypts the message with the app's session, in a
/// process of its own (the app need not run). "New message", as pushed,
/// stays if that fails or takes longer than iOS allows (30 s).
final class NotificationService: UNNotificationServiceExtension {
    /// One for the process, which iOS keeps for several pushes.
    private static let library = AppGroup.library()

    private var delivery: Delivery?
    private var work: Task<Void, Never>?

    override func didReceive(
        _ request: UNNotificationRequest, withContentHandler contentHandler: @escaping (UNNotificationContent) -> Void
    ) {
        let delivery = Delivery(pushed: request.content, handler: contentHandler)
        self.delivery = delivery
        let info = request.content.userInfo
        guard let room = info["room_id"] as? String, let event = info["event_id"] as? String else {
            delivery.send(request.content)
            return
        }
        work = Task {
            do {
                let notification = try await Self.library.notification(roomId: room, eventId: event)
                delivery.send(content(notification, pushed: request.content))
            } catch {
                delivery.send(request.content)
            }
        }
    }

    override func serviceExtensionTimeWillExpire() {
        work?.cancel()
        delivery?.giveUp()
    }
}

/// What to show for a `notification`. None means there is nothing to tell
/// (notifications paused, a muted room, a deleted message), but iOS shows
/// every push unless Apple grants the app to filter them: then "New
/// message" comes silently, without lighting the screen.
func content(_ notification: MtrxFFI.Notification?, pushed: UNNotificationContent) -> UNNotificationContent {
    guard let content = pushed.mutableCopy() as? UNMutableNotificationContent else { return pushed }
    // Grouped by room, and cleared with it (`PushCenter`).
    content.threadIdentifier = pushed.userInfo["room_id"] as? String ?? ""
    guard let notification else {
        content.sound = nil
        content.interruptionLevel = .passive
        return content
    }
    content.title = notification.direct ? notification.sender.displayName : notification.roomName
    content.subtitle = notification.direct ? "" : notification.sender.displayName
    content.body = notification.body
    content.sound = notification.noisy ? .default : nil
    content.userInfo["direct"] = notification.direct
    return content
}

/// Hands the content to iOS, once.
private final class Delivery: @unchecked Sendable {
    private let lock = NSLock()
    private let pushed: UNNotificationContent
    private var handler: ((UNNotificationContent) -> Void)?

    init(pushed: UNNotificationContent, handler: @escaping (UNNotificationContent) -> Void) {
        self.pushed = pushed
        self.handler = handler
    }

    func send(_ content: UNNotificationContent) {
        let handler = lock.withLock {
            defer { self.handler = nil }
            return self.handler
        }
        handler?(content)
    }

    func giveUp() {
        send(pushed)
    }
}
