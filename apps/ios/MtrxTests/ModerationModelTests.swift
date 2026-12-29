import MtrxFFI
import XCTest
@testable import Mtrx

/// Blocking people and reporting, as the library does them.
@MainActor
final class ModerationModelTests: XCTestCase {
    private var session: FakeSession!
    private var model: ModerationModel!
    private let bob = "@bob:example.org"

    override func setUp() async throws {
        session = FakeSession(noHandle: .init())
        model = ModerationModel(session: session)
        model.start()
    }

    func testBlocksAndUnblocks() async {
        await model.setBlocked(bob, true).value
        await eventually { self.model.isBlocked(self.bob) }
        await model.setBlocked(bob, false).value
        await eventually { !self.model.isBlocked(self.bob) }
        XCTAssertEqual(session.changes, ["block \(bob)", "unblock \(bob)"])
    }

    func testAFailedBlockSaysWhy() async {
        session.changeError = MtrxError.Other(reason: "Offline")
        await model.setBlocked(bob, true).value
        XCTAssertEqual(model.error, "Offline")
        XCTAssertFalse(model.isBlocked(bob))
    }

    func testReportsAMessageAndBlocksItsSender() async {
        var done = false
        let message = ReportSubject.message(roomId: "!a", eventId: "$1", sender: bob, senderName: "Bob")
        await model.report(message, reason: "Spam", block: true) {
            done = true
        } failed: { XCTFail($0) }.value
        XCTAssertTrue(done)
        XCTAssertEqual(session.changes, ["report !a $1: Spam", "block \(bob)"])
    }

    func testReportsAPersonOnly() async {
        await model.report(.person(userId: bob, name: "Bob"), reason: "", block: false) {
        } failed: { XCTFail($0) }.value
        XCTAssertEqual(session.changes, ["report \(bob): "])
    }

    func testAFailedReportSaysWhyAndBlocksNobody() async {
        session.changeError = MtrxError.Other(reason: "Offline")
        var failure: String?
        await model.report(.person(userId: bob, name: "Bob"), reason: "", block: true) {
            XCTFail("Not sent")
        } failed: { failure = $0 }.value
        XCTAssertEqual(failure, "Offline")
        XCTAssertEqual(session.changes, [])
    }
}
