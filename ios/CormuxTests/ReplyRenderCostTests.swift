import SwiftUI
import XCTest
@testable import Cormux

/// What a reply's body costs when it runs again with the same reply.
@MainActor
final class ReplyRenderCostTests: XCTestCase {
    /// A long reply with every kind of block the parser looks for.
    private let reply: String = {
        var parts: [String] = []
        for index in 0..<12 {
            parts.append("""
            ## Part \(index)

            Some prose with **bold**, `code`, a [link](https://example.com) and ![shot](/tmp/shot-\(index).png).

            ```diff
            --- a/src/file\(index).ts
            +++ b/src/file\(index).ts
            @@ -1,3 +1,3 @@
            -const a = 1
            +const a = 2
             keep
            ```

            ```json
            {"name": "thing \(index)", "values": [1, 2, 3, 4, 5, 6, 7, 8], "nested": {"deep": {"deeper": true}}, "more": "text to make it long enough"}
            ```

            ```
            \u{1B}[32m ✓ \u{1B}[0m src/a.test.ts (12 tests) 40ms
             Test Files  1 passed (1)
                  Tests  12 passed (12)
            ```

            | a | b |
            | - | - |
            | 1 | 2 |
            """)
        }
        return parts.joined(separator: "\n\n")
    }()

    func testARepeatedParseIsServedFromTheCache() {
        let expected = ReplyParser.parse(reply, streaming: false)
        XCTAssertEqual(ReplyParser.parseCached(reply, streaming: false), expected)
        XCTAssertEqual(ReplyParser.parseCached(reply, streaming: false), expected)
        // A reply still being written is parsed as written, and its last block left as prose.
        XCTAssertEqual(ReplyParser.parseCached(reply, streaming: true), ReplyParser.parse(reply, streaming: true))

        let clock = ContinuousClock()
        let runs = 50
        let uncached = clock.measure { for _ in 0..<runs { _ = ReplyParser.parse(reply, streaming: false) } }
        let cached = clock.measure { for _ in 0..<runs { _ = ReplyParser.parseCached(reply, streaming: false) } }
        print("TIMING \(runs) parses of a \(reply.utf8.count)-byte reply: parsed \(uncached), cached \(cached)")
        XCTAssertLessThan(cached * 20, uncached)
    }

    func testTheMarkdownThemeIsBuiltOncePerThemeAndSize() {
        let clock = ContinuousClock()
        let runs = 2000
        let built = clock.measure { for _ in 0..<runs { _ = ReplyView.buildMarkdownTheme(.blue, size: 17) } }
        let kept = clock.measure { for _ in 0..<runs { _ = ReplyView.markdownTheme(.blue, size: 17) } }
        print("TIMING \(runs) Markdown themes: built \(built), kept \(kept)")
        XCTAssertLessThan(kept, built)
    }
}
