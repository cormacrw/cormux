import XCTest
@testable import Cormux

/// The reply blocks, with the desktop's cases from `src/lib/thread/reply/blocks/*.test.ts`
/// ported so the two parsers stay in step.
final class ReplyBlockTests: XCTestCase {
    private func blocks(_ text: String, streaming: Bool = false) -> [ReplyBlock] {
        ReplyParser.parse(text, streaming: streaming).compactMap {
            if case .block(let block) = $0 { return block }
            return nil
        }
    }

    private func fenced(_ language: String, _ body: String) -> ReplyBlock? {
        blocks("```\(language)\n\(body)\n```").first
    }

    // MARK: Chart

    private func chart(_ fields: String = "") -> ChartSpec? {
        let spec = #"{"type":"bar","labels":["a","b"],"series":[{"name":"x","values":[1,2]}]"#
            + (fields.isEmpty ? "" : ",\(fields)") + "}"
        guard case .chart(let parsed)? = fenced("chart", spec) else { return nil }
        return parsed
    }

    func testAChartIsDrawnAsTheAgentDescribedIt() {
        XCTAssertEqual(chart(#""title":"Size""#), ChartSpec(
            type: .bar, title: "Size", labels: ["a", "b"], series: [.init(name: "x", values: [1, 2])]
        ))
    }

    func testAChartThatCantBeDrawnHonestlyStaysCode() {
        XCTAssertNil(chart(#""type":"pie""#))
        XCTAssertNil(chart(#""series":[{"name":"x","values":[1]}]"#))
        XCTAssertNil(chart(#""series":[{"name":"x","values":[1,"two"]}]"#))
        XCTAssertNil(chart(#""series":[{"name":"x","values":[1,true]}]"#))
        XCTAssertNil(chart(#""labels":[]"#))
        XCTAssertNil(fenced("chart", "{not json"))
        let segments = ReplyParser.parse("```chart\n{\"type\":\"pie\"}\n```", streaming: false)
        guard case .markdown(let prose)? = segments.first else { return XCTFail("expected code") }
        XCTAssertTrue(prose.contains("```chart"))
    }

    func testAChartDrawsNoMoreSeriesThanThePaletteHasColours() {
        let series = (0 ..< 7).map { #"{"name":"s\#($0)","values":[1,2]}"# }.joined(separator: ",")
        XCTAssertEqual(chart(#""series":[\#(series)]"#)?.series.count, 5)
    }

    func testChartTicksLandOnRoundNumbersPastTheTop() {
        XCTAssertEqual(ChartSpec.ticks(max: 87), [0, 25, 50, 75, 100])
        XCTAssertEqual(ChartSpec.ticks(max: 0), [0, 1])
        XCTAssertEqual(ChartSpec.ticks(max: 410), [0, 200, 400, 600])
    }

    // MARK: Diff

    func testADiffCountsChangesAndNamesTheFile() {
        guard case .diff(let diff)? = fenced(
            "diff", "diff --git a/src/a.ts b/src/a.ts\n--- a/src/a.ts\n+++ b/src/a.ts\n@@ -1 +1 @@\n-old\n+new\n same"
        ) else { return XCTFail("not a diff") }
        XCTAssertEqual(diff.path, "src/a.ts")
        XCTAssertEqual(diff.added, 1)
        XCTAssertEqual(diff.deleted, 1)
        XCTAssertEqual(diff.lines.map(\.kind), [.hunk, .del, .add, .context])
    }

    func testABareDiffSnippetHasNoFile() {
        guard case .diff(let diff)? = fenced("patch", "-a\n+b") else { return XCTFail("not a diff") }
        XCTAssertNil(diff.path)
    }

    // MARK: Run

    func testARunReadsVitestIgnoringColourCodes() {
        let summary = RunSummary.summarize(" \u{1b}[31mFAIL\u{1b}[0m src/a.test.ts > adds\n      Tests  1 failed | 268 passed (269)\n")
        XCTAssertEqual(summary?.passed, 268)
        XCTAssertEqual(summary?.failed, 1)
        XCTAssertEqual(summary?.failures, ["src/a.test.ts > adds"])
    }

    func testARunAddsUpEveryCargoTestBinary() {
        let summary = RunSummary.summarize(
            "test result: ok. 152 passed; 0 failed; 3 ignored; 0 measured\n\ntest result: ok. 4 passed; 0 failed; 0 ignored; 0 measured\n"
        )
        XCTAssertEqual(summary?.passed, 156)
        XCTAssertEqual(summary?.failed, 0)
        XCTAssertEqual(summary?.skipped, 3)
    }

    func testARunReadsPlaywrightAndPytest() {
        let playwright = RunSummary.summarize("  1 failed\n  90 passed (60.0s)\n")
        XCTAssertEqual(playwright?.passed, 90)
        XCTAssertEqual(playwright?.failed, 1)
        let pytest = RunSummary.summarize("=== 2 failed, 10 passed in 1.20s ===")
        XCTAssertEqual(pytest?.passed, 10)
        XCTAssertEqual(pytest?.failed, 2)
    }

    func testARunCountsCompilerErrors() {
        let summary = RunSummary.summarize("error[E0425]: cannot find function\nsrc/a.ts(1,1): error TS2304: nope\n")
        XCTAssertEqual(summary?.errors, 2)
        XCTAssertEqual(summary?.succeeded, false)
    }

    func testOtherOutputIsNotARun() {
        XCTAssertNil(RunSummary.summarize("Compiling cormux\nDone in 2s\n"))
        XCTAssertNil(RunSummary.summarize("It passed review and 3 people failed to notice"))
        XCTAssertNil(fenced("bash", "ls -la"), "a plain shell fence stays code")
    }

    func testARunLabelNamesOnlyWhatHappened() {
        XCTAssertEqual(RunSummary(passed: 3, failed: 1).label, "3 passed, 1 failed")
        XCTAssertEqual(RunSummary(errors: 1).label, "1 error")
        XCTAssertEqual(RunSummary().label, "No tests ran")
    }

    // MARK: JSON

    func testLongJSONIsATreeThatKeepsItsKeyOrder() {
        let body = "{\n" + (1 ... 11).map { "  \"k\(12 - $0)\": \($0)" }.joined(separator: ",\n") + "\n}"
        guard case .json(let value)? = fenced("json", body), case .object(let entries) = value else {
            return XCTFail("not a tree")
        }
        XCTAssertEqual(entries.map(\.key).first, "k11")
        XCTAssertEqual(entries.map(\.key).last, "k1")
    }

    func testShortOrBrokenJSONStaysCode() {
        XCTAssertNil(fenced("json", #"{ "short": true }"#))
        XCTAssertNil(fenced("json", "{\n" + String(repeating: "\n", count: 12) + "nope"))
    }

    func testOrderedJSONReadsWhatJSONParseDoes() {
        XCTAssertEqual(OrderedJSON.parse(#" [1, -2.5e2, "aé\n", true, null, {}] "#), .array([
            .number(1), .number(-250), .string("aé\n"), .bool(true), .null, .object([]),
        ]))
        XCTAssertNil(OrderedJSON.parse("[1,]"))
        XCTAssertNil(OrderedJSON.parse("01"))
        XCTAssertNil(OrderedJSON.parse("{'a': 1}"))
        XCTAssertNil(OrderedJSON.parse("[1] x"))
        XCTAssertEqual(OrderedJSON.number(3).jsonLiteral, "3")
        XCTAssertEqual(OrderedJSON.number(3.14).jsonLiteral, "3.14")
    }

    // MARK: Mermaid and math

    func testMermaidAndMathFencesAreBlocks() {
        XCTAssertEqual(fenced("mermaid", "flowchart LR\n  A --> B"), .mermaid("flowchart LR\n  A --> B"))
        XCTAssertEqual(fenced("math", "x^2"), .math("x^2"))
        XCTAssertEqual(fenced("LaTeX extra words", "y"), .math("y"))
        XCTAssertEqual(blocks("Before.\n\n$$E = mc^2$$\n\nAfter."), [.math("E = mc^2")])
        XCTAssertEqual(blocks("Inline $$x$$ in a sentence."), [], "only a paragraph that is all math")
    }

    // MARK: HTML preview

    func testAnHtmlPreviewIsItsOwnFence() {
        XCTAssertEqual(fenced("html-preview", "<b>hi</b>"), .htmlPreview("<b>hi</b>"))
        XCTAssertNil(fenced("html", "<b>hi</b>"), "a plain html fence stays code")
        XCTAssertNil(fenced("html-preview", "  "))
        XCTAssertEqual(blocks("```html-preview\n<b>hi</b>\n```", streaming: true), [], "it waits for the fence to close")
    }

    private let style = HtmlPreviewDocument.Style(dark: true, fontSize: 17, color: "rgb(1, 2, 3)")

    func testAFragmentSitsOnATransparentPageInTheReplysType() {
        let page = HtmlPreviewDocument.page("<button>Go</button>", style: style)
        XCTAssertTrue(page.fragment)
        XCTAssertTrue(page.html.hasPrefix("<!doctype html>"))
        XCTAssertTrue(page.html.contains("content=\"dark\""))
        XCTAssertTrue(page.html.contains("background:transparent"))
        XCTAssertTrue(page.html.contains("color:rgb(1, 2, 3)"))
        XCTAssertTrue(page.html.contains("<button>Go</button>"))
    }

    func testAWholeDocumentIsLeftAsWritten() {
        let whole = "<!DOCTYPE html>\n<html><body>hi</body></html>"
        XCTAssertEqual(HtmlPreviewDocument.page(whole, style: style).html, whole)
        XCTAssertFalse(HtmlPreviewDocument.page("<html lang=\"en\">x</html>", style: style).fragment)
        XCTAssertTrue(HtmlPreviewDocument.page("<htmlish>", style: style).fragment)
    }

    func testStyleValuesCantCloseTheirTag() {
        let page = HtmlPreviewDocument.page("x", style: .init(dark: false, fontSize: 17, color: "</style><script>alert(1)</script>"))
        XCTAssertFalse(page.html.contains("<script>alert"))
    }

    func testThePolicyIsTheMacs() throws {
        let rust = try String(contentsOf: URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().appendingPathComponent("../../src-tauri/src/html_preview.rs").standardized, encoding: .utf8)
        let flattened = rust.replacingOccurrences(of: #"\\\n\s*"#, with: "", options: .regularExpression)
        XCTAssertTrue(flattened.contains(HtmlPreviewDocument.contentSecurityPolicy), "html_preview.rs and HtmlPreviewDocument.swift send the same CSP")
    }

    // MARK: Placement

    func testOnlyTopLevelFencesBecomeBlocks() {
        let text = "- item\n\n  ```mermaid\n  flowchart LR\n  ```\n\n> ```math\n> x\n> ```"
        XCTAssertEqual(blocks(text), [])
    }

    func testTheLastBlockWaitsWhileTheReplyIsWritten() {
        let text = "Here:\n\n```chart\n{\"type\":\"bar\",\"labels\":[\"a\"],\"series\":[{\"name\":\"x\",\"values\":[1]}]}\n```"
        XCTAssertEqual(blocks(text, streaming: true), [])
        XCTAssertEqual(blocks(text + "\n\nMore text", streaming: true).count, 1)
        XCTAssertEqual(blocks(text, streaming: false).count, 1)
        XCTAssertEqual(blocks("```mermaid\nflowchart LR", streaming: false), [], "an unclosed fence is code")
    }

    func testBlocksSitBetweenTheirProse() {
        let segments = ReplyParser.parse("Before.\n\n```math\nx\n```\n\nAfter.", streaming: false)
        XCTAssertEqual(segments, [.markdown("Before.\n\n"), .block(.math("x")), .markdown("\nAfter.\n")])
    }

    // MARK: Tasks

    func testTaskDraftsShowAfterTheProse() {
        let text = """
        Plan below.

        <cormux-tasks>
        ```json
        [{"kind":"epic","title":" Ship it ","points":5,"children":[{"title":"Build","points":2,"children":[{"title":"Part"}]}]},{"title":"Loose","points":true}]
        ```
        </cormux-tasks>
        """
        let segments = ReplyParser.parse(text, streaming: false)
        XCTAssertEqual(segments.first, .markdown("Plan below.\n"))
        guard case .block(.tasks(let drafts))? = segments.last else { return XCTFail("no tasks") }
        XCTAssertEqual(drafts.map(\.title), ["Ship it", "Loose"])
        XCTAssertEqual(drafts[0].kind, .epic)
        XCTAssertEqual(drafts[0].children.first?.kind, .task)
        XCTAssertEqual(drafts[0].children.first?.children.first?.kind, .subtask)
        XCTAssertNil(drafts[1].points, "a boolean is not an estimate")
        let rollup = DraftRollup(drafts)
        XCTAssertEqual(rollup.epics, 1)
        XCTAssertEqual(rollup.tasks, 2)
        XCTAssertEqual(rollup.subtasks, 1)
        XCTAssertEqual(rollup.points, 2, "epics are never estimated")
        XCTAssertEqual(rollup.unestimatedLeaves, 2)
    }

    func testMalformedTaskDraftsStayInTheProse() {
        let text = "Plan.\n\n<cormux-tasks>{not json</cormux-tasks>"
        let segments = ReplyParser.parse(text, streaming: false)
        XCTAssertEqual(segments.count, 1)
        guard case .markdown(let prose)? = segments.first else { return XCTFail("expected prose") }
        XCTAssertTrue(prose.contains("<cormux-tasks>"))
        XCTAssertEqual(ReplyParser.parse("Plan.\n\n<cormux-tasks>[{\"ti", streaming: true), [.markdown("Plan.\n")])
    }
}
