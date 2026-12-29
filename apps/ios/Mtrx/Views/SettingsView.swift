import MtrxFFI
import SwiftUI

/// The Settings tab: the account, pausing notifications, sharing our
/// presence, the limit of our disappearing messages, how photos and videos
/// are sent, its encryption on this device, and signing out.
struct SettingsView: View {
    @EnvironmentObject private var app: AppModel
    @EnvironmentObject private var session: SessionModel
    @State private var confirmSignOut = false

    var body: some View {
        NavigationStack {
            Form {
                Section("Account") {
                    LabeledContent("User", value: session.userId)
                    LabeledContent("Server", value: session.homeserver)
                    LabeledContent("Device", value: session.deviceId)
                }
                .textSelection(.enabled)
                NotificationsSection()
                RoomListSection()
                PrivacySection()
                MediaSection()
                EncryptionSection()
                Section {
                    Button("Sign out…", role: .destructive) {
                        confirmSignOut = true
                    }
                    .disabled(app.signingOut)
                }
                Section {
                    LabeledContent("Version", value: version)
                    Link("Support", destination: URL(string: "https://mathesislab.github.io/Mtrx/support.html")!)
                    Link("Privacy policy", destination: URL(string: "https://mathesislab.github.io/Mtrx/privacy.html")!)
                    Link("Source code", destination: URL(string: "https://github.com/mathesislab/Mtrx")!)
                } header: {
                    Text("About")
                } footer: {
                    Text("Free software under the GNU AGPL, version 3 or later.")
                }
            }
            .navigationTitle("Settings")
            .overlay {
                if app.signingOut {
                    ProgressView("Signing out…")
                        .padding(24)
                        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 12))
                }
            }
            .confirmationDialog("Sign out of \(session.userId)?", isPresented: $confirmSignOut, titleVisibility: .visible) {
                Button("Sign out", role: .destructive) {
                    app.signOut()
                }
            } message: {
                Text("The account's messages and keys on this device are deleted.")
            }
        }
    }

    private var version: String {
        let info = Bundle.main.infoDictionary
        let short = info?["CFBundleShortVersionString"] as? String ?? "?"
        let build = info?["CFBundleVersion"] as? String ?? "?"
        return "\(short) (\(build))"
    }
}

/// Push notifications on this iPhone, and pausing notifications and quiet
/// hours, on all our devices.
private struct NotificationsSection: View {
    @EnvironmentObject private var quiet: QuietModel
    @EnvironmentObject private var push: PushModel
    @Environment(\.openURL) private var openURL

    var body: some View {
        Section {
            Toggle("Push notifications", isOn: Binding(get: { push.enabled }, set: { push.setEnabled($0) }))
            if push.state == .denied {
                Button("Allow in iOS Settings…") {
                    if let url = URL(string: UIApplication.openNotificationSettingsURLString) {
                        openURL(url)
                    }
                }
            }
            NavigationLink {
                QuietView()
            } label: {
                LabeledContent("Pause notifications", value: quiet.state?.line ?? "")
            }
        } header: {
            Text("Notifications")
        } footer: {
            switch push.state {
            case .denied: Text("Notifications of Mtrx are off in iOS's Settings.")
            case .failed(let reason): Text("Push notifications could not be set up: \(reason)")
            case .off, .registering, .registered: EmptyView()
            }
        }
    }
}

/// Where the Notes to self shows, for the account.
private struct RoomListSection: View {
    @EnvironmentObject private var rooms: RoomListModel

    var body: some View {
        Section {
            Toggle(
                "Notes at the top",
                isOn: Binding(get: { rooms.notesAtTop }, set: { rooms.setNotesAtTop($0) }))
        } header: {
            Text("Room list")
        } footer: {
            Text("Your notes to self stay at the top of Chats and of every space.")
        }
    }
}

/// Whether others see when we are online or idle, the people blocked, and how long after
/// sending our disappearing messages go at the latest, each with its
/// footer.
private struct PrivacySection: View {
    @EnvironmentObject private var presence: PresenceModel
    @EnvironmentObject private var session: SessionModel
    @EnvironmentObject private var moderation: ModerationModel

    var body: some View {
        Section {
            Toggle("Share my presence", isOn: Binding(get: { presence.sharing }, set: presence.setSharing))
                .disabled(!presence.available)
        } header: {
            Text("Privacy")
        } footer: {
            Text(presence.available ? "Others see when you are online or idle." : "This server does not share presence.")
        }
        Section {
            NavigationLink {
                BlockedPeopleView()
            } label: {
                LabeledContent("Blocked people", value: moderation.blocked.isEmpty ? "" : "\(moderation.blocked.count)")
            }
        }
        Section {
            Picker(
                "Disappearing messages",
                selection: Binding(get: { session.disappearingLimit }, set: { session.setDisappearingLimit($0) })
            ) {
                ForEach(Disappearing.limits, id: \.atMost) { limit in
                    Text(limit.label).tag(limit.atMost)
                }
            }
        } footer: {
            Text(
                "Messages you send to disappear after read are deleted at the latest this long after sending, "
                    + "also when not everyone has read them.")
        }
    }
}

/// How photos and videos are sent from this device, with what the choice
/// does below it.
private struct MediaSection: View {
    @State private var quality = MediaSetting.quality()

    var body: some View {
        Section {
            Picker(
                "Photos and videos",
                selection: Binding(
                    get: { quality },
                    set: {
                        quality = $0
                        MediaSetting.set($0)
                    })
            ) {
                ForEach(MediaSetting.choices, id: \.quality) { choice in
                    Text(choice.title).tag(choice.quality)
                }
            }
        } footer: {
            Text(MediaSetting.explanation(of: quality))
        }
    }
}

/// Whether this device is verified and recovery unlocked; while not, the
/// ways to fix it: the recovery key, or another device.
struct EncryptionSection: View {
    @EnvironmentObject private var encryption: EncryptionModel

    var body: some View {
        Section {
            LabeledContent("This device", value: deviceStatus)
            LabeledContent("Recovery", value: recoveryStatus)
            if encryption.needsSetup, let state = encryption.state {
                if state.recovery != .disabled {
                    NavigationLink("Enter recovery key") {
                        RecoveryView(model: encryption.recovery)
                    }
                }
                if !state.deviceVerified {
                    if encryption.hasOtherDevice == false {
                        Text("Verifying needs another device signed in to this account, such as the desktop app.")
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    } else {
                        Button {
                            encryption.verifyWithAnotherDevice()
                        } label: {
                            HStack {
                                Text("Verify with another device")
                                Spacer()
                                if encryption.requestingVerification {
                                    ProgressView()
                                }
                            }
                        }
                        .disabled(encryption.requestingVerification)
                    }
                }
            }
        } header: {
            Text("Encryption")
        } footer: {
            if let error = encryption.verificationError {
                Text(error).foregroundColor(.red)
            }
        }
        .task(id: encryption.state?.deviceVerified) {
            if encryption.state?.deviceVerified == false {
                await encryption.loadDevices()
            }
        }
    }

    private var deviceStatus: String {
        guard let state = encryption.state else { return "not known yet" }
        return state.deviceVerified ? "verified" : "not verified"
    }

    private var recoveryStatus: String {
        switch encryption.state?.recovery {
        case nil, .unknown: return "not known yet"
        case .enabled: return "set up"
        case .disabled: return "not set up"
        case .incomplete: return "not unlocked on this device"
        }
    }
}
