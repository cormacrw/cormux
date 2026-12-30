import XCTest
@testable import Cormux

final class SyncTests: XCTestCase {
    func testHelloFetchesOnlyWhenTheVersionMoved() {
        var sync = SnapshotSync()
        XCTAssertEqual(sync.hello(version: 4), .fetch)
        XCTAssertEqual(sync.fetched(version: 4), .none)
        // A reconnect that finds nothing changed costs no snapshot.
        sync.connectionOpened()
        XCTAssertEqual(sync.hello(version: 4), .none)
        // One that finds the Mac moved on while away reads again.
        sync.connectionOpened()
        XCTAssertEqual(sync.hello(version: 9), .fetch)
    }

    func testEveryStateChangeRefetches() {
        var sync = SnapshotSync()
        _ = sync.hello(version: 1)
        _ = sync.fetched(version: 1)
        XCTAssertEqual(sync.stateChanged(version: 2), .fetch)
        XCTAssertEqual(sync.fetched(version: 2), .none)
        XCTAssertEqual(sync.stateChanged(version: 3), .fetch)
        XCTAssertEqual(sync.gaps, 0)
    }

    func testChangesDuringAReadAreCoalescedIntoOneMore() {
        var sync = SnapshotSync()
        _ = sync.hello(version: 1)
        XCTAssertEqual(sync.stateChanged(version: 2), .none, "a read is already under way")
        XCTAssertEqual(sync.stateChanged(version: 3), .none)
        // The read started before those changes: it comes back stale, so one more is owed.
        XCTAssertEqual(sync.fetched(version: 1), .fetch)
        XCTAssertEqual(sync.fetched(version: 3), .none)
    }

    func testAReadThatAlreadyHoldsTheChangeIsEnough() {
        var sync = SnapshotSync()
        _ = sync.hello(version: 1)
        XCTAssertEqual(sync.stateChanged(version: 2), .none)
        XCTAssertEqual(sync.fetched(version: 2), .none)
    }

    func testAGapInVersionsForcesAnotherRead() {
        var sync = SnapshotSync()
        _ = sync.hello(version: 1)
        _ = sync.fetched(version: 1)
        XCTAssertEqual(sync.stateChanged(version: 2), .fetch)
        // 3 never arrived. Whatever the read under way returns, another follows.
        XCTAssertEqual(sync.stateChanged(version: 4), .none)
        XCTAssertEqual(sync.gaps, 1)
        XCTAssertEqual(sync.fetched(version: 4), .fetch)
        XCTAssertEqual(sync.fetched(version: 4), .none)
    }

    func testAGapWithNoReadUnderWayFetchesAtOnce() {
        var sync = SnapshotSync()
        _ = sync.hello(version: 1)
        _ = sync.fetched(version: 1)
        XCTAssertEqual(sync.stateChanged(version: 5), .fetch)
        XCTAssertEqual(sync.gaps, 1)
    }

    func testResyncAlwaysReadsAgain() {
        var sync = SnapshotSync()
        _ = sync.hello(version: 1)
        _ = sync.fetched(version: 1)
        XCTAssertEqual(sync.resync(), .fetch)
        XCTAssertEqual(sync.resync(), .none)
        XCTAssertEqual(sync.fetched(version: 1), .fetch, "the second resync came after the read began")
        XCTAssertEqual(sync.fetched(version: 1), .none)
    }

    func testAFailedReadLeavesTheNextChangeFreeToFetch() {
        var sync = SnapshotSync()
        XCTAssertEqual(sync.hello(version: 1), .fetch)
        sync.fetchFailed()
        XCTAssertEqual(sync.stateChanged(version: 2), .fetch)
    }

    func testBackoffDoublesToACapAndResets() {
        var backoff = Backoff()
        let delays = (0..<8).map { _ in backoff.next(jitter: 0.5) }
        XCTAssertEqual(delays, [0.5, 1, 2, 4, 8, 15, 15, 15])
        backoff.reset()
        XCTAssertEqual(backoff.next(jitter: 0.5), 0.5)
        // Jitter keeps a delay within a quarter of its step.
        var jittered = Backoff()
        XCTAssertEqual(jittered.next(jitter: 0), 0.375)
        XCTAssertEqual(jittered.next(jitter: 0.999), 1.2495, accuracy: 0.001)
    }

    // MARK: The three states

    private let health = Health(app: "cormux", version: "0", name: "Mac")

    func testAHealthCheckThatFailsMeansUnreachable() async {
        let state = await LinkDiagnosis.after(
            failure: RunnerError.unreachable("closed"),
            health: { throw RunnerError.unreachable("timed out") },
            authorised: { XCTFail("not asked when the Mac doesn't answer") }
        )
        XCTAssertEqual(state, .unreachable)
    }

    func testA401MeansNotPaired() async {
        let fromRoute = await LinkDiagnosis.after(
            failure: RunnerError.unreachable("closed"),
            health: { self.health },
            authorised: { throw RunnerError.unauthorized }
        )
        XCTAssertEqual(fromRoute, .notPaired)
        let fromHandshake = await LinkDiagnosis.after(
            failure: RunnerError.unauthorized,
            health: { XCTFail("a 401 needs no second opinion"); return self.health },
            authorised: {}
        )
        XCTAssertEqual(fromHandshake, .notPaired)
    }

    func testAMacThatAnswersAndStillWelcomesThePhoneIsRetried() async {
        let state = await LinkDiagnosis.after(
            failure: RunnerError.unreachable("closed"),
            health: { self.health },
            authorised: {}
        )
        XCTAssertEqual(state, .connecting)
    }
}
