import UIKit
import XCTest
@testable import Cormux

@MainActor
final class WebBlockCacheTests: XCTestCase {
    private func picture(width: CGFloat, height: CGFloat) -> UIImage {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 3
        return UIGraphicsImageRenderer(size: CGSize(width: width, height: height), format: format).image { context in
            UIColor.gray.setFill()
            context.fill(CGRect(x: 0, y: 0, width: width, height: height))
        }
    }

    func testAPictureCostsItsPixels() {
        XCTAssertEqual(WebBlockRenderer.cost(of: picture(width: 360, height: 226)), 1080 * 678 * 4)
    }

    /// Tall diagrams at 3x are kept only up to the memory limit, not the 80 the count allows.
    func testKeptPicturesStayWithinTheMemoryLimit() {
        let renderer = WebBlockRenderer.shared
        let tall = picture(width: 360, height: 2000)
        let each = WebBlockRenderer.cost(of: tall)
        let requests = (0..<20).map {
            WebBlockRenderer.Request(
                kind: .mermaid, source: "graph TD\n A\($0) --> B \(UUID())", dark: false,
                width: 360, fontSize: 17, background: "#fff", color: "#000"
            )
        }
        for request in requests { renderer.keep(tall, for: request) }
        let kept = requests.filter { renderer.cached($0) != nil }.count
        print("TIMING kept \(kept) of \(requests.count) pictures of \(each >> 20) MB each")
        XCTAssertGreaterThan(kept, 0)
        XCTAssertLessThanOrEqual(kept * each, WebBlockRenderer.picturesCostLimit)
        // The newest is the one kept.
        XCTAssertNotNil(renderer.cached(requests.last!))
    }
}

final class CostCacheTests: XCTestCase {
    func testTheLeastRecentlyUsedGoesFirstByCountAndByCost() {
        let cache = CostCache<String, Int>(countLimit: 3, costLimit: 100)
        cache.set(1, for: "a", cost: 10)
        cache.set(2, for: "b", cost: 10)
        cache.set(3, for: "c", cost: 10)
        XCTAssertEqual(cache.value(for: "a"), 1) // a is now the most recent
        cache.set(4, for: "d", cost: 10)
        XCTAssertNil(cache.value(for: "b"), "over the count, the least recently used goes")
        XCTAssertEqual(cache.count, 3)
        cache.set(5, for: "e", cost: 85)
        XCTAssertEqual(cache.totalCost, 95)
        XCTAssertEqual(cache.value(for: "e"), 5)
        XCTAssertEqual(cache.value(for: "d"), 4)
        XCTAssertNil(cache.value(for: "a"))
        cache.set(6, for: "huge", cost: 101)
        XCTAssertNil(cache.value(for: "huge"), "what costs more than the limit isn't kept")
        cache.set(7, for: "d", cost: 1)
        XCTAssertEqual(cache.totalCost, 86, "replacing an entry replaces its cost")
    }
}

@MainActor
final class WebBlockSizeTests: XCTestCase {
    /// A picture let go for memory still leaves its size, so the block redraws in place.
    func testADrawnSizeOutlivesItsPicture() {
        let renderer = WebBlockRenderer.shared
        func request(_ n: Int) -> WebBlockRenderer.Request {
            .init(kind: .mermaid, source: "graph TD\n A\(n) --> B \(UUID())", dark: true,
                  width: 360, fontSize: 17, background: "#000", color: "#fff")
        }
        let first = request(0)
        let format = UIGraphicsImageRendererFormat()
        format.scale = 3
        let image = UIGraphicsImageRenderer(size: CGSize(width: 360, height: 2000), format: format).image { _ in }
        renderer.keep(image, for: first)
        for n in 1...3 { renderer.keep(image, for: request(n)) }
        XCTAssertNil(renderer.cached(first), "the picture was let go")
        XCTAssertEqual(renderer.drawnSize(first), CGSize(width: 360, height: 2000))
    }
}
