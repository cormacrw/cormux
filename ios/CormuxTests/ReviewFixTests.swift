import UIKit
import XCTest
@testable import Cormux

@MainActor
final class StaleApprovalTests: XCTestCase {
    /// A thread whose first read failed still folds streamed events. A snapshot that answers
    /// its card must reach the rows, not only the next full read.
    func testAnApprovalAnsweredBeforeTheThreadLoadsIsShownAnswered() throws {
        let store = ThreadStore(threadId: "t", client: nil)
        let card = try Fixture.parse(ApprovalPayload.self, #"{"title":"Use Bash","what":"ls","why":"Bash","okLabel":"Approve","noLabel":"Deny"}"#)
        store.receive(StreamedEvent(seq: 1, conversation: "c", event: .permission(id: "p1", card: card, autoApproved: false)))
        store.applyPending()
        XCTAssertFalse(store.loaded)
        guard case .approval(let before)? = store.items.first?.kind else { return XCTFail("expected a card") }
        XCTAssertEqual(before.state, .pending)

        let answered = try Fixture.parse(ApprovalRow.self, """
        {"id":"p1","threadId":"t","status":"approved","tool":"x","payload":
         {"title":"Use Bash","what":"ls","okLabel":"Approve","noLabel":"Deny","resolvedAtMs":5000}}
        """)
        store.approvalsChanged([answered])
        store.receive(StreamedEvent(seq: 2, conversation: "c", event: .messageChunk(role: "agent", text: "Done")))
        store.applyPending()
        guard case .approval(let after)? = store.items.first?.kind else { return XCTFail("expected a card") }
        XCTAssertEqual(after.state, .approved)
    }
}

/// Stores a screen on the navigation stack may still hold: a pushed-over thread has closed its
/// store, but popping back shows it again, with the same store and its history.
@MainActor
final class StoresOnTheStackTests: XCTestCase {
    private func client() throws -> RunnerClient {
        let name = "StoresOnTheStackTests-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        addTeardownBlock { defaults.removePersistentDomain(forName: name) }
        return RunnerClient(tokens: MemoryTokenStore(), defaults: defaults)
    }

    private func visit(_ client: RunnerClient, _ threadId: String) async -> ThreadStore {
        let store = client.store(for: threadId)
        await store.open()
        store.receive(StreamedEvent(seq: 1, conversation: "c", event: .messageChunk(role: "agent", text: "hi")))
        store.applyPending()
        store.close()
        return store
    }

    /// Thread A under more pushed threads than are kept: popping back to A finds its history.
    func testAThreadUnderManyPushedThreadsKeepsItsHistory() async throws {
        let client = try client()
        var stack = ["A"]
        client.threadsOnStack = Set(stack)
        let a = await visit(client, "A")
        for index in 0..<(RunnerClient.closedStoresKept + 4) {
            stack.append("t\(index)")
            client.threadsOnStack = Set(stack)
            _ = await visit(client, "t\(index)")
        }
        XCTAssertFalse(a.items.isEmpty, "A is still on the stack, so its history stays")
        XCTAssertTrue(client.store(for: "A") === a)
        // Once everything is popped, the old histories can go.
        client.threadsOnStack = []
        XCTAssertLessThanOrEqual(client.heldHistories, RunnerClient.closedStoresKept)
    }

    /// A thread whose workspace leaves the snapshot and comes back keeps the store its screen holds.
    func testAThreadOnTheStackKeepsItsStoreWhenItLeavesTheSnapshot() async throws {
        let client = try client()
        var model = HomeModel(snapshot: try Fixture.decode(Snapshot.self, "snapshot"))
        client.adopt(model)
        let id = try XCTUnwrap(model.all.first?.id)
        client.threadsOnStack = [id, "settings-over-it"]
        let held = await visit(client, id)
        let full = model
        model.version += 1
        model.working.removeAll { $0.id == id }
        model.waiting.removeAll { $0.id == id }
        client.adopt(model)
        var back = full
        back.version += 2
        client.adopt(back)
        XCTAssertTrue(client.store(for: id) === held, "events for the thread reach the store its screen shows")
        XCTAssertFalse(held.items.isEmpty)
    }
}
