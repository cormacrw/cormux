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

/// Answers every request after `delay` seconds, and counts them.
final class SlowStubProtocol: URLProtocol {
    nonisolated(unsafe) static var requests = 0
    static let delay = 0.6

    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        Self.requests += 1
        DispatchQueue.global().asyncAfter(deadline: .now() + Self.delay) { [self] in
            let response = HTTPURLResponse(url: request.url!, statusCode: 200, httpVersion: nil, headerFields: nil)!
            client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: Data(repeating: 1, count: 1000))
            client?.urlProtocolDidFinishLoading(self)
        }
    }
    override func stopLoading() {}
}

final class MediaResolverClearTests: XCTestCase {
    private func slowAPI() -> RunnerAPI {
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [SlowStubProtocol.self]
        return RunnerAPI(endpoint: Endpoint(host: "100.64.0.9", port: 47600), token: "t", session: URLSession(configuration: config))
    }

    private func pause(_ seconds: Double) async {
        try? await Task.sleep(nanoseconds: UInt64(seconds * 1_000_000_000))
    }

    /// Re-pairing clears what's held; a read from before it that lands after keeps nothing,
    /// and doesn't unhook a read started since.
    func testAReadFromBeforeAClearLeavesNothingBehind() async {
        SlowStubProtocol.requests = 0
        let resolver = MediaResolver()
        let api = slowAPI()
        let old = Task { await resolver.fileData(name: "shot.png", api: api) }
        await pause(0.3)
        await resolver.clear()
        let fresh = Task { await resolver.fileData(name: "shot.png", api: api) }
        _ = await old.value
        let heldAfterOld = await resolver.heldImageBytes
        XCTAssertEqual(heldAfterOld, 0, "the old Mac's bytes aren't kept after a clear")
        // Asked again while the read started after the clear is still under way: it joins that.
        let joined = Task { await resolver.fileData(name: "shot.png", api: api) }
        _ = await fresh.value
        _ = await joined.value
        XCTAssertEqual(SlowStubProtocol.requests, 2)
        let heldAfterFresh = await resolver.heldImageBytes
        XCTAssertEqual(heldAfterFresh, 1000)
    }

    /// Image bytes are let go when the system asks for memory back.
    func testAMemoryWarningLetsGoOfImageBytes() async {
        StubProtocol.body = Data(repeating: 2, count: 5000)
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [StubProtocol.self]
        let api = RunnerAPI(endpoint: Endpoint(host: "100.64.0.9", port: 47600), token: "t", session: URLSession(configuration: config))
        let resolver = MediaResolver()
        _ = await resolver.fileData(name: "a.png", api: api)
        let before = await resolver.heldImageBytes
        XCTAssertEqual(before, 5000)
        await MainActor.run {
            NotificationCenter.default.post(name: UIApplication.didReceiveMemoryWarningNotification, object: nil)
        }
        await pause(0.2)
        let after = await resolver.heldImageBytes
        XCTAssertEqual(after, 0)
    }
}
