import UIKit
import XCTest
@testable import Cormux

/// Serves every request with `StubProtocol.body` and counts them.
final class StubProtocol: URLProtocol {
    nonisolated(unsafe) static var body = Data()
    nonisolated(unsafe) static var requests = 0

    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        Self.requests += 1
        let response = HTTPURLResponse(url: request.url!, statusCode: 200, httpVersion: nil, headerFields: nil)!
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: Self.body)
        client?.urlProtocolDidFinishLoading(self)
    }
    override func stopLoading() {}
}

final class MemoryBoundsTests: XCTestCase {
    private func stubbedAPI() -> RunnerAPI {
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [StubProtocol.self]
        return RunnerAPI(endpoint: Endpoint(host: "100.64.0.9", port: 47600), token: "t", session: URLSession(configuration: config))
    }

    /// A long session of threads with pictures keeps only so much of them.
    func testMediaBytesAreKeptWithinTheLimit() async {
        StubProtocol.body = Data(repeating: 7, count: 1 << 20)
        StubProtocol.requests = 0
        let resolver = MediaResolver()
        let api = stubbedAPI()
        for index in 0..<60 {
            let data = await resolver.fileData(name: "thumb-\(index).png", api: api)
            XCTAssertEqual(data?.count, 1 << 20)
        }
        let held = await resolver.heldImageBytes
        XCTAssertLessThanOrEqual(held, MediaResolver.imageCostLimit)
        XCTAssertGreaterThan(held, 0)
        // The most recent is served without asking the Mac again.
        let before = StubProtocol.requests
        _ = await resolver.fileData(name: "thumb-59.png", api: api)
        XCTAssertEqual(StubProtocol.requests, before)
        // And one let go is asked for again.
        _ = await resolver.fileData(name: "thumb-0.png", api: api)
        XCTAssertEqual(StubProtocol.requests, before + 1)
    }

    /// Opening thread after thread keeps the history of only the last few closed.
    @MainActor
    func testClosedThreadsLetGoOfTheirHistory() async throws {
        let name = "MemoryBoundsTests-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        let client = RunnerClient(tokens: MemoryTokenStore(), defaults: defaults)
        let chunk = TranscriptEvent.messageChunk(role: "agent", text: "hello")
        var stores: [ThreadStore] = []
        for index in 0..<20 {
            let store = client.store(for: "t\(index)")
            await store.open()
            store.receive(StreamedEvent(seq: 1, conversation: "c", event: chunk))
            store.applyPending()
            XCTAssertFalse(store.items.isEmpty)
            store.close()
            stores.append(store)
        }
        XCTAssertEqual(client.heldHistories, RunnerClient.closedStoresKept)
        XCTAssertFalse(stores.last!.events.isEmpty, "the thread closed last keeps its history")
        XCTAssertTrue(stores.first!.items.isEmpty)
        // A screen still holding a trimmed store gets the same store back, to read again.
        XCTAssertTrue(client.store(for: "t0") === stores.first)
    }

    /// A repo badge or message tile is decoded to the size it's shown at, not the file's.
    func testThumbnailsAreDecodedToTheirTileSize() async throws {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let big = UIGraphicsImageRenderer(size: CGSize(width: 3000, height: 2000), format: format).image { context in
            UIColor.orange.setFill()
            context.fill(CGRect(x: 0, y: 0, width: 3000, height: 2000))
        }
        let data = try XCTUnwrap(big.pngData())
        let tileImage = await ImageDecoding.filling(data, side: 240)
        let tile = try XCTUnwrap(tileImage)
        XCTAssertEqual(tile.size, CGSize(width: 360, height: 240), "the short edge covers the tile")
        let badgeImage = await ImageDecoding.filling(data, side: 64)
        let badge = try XCTUnwrap(badgeImage)
        XCTAssertEqual(badge.size, CGSize(width: 96, height: 64))
        let small = UIGraphicsImageRenderer(size: CGSize(width: 40, height: 30), format: format).image { _ in }
        let smallData = try XCTUnwrap(small.pngData())
        let keptImage = await ImageDecoding.filling(smallData, side: 240)
        let kept = try XCTUnwrap(keptImage)
        XCTAssertEqual(kept.size, CGSize(width: 40, height: 30), "never made bigger")

        // What the main thread pays to draw the tile the first time: before, the whole file
        // was decoded there; now only the small picture, decoded already, is drawn.
        let clock = ContinuousClock()
        let out = UIGraphicsImageRenderer(size: CGSize(width: 80, height: 80))
        var before = Duration.zero
        var after = Duration.zero
        for _ in 0..<5 {
            let fresh = try XCTUnwrap(UIImage(data: data))
            before += clock.measure { _ = out.image { _ in fresh.draw(in: CGRect(x: 0, y: 0, width: 80, height: 80)) } }
            let decodedImage = await ImageDecoding.filling(data, side: 240)
            let decoded = try XCTUnwrap(decodedImage)
            after += clock.measure { _ = out.image { _ in decoded.draw(in: CGRect(x: 0, y: 0, width: 80, height: 80)) } }
        }
        print("TIMING first draw of an 80 pt tile from a 3000x2000 PNG, 5 times: UIImage(data:) \(before), downsampled \(after)")
        XCTAssertLessThan(after * 5, before)
    }
}
