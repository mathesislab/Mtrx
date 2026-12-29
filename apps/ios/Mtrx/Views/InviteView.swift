import MtrxFFI
import SwiftUI

/// An invite to a room, space or direct chat: Accept joins it and opens it,
/// Decline leaves it, and can block who sent it.
struct InviteView: View {
    @EnvironmentObject private var session: SessionModel
    @EnvironmentObject private var home: HomeNavigation
    let room: RoomSummary
    @State private var answering: Answer?
    /// Who sent it, once known.
    @State private var inviter: User?
    @State private var confirmsBlock = false
    @State private var error: String?

    private enum Answer {
        case accept
        case decline
        case block
    }

    private var what: String {
        switch room.kind {
        case .space: return "You're invited to the space \(room.name)."
        case .direct: return "\(room.name) wants to chat with you."
        case .room: return "You're invited to \(room.name)."
        }
    }

    var body: some View {
        // Scrolls where it does not fit (large text).
        ViewThatFits(in: .vertical) {
            content
            ScrollView { content }
        }
        .navigationBarTitleDisplayMode(.inline)
        .task { inviter = try? await session.session.room(roomId: room.id).inviter() }
    }

    private var content: some View {
        VStack(spacing: 16) {
            Spacer()
            AvatarView(name: room.name, uri: room.avatarUrl, size: 72, shape: room.kind == .space ? .square : .circle)
            Text(room.name)
                .font(.title2.weight(.semibold))
                .multilineTextAlignment(.center)
            Text(what)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
            if let inviter, room.kind != .direct {
                Text("Invited by \(inviter.displayName) (\(inviter.userId))")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
            }
            if let topic = room.topic.firstLine {
                Text(topic)
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .lineLimit(3)
            }
            if let error {
                Text(error)
                    .font(.footnote)
                    .foregroundColor(.red)
                    .multilineTextAlignment(.center)
            }
            AdaptiveStack(spacing: 12) {
                Button {
                    answer(.decline)
                } label: {
                    label("Decline", busy: answering == .decline)
                }
                .buttonStyle(.bordered)
                .tint(.secondary)
                Button {
                    answer(.accept)
                } label: {
                    label("Accept", busy: answering == .accept)
                }
                .buttonStyle(.borderedProminent)
            }
            .disabled(answering != nil)
            .padding(.top, 8)
            if let inviter {
                Button(role: .destructive) {
                    confirmsBlock = true
                } label: {
                    label("Decline and Block…", busy: answering == .block)
                }
                .disabled(answering != nil)
                .confirmationDialog(
                    "Block \(inviter.displayName)?", isPresented: $confirmsBlock, titleVisibility: .visible
                ) {
                    Button("Decline and Block", role: .destructive) { answer(.block) }
                } message: {
                    Text("You no longer see their messages and invites. They are not told.")
                }
            }
            Spacer()
            Spacer()
        }
        .padding(24)
        .frame(maxWidth: .infinity)
    }

    private func label(_ title: String, busy: Bool) -> some View {
        ZStack {
            Text(title).opacity(busy ? 0 : 1)
            if busy {
                ProgressView()
            }
        }
        .frame(minWidth: 100)
    }

    private func answer(_ answer: Answer) {
        answering = answer
        error = nil
        let done: @MainActor () -> Void = {
            // A sheet closes; pushed, a declined room leaves its path.
            home.invite = nil
            answering = nil
        }
        let failed: @MainActor (String) -> Void = { message in
            error = message
            answering = nil
        }
        switch answer {
        case .accept: session.accept(room, done: done, failed: failed)
        case .decline: session.decline(room, done: done, failed: failed)
        case .block: session.decline(room, blocking: inviter?.userId, done: done, failed: failed)
        }
    }
}
