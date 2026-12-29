import MtrxFFI
import SwiftUI
import XCTest
@testable import Mtrx

/// The key screens drawn with made-up data, as PNGs to look at: in the
/// folder `SCREENSHOTS_DIR` names (CI: `TEST_RUNNER_SCREENSHOTS_DIR`), else
/// in a temporary one. Each in a window the size of the simulator's screen,
/// light, and a few dark too. They check nothing but that drawing works.
@MainActor
final class ScreenshotTests: XCTestCase {
    private var defaults: UserDefaults!
    private var session: FakeSession!
    private var model: SessionModel!
    private var app: AppModel!

    override func setUp() async throws {
        defaults = UserDefaults(suiteName: "ScreenshotTests")
        defaults.removePersistentDomain(forName: "ScreenshotTests")
        session = FakeSession(noHandle: .init())
        session.encryption = EncryptionState(deviceVerified: true, recovery: .enabled)
        model = SessionModel(session: session, defaults: defaults)
        model.start()
        await eventually { self.session.roomListListener != nil }
        session.roomListListener?.onUpdate(lists: Screens.rooms)
        await eventually { self.model.rooms.loaded }
        app = AppModel(core: FakeMtrx(noHandle: .init()), browser: FakeBrowser(), push: PushModel(system: FakePushSystem()))
    }

    override func tearDown() async throws {
        defaults.removePersistentDomain(forName: "ScreenshotTests")
    }

    // MARK: Tabs

    /// With the Notes to self at the top, and under each person the spaces
    /// we share.
    func testChats() async throws {
        model.home.tab = .chats
        try await snap("01-chats", HomeView())
    }

    func testSpaces() async throws {
        model.home.tab = .spaces
        model.home.selectSpace(nil)
        try await snap("02-spaces", HomeView())
    }

    /// Invites, direct messages and rooms, Rooms folded with its unread
    /// badge, and the Notes to self at the top.
    func testASpacesRooms() async throws {
        model.home.tab = .spaces
        model.home.selectSpace(.space(id: "!polar"))
        model.home.sectionLayouts.change(.space(id: "!polar")) { $0.toggleFold("rooms") }
        try await snap("03-space-rooms", HomeView())
    }

    /// Low priority hidden, Rooms moved first.
    func testShowSheet() async throws {
        let polar = try XCTUnwrap(model.rooms.lists.space(key: .space(id: "!polar")))
        let keys = model.rooms.lists.sectionChoices(key: polar.key, layout: SectionLayout().library).map(\.key)
        model.home.sectionLayouts.change(polar.key) {
            $0.setShown("low_priority", false)
            $0.move(keys, from: [keys.firstIndex(of: "rooms")!], to: 0)
        }
        try await snap("03b-show-sheet", ShowSheet(item: polar))
    }

    func testSettings() async throws {
        model.home.tab = .settings
        try await snap("13-settings", HomeView())
    }

    /// Home, then each space, its rooms newest first; unfolded, the
    /// headings without unread counts.
    func testRooms() async throws {
        model.home.tab = .rooms
        model.home.roomsPath = []
        try await snap("04-rooms", HomeView())
        try await snap("04-rooms-dark", dark: true, HomeView())
    }

    /// Polar lab folded, with its unread count; Teaching unfolded.
    func testRoomsFolded() async throws {
        model.home.tab = .rooms
        model.home.roomsPath = []
        model.home.toggleGroupFold("!polar")
        try await snap("04b-rooms-folded", HomeView())
    }

    func testARoomWithItsTopicLine() async throws {
        session.fakeTimeline.initialRows = Screens.timeline
        model.home.tab = .rooms
        model.home.roomsPath = ["!ice"]
        try await snap("05-room", wait: 2, HomeView())
        try await snap("05-room-dark", dark: true, wait: 2, HomeView())
    }

    /// Under a direct chat's header: the rooms shared with Ann, by space.
    func testSharedRooms() async throws {
        session.shared = ["!ice", "!sea", "!models", "!ann", "!polar"]
        try await snap(
            "05c-shared-rooms",
            NavigationStack {
                SharedRoomsPanel(userId: "@ann:example.org", name: "Ann Lindqvist")
                    .navigationTitle("Ann Lindqvist")
                    .navigationBarTitleDisplayMode(.inline)
            })
        session.shared = ["!ann"]
        try await snap(
            "05d-no-shared-rooms",
            NavigationStack {
                SharedRoomsPanel(userId: "@ann:example.org", name: "Ann Lindqvist")
                    .navigationTitle("Ann Lindqvist")
                    .navigationBarTitleDisplayMode(.inline)
            })
    }

    /// The draft left in the room is back, with the message it answers.
    func testARoomWithItsDraft() async throws {
        session.fakeTimeline.initialRows = Screens.timeline
        session.drafts["!ice"] = Draft(text: "I'll add them to the paper's figures", replyTo: "$2")
        session.fakeTimeline.found = ["$2": "2"]
        model.home.tab = .rooms
        model.home.roomsPath = ["!ice"]
        try await snap("05b-room-draft", wait: 2, HomeView())
    }

    /// The room's mode on: the hourglass beside Send lit, and one by the
    /// time of Bob's message and ours that disappear; our message's menu
    /// says when it goes.
    func testDisappearingMessages() async throws {
        session.fakeTimeline.initialRows = Screens.timeline
        session.disappearingMode = 300
        model.home.tab = .rooms
        model.home.roomsPath = ["!ice"]
        try await snap("05e-room-disappearing", wait: 2, HomeView())
        let ours = try XCTUnwrap(Screens.timeline.first { $0.id == "p2" }?.messageRow)
        try await snap(
            "05f-message-menu-disappearing",
            MessageMenu(row: ours, entries: ours.actions, react: { _ in }, choose: { _ in }))
    }

    /// Ann's voice message paused part-way; our talk with its slider, moved
    /// on before playing; Ann's voice message being fetched, and ours that
    /// can't play.
    func testAudioMessages() async throws {
        let voice = Make.audio("mxc://example.org/voice")
        let talk = Make.audio("mxc://example.org/talk", name: "Ice sheet talk.m4a", seconds: 1_234)
        let fetched = Make.audio("mxc://example.org/fetched", seconds: 9)
        let broken = Make.audio("mxc://example.org/broken", seconds: 15)
        session.audioFiles = [
            voice.source: .success("/cache/audio/voice.wav"),
            broken.source: .failure(MtrxError.Other(reason: "This audio can't be played")),
        ]
        session.audioProgress = [0.4]
        let makePlayer: @MainActor (URL, Bool) throws -> AudioPlaying = { file, _ in
            FakeAudioPlayer(file: file, duration: 42)
        }
        let paused = AudioModel(session: session, makePlayer: makePlayer)
        paused.toggle(voice)
        await eventually { paused.state == .playing }
        paused.seek(voice, to: 12)
        paused.pause()
        paused.seek(talk, to: 263)
        let fetching = AudioModel(session: session, makePlayer: makePlayer)
        fetching.toggle(fetched)
        await eventually { fetching.state == .fetching(0.4) }
        let failed = AudioModel(session: session, makePlayer: makePlayer)
        failed.toggle(broken)
        await eventually { failed.state == .failed("This audio can't be played") }
        try await snap(
            "05g-room-audio",
            VStack(spacing: 0) {
                Screens.audioRow("1", voice, own: false).environmentObject(paused)
                Screens.audioRow("2", talk, own: true).environmentObject(paused)
                Screens.audioRow("3", fetched, own: false).environmentObject(fetching)
                Screens.audioRow("4", broken, own: true).environmentObject(failed)
            }
            .padding(.horizontal, 12)
            .padding(.top, 60)
            .frame(maxHeight: .infinity, alignment: .top))
    }

    /// The largest text size (Accessibility): the lists put a room's time
    /// and counts under its name; a room, and its info.
    func testLargeText() async throws {
        model.home.tab = .chats
        try await snap("14-large-chats", large: true, HomeView())
        model.home.tab = .rooms
        model.home.roomsPath = []
        try await snap("14b-large-rooms", large: true, HomeView())
        session.fakeTimeline.initialRows = Screens.timeline
        model.home.roomsPath = ["!ice"]
        try await snap("14c-large-room", large: true, wait: 2, HomeView())
        session.settings = Screens.settings
        session.memberList = Screens.members
        try await snap(
            "14d-large-room-info", large: true, RoomInfoView(room: Screens.ice, model: roomInfo(Screens.ice)))
    }

    // MARK: A room's topic and info

    func testTopicPanel() async throws {
        session.fakePinned.initialRows = Array(Screens.timeline.suffix(2))
        let info = roomInfo(Screens.ice)
        let pinned = PinnedModel(session: session, roomId: "!ice")
        try await snap(
            "06-topic-panel",
            TopicPanel(topic: Screens.topic, canEdit: true, info: info, pinned: pinned) { _ in })
    }

    func testTopicEditor() async throws {
        let info = roomInfo(Screens.ice)
        try await snap(
            "06b-topic-editor",
            NavigationStack { TopicEditor(draft: TopicDraft(Screens.topic), info: info) })
    }

    func testRoomInfo() async throws {
        session.settings = Screens.settings
        session.memberList = Screens.members
        try await snap("07-room-info", RoomInfoView(room: Screens.ice, model: roomInfo(Screens.ice)))
    }

    func testRoomSettingsAndMembers() async throws {
        session.settings = Screens.settings
        session.memberList = Screens.members
        let info = roomInfo(Screens.ice)
        await info.load()
        await eventually { info.settings != nil }
        try await snap(
            "07b-room-settings",
            NavigationStack {
                List {
                    RoomSettingsSections(room: Screens.ice, model: info)
                }
                .navigationTitle("Room info")
                .navigationBarTitleDisplayMode(.inline)
            })
        try await snap(
            "07c-room-members",
            NavigationStack {
                List {
                    MembersSection(room: Screens.ice, model: info)
                }
                .navigationTitle("Room info")
                .navigationBarTitleDisplayMode(.inline)
            })
    }

    func testMemberMenu() async throws {
        session.memberList = Screens.members
        let info = roomInfo(Screens.ice)
        await info.load()
        try await snap("08-member-menu", NavigationStack { MemberMenu(member: Screens.members[2], rights: Screens.ice.rights, model: info) })
    }

    // MARK: Spaces: overview, joining, making

    func testSpaceOverview() async throws {
        session.children = .success(Screens.children)
        session.settings = Make.settings(joinRule: .public, encrypted: false, listed: true)
        session.memberList = Screens.members
        try await snap("09-space-overview", SpaceOverviewView(space: Screens.polar))
    }

    /// The last list, its server not answering.
    func testSpaceOverviewNotAnswering() async throws {
        session.listed["!polar"] = Screens.children
        session.children = .failure(MtrxError.Other(reason: "timed out"))
        try await snap("09b-space-overview-failed", SpaceOverviewView(space: Screens.polar))
    }

    func testJoin() async throws {
        session.directory = .success(DirectoryPage(rooms: Screens.directory, next: "2"))
        let join = JoinModel(session: session, ownServer: model.serverName)
        try await snap("10-join", JoinView(model: join))
    }

    func testNewRoomWithCoOwners() async throws {
        session.offersOwnersResult = true
        let new = NewRoomModel(session: session, space: false, parent: (id: "!polar", name: "Polar lab"))
        new.name = "Fieldwork"
        new.topic = "Planning the spring campaign"
        for person in ["@ann:example.org", "@bob:example.org"] {
            new.person = person
            new.addPerson()
        }
        new.setCoOwner("@ann:example.org", true)
        try await snap("11-new-room", NewRoomView(model: new))
    }

    func testInvite() async throws {
        let party = model.rooms.room("!party")!
        session.inviter = User(
            userId: "@bob:example.org", name: "Bob", avatarUrl: nil, displayName: "Bob")
        try await snap("12-invite", NavigationStack { InviteView(room: party) })
    }

    /// Reporting a message, a person's info with Block and Report, and the
    /// people blocked.
    func testBlockingAndReporting() async throws {
        try await snap(
            "14-report",
            ReportSheet(
                subject: .message(roomId: "!ice", eventId: "$1", sender: "@bob:example.org", senderName: "Bob")))
        try await snap(
            "14b-person",
            PersonInfoView(
                model: PersonInfoModel(
                    session: session, userId: "@bob:example.org", name: "Bob", avatarUrl: nil)))
        session.ignored = ["@spam:example.net", "@troll:example.net"]
        await eventually { self.model.moderation.blocked.count == 2 }
        try await snap("14c-blocked", NavigationStack { BlockedPeopleView() })
    }

    // MARK: Drawing

    /// A room's info, as its screen makes it.
    private func roomInfo(_ room: RoomSummary) -> RoomInfoModel {
        RoomInfoModel(session: session, roomId: room.id, userId: model.userId)
    }

    /// Draw `view` in a window the size of the screen, after `wait` seconds
    /// for its tasks, and save it as `<name>.png`; with `large`, in the
    /// largest text size (Accessibility, from iOS 17).
    private func snap<V: View>(
        _ name: String, dark: Bool = false, large: Bool = false, wait: Double = 1, _ view: V
    ) async throws {
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.frame = scene.screen.bounds
        window.overrideUserInterfaceStyle = dark ? .dark : .light
        if large, #available(iOS 17, *) {
            window.traitOverrides.preferredContentSizeCategory = .accessibilityExtraExtraExtraLarge
        }
        window.rootViewController = UIHostingController(
            rootView: view
                .environmentObject(app)
                .environmentObject(app.push)
                .account(model))
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        try await Task.sleep(nanoseconds: UInt64(wait * 1_000_000_000))
        let format = UIGraphicsImageRendererFormat()
        format.scale = 2
        let image = UIGraphicsImageRenderer(bounds: window.bounds, format: format).image { _ in
            _ = window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
        }
        let data = try XCTUnwrap(image.pngData())
        try data.write(to: Self.folder.appendingPathComponent("\(name).png"))
    }

    private static var folder: URL {
        let path = ProcessInfo.processInfo.environment["SCREENSHOTS_DIR"]
        let folder = path.map { URL(fileURLWithPath: $0) }
            ?? FileManager.default.temporaryDirectory.appendingPathComponent("ios-screenshots")
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        return folder
    }
}

/// Made-up rooms, people and messages for the screenshots.
private enum Screens {
    static let now = Date()

    /// With a call: Join in the room's header.
    static let topic = Make.topic(
        "Sea ice and ice sheets: models, data and papers.\nWeekly meeting on Thursdays.",
        calls: [Make.link("https://meet.example.org/ice", title: "Weekly", passcode: "4711")],
        links: [Make.link("https://overleaf.com/project/ice", title: "Drafts")])

    static let ice = Make.room(
        "!ice", name: "Ice sheets", unread: 0, lastActivity: now, topic: topic,
        pinned: ["$p2"], alias: "#ice:example.org", members: 4)
    /// With links: chips in its overview.
    static let polar = Make.room(
        "!polar", kind: .space, name: "Polar lab",
        topic: Make.topic(
            "The polar group: rooms for projects and talk.",
            calls: [Make.link("https://meet.example.org/polar", name: "meet.example.org")],
            links: [
                Make.link("https://drive.example.org/polar", title: "Shared drive"),
                Make.link("https://wiki.example.org/polar", title: "Wiki"),
            ]),
        members: 12)

    /// Ann and Bob are in the Polar lab, Ann in Teaching too.
    static let rooms = Make.lists(
        [
            ice,
            Make.room(
                "!sea", name: "Sea ice", unread: 3, lastActivity: now.addingTimeInterval(-600)),
            Make.room(
                "!ann", kind: .direct, name: "Ann Lindqvist", unread: 2, directUser: "@ann:example.org",
                lastActivity: now.addingTimeInterval(-1200)),
            Make.room(
                "!reading", name: "Reading group", lastActivity: now.addingTimeInterval(-86_400)),
            Make.room(
                "!models", name: "Models", unread: 5, lastActivity: now.addingTimeInterval(-3_600), mentions: 1),
            Make.room(
                "!notes", kind: .direct, name: "Notes to self", directUser: "@me:example.org",
                lastActivity: now.addingTimeInterval(-3_000)),
            Make.room(
                "!paper", name: "Ice sheet paper", lastActivity: now.addingTimeInterval(-5_000)),
            Make.room(
                "!old", name: "Field season 2025", lastActivity: now.addingTimeInterval(-900_000)),
            Make.room("!join", membership: .invited, name: "Glacier seminar"),
            Make.room(
                "!bob", kind: .direct, name: "Bob Meyer", directUser: "@bob:example.org",
                lastActivity: now.addingTimeInterval(-7_200)),
            Make.room("!party", membership: .invited, name: "Summer party", topic: Make.topic("Saturday at the lake.")),
            Make.room("!seminar", membership: .asked, name: "Seminar"),
            Make.room(
                "!cy", kind: .direct, name: "Cy Park", directUser: "@cy:example.org",
                lastActivity: now.addingTimeInterval(-200_000)),
            Make.room("!teach", kind: .space, name: "Teaching"),
            polar,
        ],
        children: [
            "!polar": ["!ice", "!sea", "!models", "!paper", "!old", "!join"], "!teach": ["!reading"],
        ],
        members: ["!polar": ["@ann:example.org", "@bob:example.org"], "!teach": ["@ann:example.org"]],
        drafts: ["!ann", "!reading", "!paper"], favourites: ["!ice"], lowPriority: ["!old"],
        categories: [TestCategory(space: "!polar", id: "papers", name: "Papers", rooms: ["!paper"])])

    /// Bold, a mention, inline code and math, a list and a quote.
    static var formatted: EventContent {
        let bold = TextStyle(
            bold: true, italic: false, strikethrough: false, underline: false, superscript: false,
            subscript: false, spoiler: false)
        let listed = { (marker: String, runs: [TextRun]) in
            TextBlock(kind: .paragraph(runs: runs), quotes: 0, lists: 1, marker: marker)
        }
        return Make.text(
            "Agenda for @Ann: ...",
            text: [
                Make.paragraph([
                    .text(text: "Agenda", style: bold, link: nil),
                    Make.plain(" for "),
                    .mention(userId: "@ann:example.org", name: "Ann", style: .plain, you: false),
                    Make.plain(", with "),
                    .code(code: "melt.jl", style: .plain, link: nil),
                    Make.plain(" and "),
                    .math(formula: Formula(tex: "q = -k \\nabla T", display: false), link: nil),
                    Make.plain(":"),
                ]),
                listed("1.", [Make.plain("the runs")]),
                listed("2.", [Make.plain("the paper")]),
                TextBlock(
                    kind: .paragraph(runs: [Make.plain("Bring the plots.")]), quotes: 1, lists: 0, marker: nil),
            ])
    }

    static var timeline: [TimelineRow] {
        let start = now.addingTimeInterval(-3_600)
        func at(_ minutes: Double) -> Double { start.timeIntervalSince(Make.start) / 60 + minutes }
        return [
            TimelineRow(id: "d", content: .day(date: start)),
            Make.row(
                "1", Make.event("ann", Make.text("Morning! The new ice sheet runs are in."), at: at(0), eventId: "$1")),
            Make.row(
                "2",
                Make.event(
                    "ann",
                    Make.text(
                        "Plots at https://example.org/runs",
                        text: [
                            Make.paragraph([
                                Make.plain("Plots at "),
                                Make.plain("https://example.org/runs", link: "https://example.org/runs"),
                            ])
                        ]),
                    at: at(1), eventId: "$2",
                    readBy: [Make.user("bob")]),
                firstInGroup: false),
            Make.row(
                "3",
                Make.event(
                    "me",
                    Make.text(
                        "Great, looking now.",
                        reactions: [Reaction(key: "👍", count: 2, byUs: false, senders: [])]),
                    at: at(5), own: true, eventId: "$3")),
            Make.row("x", Make.event("me", .redacted, at: at(6), own: true, eventId: "$x"), firstInGroup: false),
            Make.row("u", Make.event("me", .unableToDecrypt, at: at(7), own: true, eventId: "$u"), firstInGroup: false),
            Make.row(
                "q",
                Make.event(
                    "me",
                    Make.text(
                        "Thanks, the plots at https://example.org/runs look right.",
                        edited: true,
                        replyTo: ReplyQuote(
                            eventId: "$2", state: .loaded, sender: Make.user("ann"), kind: .text,
                            body: "Plots at https://example.org/runs"),
                        text: [
                            Make.paragraph([
                                Make.plain("Thanks, the plots at "),
                                Make.plain("https://example.org/runs", link: "https://example.org/runs"),
                                Make.plain(" look right."),
                            ])
                        ]),
                    at: at(8), own: true, eventId: "$q"),
                firstInGroup: false),
            Make.row(
                "n",
                Make.event(
                    "me",
                    Make.text("Runs archived.", kind: .notice),
                    at: at(9), own: true, eventId: "$n"),
                firstInGroup: false),
            Make.row(
                "o", Make.event("me", .other(description: "poll"), at: at(10), own: true, eventId: "$o"),
                firstInGroup: false),
            Make.row(
                "p1",
                Make.event(
                    "bob", Make.text("Meeting moved to 14:00 on Thursday."), at: at(20), eventId: "$p1",
                    disappear: Make.disappearance(own: false))),
            Make.row("f", Make.event("bob", formatted, at: at(21), eventId: "$f"), firstInGroup: false),
            Make.row(
                "p2",
                Make.event(
                    "me", Make.text("Agenda: runs, the paper, fieldwork."), at: at(22), own: true, eventId: "$p2",
                    disappear: Make.disappearance(own: true))),
        ]
    }

    /// An audio message's row, Ann's or ours, as the timeline draws it.
    static func audioRow(_ id: String, _ media: Media, own: Bool) -> TimelineRowView {
        TimelineRowView(
            row: Make.row(id, Make.event(own ? "me" : "ann", Make.audioMessage(media), own: own, eventId: "$\(id)")),
            actions: noActions)
    }

    /// What a row asks of the room: nothing here.
    static var noActions: RowActions {
        RowActions(
            hold: { _ in }, perform: { _, _ in }, react: { _, _ in }, goTo: { _ in }, showReactors: { _, _ in },
            showReaders: { _ in }, unsent: { _ in }, open: { _, _ in }, showPerson: { _, _ in })
    }

    static let settings = Make.settings(
        joinRule: .knock, inSpace: true, encrypted: true, listed: false,
        spaces: [SpaceLink(spaceId: "!polar", suggested: true, canChange: true)], canAddTo: ["!teach"],
        banned: [
            Banned(
                user: User(userId: "@spam:example.org", name: "Spammer", avatarUrl: nil, displayName: "Spammer"),
                reason: "Spam")
        ], address: "#ice:example.org")

    static let members = [
        Make.member("me", level: 100, upTo: 99),
        Make.member("ann", level: nil),
        Make.member("bob", level: 50, upTo: 100, remove: true, ban: true),
        Make.member("cy", level: 0, upTo: 100, remove: true, ban: true),
        Make.member("dee", level: 0, upTo: 100, remove: true, membership: .invited),
    ]

    static let children = [
        Make.directoryRoom(
            "!ice", name: "Ice sheets", membership: .joined, members: 4, topic: Make.topic("Models, data and papers"),
            role: .admin),
        Make.directoryRoom("!sea", name: "Sea ice", membership: .joined, members: 9),
        Make.directoryRoom("!field", name: "Fieldwork", joinRule: .spaceMembers, members: 6, topic: Make.topic("Spring campaign")),
        Make.directoryRoom("!data", name: "Data", joinRule: .knock, members: 3),
        Make.directoryRoom("!seminar", name: "Seminar", joinRule: .knock, membership: .asked, members: 15),
        Make.directoryRoom("!glacio", name: "Glaciology", space: true, members: 20, children: 4),
    ]

    static let directory = [
        Make.directoryRoom("!matrix", name: "Matrix HQ", members: 12_000, topic: Make.topic("The Matrix protocol")),
        Make.directoryRoom("!climate", name: "Climate science", space: true, members: 340, children: 12),
        Make.directoryRoom("!earth", name: "Earth system models", joinRule: .knock, members: 85),
        Make.directoryRoom("!ice", name: "Ice sheets", membership: .joined, members: 4, role: .admin),
    ]
}
