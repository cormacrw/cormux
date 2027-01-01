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
