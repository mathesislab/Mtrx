import Foundation
import MtrxFFI

/// What a report is about.
enum ReportSubject: Identifiable, Equatable {
    /// A message in a room, and who wrote it.
    case message(roomId: String, eventId: String, sender: String, senderName: String)
    case person(userId: String, name: String)

    var id: String {
        switch self {
        case .message(_, let eventId, _, _): return eventId
        case .person(let userId, _): return userId
        }
    }

    /// Whom it is about.
    var userId: String {
        switch self {
        case .message(_, _, let sender, _): return sender
        case .person(let userId, _): return userId
        }
    }

    var name: String {
        switch self {
        case .message(_, _, _, let senderName): return senderName
        case .person(_, let name): return name
        }
    }
}

/// The people blocked, on all our devices, as the library pushes them;
/// blocking and unblocking, and reporting messages and people to our
/// server's administrators.
@MainActor
final class ModerationModel: ObservableObject {
    /// User IDs, in order.
    @Published private(set) var blocked: [String] = []
    /// Why the last block or unblock failed.
    @Published var error: String?

    private let session: Session
    /// The subscription, and the changes.
    private let work = Work()

    init(session: Session) {
        self.session = session
    }

    func start() {
        let feed = Feed<[String]>()
        work.follow(session.subscribeIgnoredUsers(listener: feed), feed) { [weak self] in
            self?.blocked = $0
        }
    }

    func isBlocked(_ userId: String) -> Bool {
        blocked.contains(userId)
    }

    /// Hide someone's messages and invites, or show them again: shown at
    /// once by the library; a failure says why.
    @discardableResult
    func setBlocked(_ userId: String, _ on: Bool) -> Task<Void, Never> {
        error = nil
        let session = self.session
        return work.request {
            if on {
                try await session.ignoreUser(userId: userId)
            } else {
                try await session.unignoreUser(userId: userId)
            }
        } failed: { [weak self] message in
            self?.error = message
        }
    }

    /// Send a report, then block whom it is about if asked (`block`), and
    /// say `done`; a failure goes to `failed`.
    @discardableResult
    func report(
        _ subject: ReportSubject, reason: String, block: Bool, done: @escaping @MainActor () -> Void,
        failed: @escaping @MainActor (String) -> Void
    ) -> Task<Void, Never> {
        let session = self.session
        return work.request({
            switch subject {
            case .message(let roomId, let eventId, _, _):
                try await session.reportMessage(roomId: roomId, eventId: eventId, reason: reason)
            case .person(let userId, _):
                try await session.reportUser(userId: userId, reason: reason)
            }
            if block {
                try await session.ignoreUser(userId: subject.userId)
            }
            done()
        }, failed: failed)
    }
}
