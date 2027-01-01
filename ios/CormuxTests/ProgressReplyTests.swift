import XCTest
@testable import Cormux

final class ProgressReplyTests: XCTestCase {
    private func item(_ id: String, _ kind: TimelineItem.Kind) -> TimelineItem {
        TimelineItem(id: id, seq: 0, atMs: 0, kind: kind)
    }

    func testRepliesFollowedByToolsInTheirTurnAreProgressButTheAnswerIsNot() {
        let items = [
            item("u1", .user("go")),
            item("r1", .reply("a")),
            item("t1", .toolRun([])),
            item("r2", .reply("b")),
            item("t2", .toolRun([])),
            item("answer", .reply("done")),
            item("w1", .worked(startedAtMs: 0)),
        ]
        XCTAssertEqual(Timeline.progressReplyIds(items), ["r1", "r2"])
    }

    func testTheReplyBeingWrittenStaysFullStrengthUntilAToolFollows() {
        var items = [item("u1", .user("go")), item("t1", .toolRun([])), item("r1", .reply("a"))]
        XCTAssertTrue(Timeline.progressReplyIds(items).isEmpty)
        items.append(item("t2", .toolRun([])))
        XCTAssertEqual(Timeline.progressReplyIds(items), ["r1"])
    }

    func testDoesNotReachAcrossTurns() {
        let items = [
            item("u1", .user("go")),
            item("answer", .reply("done")),
            item("w1", .worked(startedAtMs: 0)),
            item("u2", .user("again")),
            item("t1", .toolRun([])),
        ]
        XCTAssertTrue(Timeline.progressReplyIds(items).isEmpty)
    }
}
