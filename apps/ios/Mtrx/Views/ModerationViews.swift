import MtrxFFI
import SwiftUI

/// Reporting a message or a person to our server's administrators: a reason,
/// and whether to block the person too. Closes once sent.
struct ReportSheet: View {
    let subject: ReportSubject
    @EnvironmentObject private var moderation: ModerationModel
    @Environment(\.dismiss) private var dismiss
    @State private var reason = ""
    @State private var block = false
    @State private var sending = false
    @State private var error: String?

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("What is wrong?", text: $reason, axis: .vertical)
                        .lineLimit(3...8)
                } footer: {
                    Text(footer)
                }
                if !moderation.isBlocked(subject.userId) {
                    Section {
                        Toggle("Also block \(subject.name)", isOn: $block)
                    } footer: {
                        Text("You no longer see their messages and invites. They are not told.")
                    }
                }
                if let error {
                    Section {
                        Text(error)
                            .font(.footnote)
                            .foregroundColor(.red)
                    }
                }
            }
            .disabled(sending)
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    if sending {
                        ProgressView()
                    } else {
                        Button("Report", action: send)
                    }
                }
            }
        }
        .presentationDetents([.medium, .large])
        .interactiveDismissDisabled(sending)
    }

    private var title: String {
        switch subject {
        case .message: return "Report Message"
        case .person(_, let name): return "Report \(name)"
        }
    }

    private var footer: String {
        switch subject {
        case .message:
            return "Sent to the administrators of your server. They can't read encrypted messages, so say what it is about."
        case .person:
            return "Sent to the administrators of your server."
        }
    }

    private func send() {
        sending = true
        error = nil
        moderation.report(subject, reason: reason, block: block) {
            dismiss()
        } failed: { message in
            error = message
            sending = false
        }
    }
}

/// Block (or unblock) and report a person, in their info.
struct PersonModerationSection: View {
    let userId: String
    let name: String
    @EnvironmentObject private var moderation: ModerationModel
    @State private var confirming = false
    @State private var reporting: ReportSubject?

    var body: some View {
        Section {
            if moderation.isBlocked(userId) {
                Button {
                    moderation.setBlocked(userId, false)
                } label: {
                    Label("Unblock", systemImage: "hand.raised.slash")
                }
            } else {
                Button(role: .destructive) {
                    confirming = true
                } label: {
                    Label("Block…", systemImage: "hand.raised")
                }
                .confirmationDialog("Block \(name)?", isPresented: $confirming, titleVisibility: .visible) {
                    Button("Block", role: .destructive) { moderation.setBlocked(userId, true) }
                } message: {
                    Text("You no longer see their messages and invites. They are not told.")
                }
            }
            Button(role: .destructive) {
                reporting = .person(userId: userId, name: name)
            } label: {
                Label("Report…", systemImage: "exclamationmark.bubble")
            }
        } footer: {
            if let error = moderation.error {
                Text(error).foregroundColor(.red)
            }
        }
        .sheet(item: $reporting) { subject in
            ReportSheet(subject: subject)
                .environmentObject(moderation)
        }
    }
}

/// The people blocked, each with Unblock.
struct BlockedPeopleView: View {
    @EnvironmentObject private var moderation: ModerationModel

    var body: some View {
        List {
            Section {
                if moderation.blocked.isEmpty {
                    Text("Nobody is blocked.")
                        .foregroundStyle(.secondary)
                }
                ForEach(moderation.blocked, id: \.self) { userId in
                    HStack {
                        Text(userId)
                            .textSelection(.enabled)
                        Spacer()
                        Button("Unblock") { moderation.setBlocked(userId, false) }
                            .buttonStyle(.borderless)
                    }
                }
            } footer: {
                VStack(alignment: .leading, spacing: 8) {
                    Text(
                        "You don't see their messages and invites, on any of your devices. "
                            + "To block someone, open their info or report one of their messages.")
                    if let error = moderation.error {
                        Text(error).foregroundColor(.red)
                    }
                }
            }
        }
        .navigationTitle("Blocked People")
        .navigationBarTitleDisplayMode(.inline)
    }
}
