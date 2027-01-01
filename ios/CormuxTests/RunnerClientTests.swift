import XCTest
@testable import Cormux

/// A token store that counts its reads, standing in for the Keychain.
private final class CountingTokenStore: TokenStore {
    var token: String?
    var reads = 0
    init(_ token: String?) { self.token = token }
    func read() -> String? {
        reads += 1
        return token
    }
    func write(_ token: String) throws { self.token = token }
    func delete() { token = nil }
}

@MainActor
final class RunnerClientTests: XCTestCase {
    private func pairedDefaults() throws -> UserDefaults {
        let name = "RunnerClientTests-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        addTeardownBlock { defaults.removePersistentDomain(forName: name) }
        let pairing = Pairing(endpoint: Endpoint(host: "100.64.0.1", port: 47600), macName: "Mac")
        defaults.set(try JSONEncoder().encode(pairing), forKey: "pairing")
        return defaults
    }

    func testTheTokenIsReadFromTheKeychainOnceNotOnEveryRequest() throws {
        let tokens = CountingTokenStore("secret")
        let client = RunnerClient(tokens: tokens, defaults: try pairedDefaults())
        let readsAtLaunch = tokens.reads
        for _ in 0..<50 {
            XCTAssertEqual(client.api?.token, "secret")
        }
        XCTAssertEqual(tokens.reads, readsAtLaunch, "api reads the token it holds, not the Keychain")
        XCTAssertLessThanOrEqual(readsAtLaunch, 1)
    }

    func testUnpairingForgetsTheHeldToken() throws {
        let tokens = CountingTokenStore("secret")
        let client = RunnerClient(tokens: tokens, defaults: try pairedDefaults())
        XCTAssertNotNil(client.api)
        client.unpair()
        XCTAssertNil(client.api)
        XCTAssertNil(tokens.token)
    }

    func testAPortChangeKeepsTheToken() throws {
        let client = RunnerClient(tokens: CountingTokenStore("secret"), defaults: try pairedDefaults())
        client.setPort(47601)
        client.stop()
        XCTAssertEqual(client.api?.endpoint.port, 47601)
        XCTAssertEqual(client.api?.token, "secret")
    }
}

/// What an open thread's screen depends on. SwiftUI draws a view again when something it read
/// through Observation changes; these read what `ThreadScreen` reads.
@MainActor
final class ThreadScreenIsolationTests: XCTestCase {
    private final class Flag: @unchecked Sendable { var fired = false }

    private func fires(_ read: @escaping () -> Void, when change: () -> Void) -> Bool {
        let flag = Flag()
        withObservationTracking(read) { flag.fired = true }
        change()
        return flag.fired
    }

    func testActivityInAnotherThreadLeavesTheOpenThreadAlone() throws {
        let name = "ThreadScreenIsolationTests-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        let client = RunnerClient(tokens: MemoryTokenStore(), defaults: defaults)
        var model = HomeModel(snapshot: try Fixture.decode(Snapshot.self, "snapshot"))
        let threads = model.all
        XCTAssertGreaterThanOrEqual(threads.count, 2, "the fixture has two threads to tell apart")
        client.adopt(model)
        let open = threads[0].id
        let store = client.store(for: open)
        XCTAssertEqual(store.summary, threads[0])

        // Another thread moves, and the snapshot's version with it.
        func touchOther(_ model: inout HomeModel) {
            model.version += 1
            if let index = model.working.firstIndex(where: { $0.id != open }) {
                model.working[index].lastActivityMs = (model.working[index].lastActivityMs ?? 0) + 1000
            } else if let index = model.waiting.firstIndex(where: { $0.id != open }) {
                model.waiting[index].lastActivityMs = (model.waiting[index].lastActivityMs ?? 0) + 1000
            }
        }
        touchOther(&model)
        XCTAssertTrue(
            fires({ _ = client.home?.thread(open) }, when: { client.adopt(model) }),
            "reading the snapshot, as the screen did, redraws it for another thread's activity"
        )
        touchOther(&model)
        XCTAssertFalse(
            fires({ _ = client.store(for: open).summary }, when: { client.adopt(model) }),
            "the store's summary doesn't change for another thread"
        )

        // The open thread's own change does reach it.
        model.version += 1
        if let index = model.working.firstIndex(where: { $0.id == open }) {
            model.working[index].title = "Renamed"
        } else if let index = model.waiting.firstIndex(where: { $0.id == open }) {
            model.waiting[index].title = "Renamed"
        }
        XCTAssertTrue(fires({ _ = client.store(for: open).summary }, when: { client.adopt(model) }))
        XCTAssertEqual(store.summary?.title, "Renamed")
    }
}
