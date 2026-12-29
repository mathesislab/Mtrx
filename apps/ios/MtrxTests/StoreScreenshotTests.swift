import MtrxFFI
import SwiftUI
import XCTest
@testable import Mtrx

/// The App Store's pictures (docs/app-store.md): the app with made-up rooms
/// and messages, under a line on what it shows, 1320 × 2868 pixels. Only on
/// a simulator with the 6.9-inch screen; skipped on others. Saved in the
/// folder `SCREENSHOTS_DIR` names, else in a temporary one.
@MainActor
final class StoreScreenshotTests: XCTestCase {
    private static let screen = CGSize(width: 440, height: 956)
    private var defaults: UserDefaults!
    private var session: FakeSession!
    private var model: SessionModel!
    private var app: AppModel!

    override func setUp() async throws {
        try XCTSkipUnless(UIScreen.main.bounds.size == Self.screen, "Not a 6.9-inch iPhone")
        defaults = UserDefaults(suiteName: "StoreScreenshotTests")
        defaults.removePersistentDomain(forName: "StoreScreenshotTests")
        session = FakeSession(noHandle: .init())
        session.encryption = EncryptionState(deviceVerified: true, recovery: .enabled)
        model = SessionModel(session: session, defaults: defaults)
        model.start()
        await eventually { self.session.roomListListener != nil }
        session.roomListListener?.onUpdate(lists: Samples.lists)
        await eventually { self.model.rooms.loaded }
        app = AppModel(core: FakeMtrx(noHandle: .init()), browser: FakeBrowser(), push: PushModel(system: FakePushSystem()))
    }

    override func tearDown() async throws {
        defaults?.removePersistentDomain(forName: "StoreScreenshotTests")
    }

    func testRooms() async throws {
        model.home.selectSpace(.space(id: "!polar"))
        model.home.tab = .spaces
        try await picture("1-spaces", "Every project\nin its place", HomeView())
    }

    func testMath() async throws {
        session.fakeTimeline.initialRows = Samples.math
        model.home.tab = .rooms
        model.home.roomsPath = ["!ice"]
        try await picture("2-math", "Formulas, typeset\nas you write them", wait: 2, HomeView())
    }

    func testDisappearing() async throws {
        session.fakeTimeline.initialRows = Samples.disappearing
        session.disappearingMode = 300
        model.home.tab = .chats
        model.home.chatsPath = ["!ann"]
        try await picture("3-disappearing", "Messages that go\nonce they are read", wait: 2, HomeView())
    }

    func testChats() async throws {
        model.home.tab = .chats
        try await picture("4-chats", "Encrypted chats,\nand notes to self", HomeView())
    }

    func testDark() async throws {
        session.fakeTimeline.initialRows = Samples.audio
        model.home.tab = .rooms
        model.home.roomsPath = ["!field"]
        try await picture("5-dark", "Voice messages,\ncalls and links", dark: true, wait: 2, HomeView())
    }

    // MARK: Drawing

    private func picture<V: View>(
        _ name: String, _ line: String, dark: Bool = false, wait: Double = 1, _ view: V
    ) async throws {
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(origin: .zero, size: Self.screen)
        window.overrideUserInterfaceStyle = dark ? .dark : .light
        window.rootViewController = UIHostingController(
            rootView: view
                .environmentObject(app)
                .environmentObject(app.push)
                .account(model))
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        try await Task.sleep(nanoseconds: UInt64(wait * 1_000_000_000))
        let format = UIGraphicsImageRendererFormat()
        format.scale = 3
        format.opaque = true
        let renderer = UIGraphicsImageRenderer(size: Self.screen, format: format)
        let shown = renderer.image { _ in
            _ = window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
            Self.drawStatusBar(dark ? .white : .black)
        }
        let picture = renderer.image { Self.draw(line, over: shown, in: $0.cgContext) }
        XCTAssertEqual(picture.cgImage?.width, 1320)
        XCTAssertEqual(picture.cgImage?.height, 2868)
        let data = try XCTUnwrap(picture.pngData())
        try data.write(to: Self.folder.appendingPathComponent("\(name).png"))
    }

    /// The line on the app's blue, and the screen below it, running off the
    /// bottom.
    private static func draw(_ line: String, over shown: UIImage, in context: CGContext) {
        UIColor(red: 0.17, green: 0.22, blue: 0.58, alpha: 1).setFill()
        context.fill(CGRect(origin: .zero, size: screen))
        let centred = NSMutableParagraphStyle()
        centred.alignment = .center
        (line as NSString).draw(
            in: CGRect(x: 16, y: 56, width: screen.width - 32, height: 110),
            withAttributes: [
                .font: UIFont.systemFont(ofSize: 38, weight: .bold), .foregroundColor: UIColor.white,
                .paragraphStyle: centred,
            ])
        let width = screen.width * 0.86
        let frame = CGRect(
            x: (screen.width - width) / 2, y: 186, width: width, height: width * screen.height / screen.width)
        let bezel = UIBezierPath(roundedRect: frame.insetBy(dx: -7, dy: -7), cornerRadius: 55)
        UIColor.black.setFill()
        bezel.fill()
        UIBezierPath(roundedRect: frame, cornerRadius: 48).addClip()
        shown.draw(in: frame)
    }

    /// Drawing a window leaves out the status bar, which is the system's.
    private static func drawStatusBar(_ color: UIColor) {
        ("9:41" as NSString).draw(
            at: CGPoint(x: 58, y: 21),
            withAttributes: [.font: UIFont.systemFont(ofSize: 17, weight: .semibold), .foregroundColor: color])
        var x = screen.width - 40
        for symbol in ["battery.100percent", "wifi", "cellularbars"] {
            let size = UIImage.SymbolConfiguration(pointSize: 16, weight: .medium)
            guard
                let image = UIImage(systemName: symbol, withConfiguration: size)?
                    .withTintColor(color, renderingMode: .alwaysOriginal)
            else { continue }
            x -= image.size.width
            image.draw(at: CGPoint(x: x, y: 31 - image.size.height / 2))
            x -= 6
        }
    }

    private static var folder: URL {
        let path = ProcessInfo.processInfo.environment["SCREENSHOTS_DIR"]
        let folder = path.map { URL(fileURLWithPath: $0) }
            ?? FileManager.default.temporaryDirectory.appendingPathComponent("store-screenshots")
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        return folder
    }
}

/// Made-up people, rooms and messages.
private enum Samples {
    /// The status bar's time, today.
    static let now = Calendar.current.startOfDay(for: Date()).addingTimeInterval(9 * 3_600 + 41 * 60)

    static let lists = Make.lists(
        [
            Make.room(
                "!ice", name: "Ice sheets", unread: 2, lastActivity: now.addingTimeInterval(-300),
                topic: Make.topic(
                    "Models, data and papers",
                    calls: [Make.link("https://meet.example.org/ice", title: "Weekly")]),
                members: 6),
            Make.room("!sea", name: "Sea ice", lastActivity: now.addingTimeInterval(-1_800), members: 9),
            Make.room(
                "!field", name: "Fieldwork 2027", unread: 1, lastActivity: now.addingTimeInterval(-2_400),
                topic: Make.topic(
                    "Spring campaign", calls: [Make.link("https://meet.example.org/field", title: "Planning")]),
                members: 5),
            Make.room("!paper", name: "Melt paper", lastActivity: now.addingTimeInterval(-7_000), members: 3),
            Make.room("!review", name: "Review", lastActivity: now.addingTimeInterval(-90_000), members: 4),
            Make.room("!coffee", name: "Coffee", lastActivity: now.addingTimeInterval(-9_000), members: 12),
            Make.room(
                "!notes", kind: .direct, name: "Notes to self", directUser: "@me:example.org",
                lastActivity: now.addingTimeInterval(-3_000)),
            chat("ann", "Ann Lindqvist", -120, unread: 1), chat("bob", "Bob Meyer", -5_400),
            chat("cy", "Cy Park", -12_000), chat("dee", "Dee Okafor", -86_400), chat("eli", "Eli Moreau", -180_000),
            chat("fay", "Fay Tanaka", -270_000),
            Make.room("!polar", kind: .space, name: "Polar lab", members: 12),
            Make.room("!teach", kind: .space, name: "Teaching", members: 30),
        ],
        children: ["!polar": ["!ice", "!sea", "!field", "!paper", "!review", "!coffee"], "!teach": []],
        members: [
            "!polar": ["@ann:example.org", "@bob:example.org", "@dee:example.org"],
            "!teach": ["@ann:example.org", "@cy:example.org"],
        ],
        drafts: [], favourites: ["!ice"], lowPriority: [],
        categories: [TestCategory(space: "!polar", id: "papers", name: "Papers", rooms: ["!paper", "!review"])])

    private static func chat(_ user: String, _ name: String, _ ago: TimeInterval, unread: UInt64 = 0) -> RoomSummary {
        Make.room(
            "!\(user)", kind: .direct, name: name, unread: unread, directUser: "@\(user):example.org",
            lastActivity: now.addingTimeInterval(ago))
    }

    /// Minutes for `Make.event` so that messages are from this morning.
    private static func at(_ minutes: Double) -> Double {
        let nine = Calendar.current.startOfDay(for: now).addingTimeInterval(9 * 3_600)
        return nine.timeIntervalSince(Make.start) / 60 + minutes
    }

    private static func math(_ tex: String, _ before: String, _ after: String = "") -> EventContent {
        Make.text(
            before,
            text: [
                Make.paragraph([Make.plain(before)]),
                Make.paragraph([.math(formula: Formula(tex: tex, display: true), link: nil)]),
            ] + (after.isEmpty ? [] : [Make.paragraph([Make.plain(after)])]))
    }

    static let math: [TimelineRow] = [
        TimelineRow(id: "d", content: .day(date: now)),
        Make.row("1", Make.event("ann", Make.text("Morning! The new runs are in."), at: at(2), eventId: "$1")),
        Make.row(
            "2",
            Make.event(
                "ann", math("\\dot m = \\frac{G + \\tau_b u_b - q}{\\rho L}", "Melt at the base is now"), at: at(3),
                eventId: "$2"),
            firstInGroup: false),
        Make.row(
            "3",
            Make.event(
                "me",
                Make.text("Nice. With the heat flux from below?", reactions: [Reaction(key: "👍", count: 2, byUs: false, senders: [])]),
                at: at(6), own: true, eventId: "$3")),
        Make.row(
            "4",
            Make.event(
                "bob", math("q = -k \\nabla T", "Yes, conduction only:", "Friction comes next."), at: at(9), eventId: "$4")),
        Make.row(
            "5",
            Make.event(
                "me",
                Make.text(
                    "Then let's show both in the paper.",
                    replyTo: ReplyQuote(
                        eventId: "$4", state: .loaded, sender: Make.user("bob"), kind: .text,
                        body: "Yes, conduction only")),
                at: at(12), own: true, eventId: "$5")),
        Make.row("6", Make.event("ann", Make.text("I'll add the figure today."), at: at(13), eventId: "$6")),
    ]

    static let disappearing: [TimelineRow] = [
        TimelineRow(id: "d", content: .day(date: now)),
        Make.row(
            "a", Make.event("ann", Make.text("Hi! Back from the field, all in one piece."), at: at(4), eventId: "$a"),
            direct: true),
        Make.row(
            "b",
            Make.event(
                "me",
                Make.text("Welcome back! How was the ice?", reactions: [Reaction(key: "🧊", count: 1, byUs: false, senders: [])]),
                at: at(7), own: true, eventId: "$b"), direct: true),
        Make.row(
            "c", Make.event("ann", Make.text("Thinner than last year. I'll show you the data later."), at: at(9), eventId: "$c"),
            direct: true),
        Make.row("1", Make.event("ann", Make.text("Did you get the key for the lab?"), at: at(20), eventId: "$1"), direct: true),
        Make.row(
            "2",
            Make.event(
                "me", Make.text("Yes. The door code is 4711."), at: at(22), own: true, eventId: "$2",
                disappear: Make.disappearance(own: true)), direct: true),
        Make.row(
            "3",
            Make.event(
                "me", Make.text("This goes 5 minutes after you read it."), at: at(22), own: true, eventId: "$3",
                disappear: Make.disappearance(own: true)), firstInGroup: false, direct: true),
        Make.row(
            "4",
            Make.event(
                "ann", Make.text("Perfect, thanks!", reactions: [Reaction(key: "🎉", count: 1, byUs: true, senders: [])]),
                at: at(24), eventId: "$4", disappear: Make.disappearance(own: false)), direct: true),
        Make.row(
            "5", Make.event("ann", Make.text("See you at ten."), at: at(25), eventId: "$5"), firstInGroup: false,
            direct: true),
    ]

    static let audio: [TimelineRow] = [
        TimelineRow(id: "d", content: .day(date: now)),
        Make.row(
            "1",
            Make.event(
                "dee", Make.text("The flights are booked: 12 April, back on the 30th."), at: at(31), eventId: "$1")),
        Make.row(
            "2",
            Make.event(
                "dee", Make.audioMessage(Make.audio("mxc://example.org/voice", seconds: 24)), at: at(32), eventId: "$2"),
            firstInGroup: false),
        Make.row(
            "3",
            Make.event(
                "me", Make.text("Great! I'll bring the radar.", reactions: [Reaction(key: "❤️", count: 3, byUs: false, senders: [])]),
                at: at(35), own: true, eventId: "$3")),
        Make.row(
            "4",
            Make.event(
                "bob",
                Make.text(
                    "Packing list: https://wiki.example.org/field",
                    text: [
                        Make.paragraph([
                            Make.plain("Packing list: "),
                            Make.plain("https://wiki.example.org/field", link: "https://wiki.example.org/field"),
                        ])
                    ]),
                at: at(38), eventId: "$4")),
        Make.row(
            "5", Make.event("me", Make.text("Planning call at two, the button is up there."), at: at(40), own: true, eventId: "$5")),
    ]
}
