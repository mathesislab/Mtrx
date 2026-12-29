import MtrxFFI
import XCTest
@testable import Mtrx

/// Registering this iPhone for push notifications, and what clears them.
@MainActor
final class PushModelTests: XCTestCase {
    private var defaults: UserDefaults!
    private var session: FakeSession!
    private var system: FakePushSystem!
    private var push: PushModel!
    private let token = Data([0xab, 0x01])

    override func setUp() async throws {
        defaults = UserDefaults(suiteName: "PushModelTests")
        defaults.removePersistentDomain(forName: "PushModelTests")
        session = FakeSession(noHandle: .init())
        system = FakePushSystem()
        push = PushModel(system: system, defaults: defaults, appId: "app")
    }

    override func tearDown() async throws {
        defaults.removePersistentDomain(forName: "PushModelTests")
    }

    private func register() async {
        await push.opened(session).value
        await push.received(token).value
        XCTAssertEqual(push.state, .registered)
        system.calls = []
        session.changes = []
    }

    func testSignedInItAsksThenRegistersTheToken() async {
        await push.opened(session).value
        XCTAssertEqual(system.calls, ["ask", "register"])
        XCTAssertEqual(push.state, .registering)
        await push.received(token).value
        XCTAssertEqual(session.changes, ["push app ab01"])
        XCTAssertEqual(push.state, .registered)
    }

    func testANewTokenReplacesTheOldOne() async {
        await register()
        await push.received(Data([0xcd])).value
        XCTAssertEqual(session.changes, ["no push ab01", "push app cd"])
    }

    func testNotAllowedThenAllowedInSettings() async {
        system.answer = false
        await push.opened(session).value
        XCTAssertEqual(push.state, .denied)
        XCTAssertFalse(system.calls.contains("register"))
        system.permission = true
        await push.refresh().value
        XCTAssertEqual(push.state, .registering)
        XCTAssertEqual(system.calls.last, "register")
    }

    func testTurnedOffItStopsAndStaysOff() async {
        await register()
        await push.setEnabled(false).value
        XCTAssertEqual(session.changes, ["no push ab01"])
        XCTAssertEqual(push.state, .off)
        let again = PushModel(system: system, defaults: defaults, appId: "app")
        system.calls = []
        await again.opened(session).value
        XCTAssertEqual(again.state, .off)
        XCTAssertEqual(system.calls, [])
        await again.setEnabled(true).value
        XCTAssertEqual(system.calls, ["register"])
    }

    func testSigningOutStopsThePushes() async {
        await register()
        await push.closing()
        XCTAssertEqual(session.changes, ["no push ab01"])
        XCTAssertTrue(system.calls.contains("unregister"))
        XCTAssertTrue(system.calls.contains("clear all"))
        // A token still on its way is not registered.
        await push.received(token).value
        XCTAssertEqual(session.changes, ["no push ab01"])
    }

    func testAFailureSaysWhyAndIsTriedAgain() async {
        await push.opened(session).value
        session.changeError = MtrxError.Other(reason: "Offline")
        await push.received(token).value
        XCTAssertEqual(push.state, .failed("Offline"))
        session.changeError = nil
        await push.refresh().value
        await push.received(token).value
        XCTAssertEqual(push.state, .registered)
    }

    func testBuildsFromXcodeUseApplesSandbox() {
        let profile = "<key>aps-environment</key>\n\t\t<string>development</string>"
        XCTAssertEqual(PushEnvironment.appId(profile: profile), "org.mathesislab.mtrx.dev")
        XCTAssertEqual(
            PushEnvironment.appId(profile: profile.replacingOccurrences(of: "development", with: "production")),
            "org.mathesislab.mtrx")
        XCTAssertEqual(PushEnvironment.appId(profile: nil), "org.mathesislab.mtrx")
    }

    /// The app's own: the open room shows no banner and clears its
    /// notifications, a tapped one opens its room once signed in.
    func testNotificationsOfTheOpenRoom() async throws {
        let core = RestoringMtrx(noHandle: .init())
        core.session = session
        let app = AppModel(core: core, browser: FakeBrowser(), push: push)
        app.scenePhaseChanged(.active)
        app.open(room: "!ann", kind: .direct)
        await app.start()?.value
        guard case .signedIn(let model) = app.phase else { return XCTFail("Not signed in") }
        XCTAssertEqual(model.home.chatsPath, ["!ann"])
        XCTAssertEqual(model.home.tab, .chats)
        XCTAssertFalse(app.shows(notificationOf: "!ann"))
        XCTAssertTrue(app.shows(notificationOf: "!lab"))
        XCTAssertTrue(system.calls.contains("clear !ann"))
        app.open(room: "!lab", kind: .room)
        XCTAssertTrue(system.calls.contains("clear !lab"))
        XCTAssertTrue(app.shows(notificationOf: "!ann"))
    }
}

private final class RestoringMtrx: Mtrx, @unchecked Sendable {
    var session: Session?

    override func restore() async throws -> Session? { session }
}
