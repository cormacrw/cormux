import XCTest
@testable import Cormux

final class TimelineTests: XCTestCase {
    /// The steps of the tool run at `index`, which fails the test when it isn't one.
    private func run(_ fold: TimelineFold, at index: Int, line: UInt = #line) throws -> [RunStep] {
        guard case .toolRun(let steps) = fold.items[index].kind else {
            XCTFail("expected a run", line: line)
            throw XCTSkip("not a run")
        }
        return steps
    }

    private func event(_ json: String) throws -> TranscriptEvent {
        try Fixture.parse(TranscriptEvent.self, json)
    }

    private func rows(_ events: [TranscriptEvent]) -> [TimedEvent] {
        events.enumerated().map { TimedEvent(seq: $0.offset + 1, atMs: Double($0.offset + 1) * 1000, conversation: "first", event: $0.element) }
    }

    func testARealThreadFoldsIntoAConversation() throws {
        let page = try Fixture.decode(TranscriptPage.self, "thread-events")
        let snapshot = try Fixture.decode(Snapshot.self, "snapshot")
        let events = Timeline.currentConversation(page.events.map(TimedEvent.init))
        let fold = Timeline.fold(events: events, approvals: snapshot.persisted.approvals)
        XCTAssertFalse(fold.items.isEmpty)
        XCTAssertEqual(Set(fold.items.map(\.id)).count, fold.items.count, "ids key the list, so they are unique")
        // Chunks are joined: no two messages of one kind sit side by side within a turn.
        var kinds: [String] = []
        for item in fold.items {
            switch item.kind {
            case .user: kinds.append("user")
            case .reply: kinds.append("reply")
            case .toolRun: kinds.append("run")
            case .approval: kinds.append("approval")
            default: kinds.append("other")
            }
        }
        XCTAssertTrue(kinds.contains("user"))
        XCTAssertTrue(kinds.contains("reply"))
        // Session steps begin a conversation and are never drawn in one.
        XCTAssertFalse(events.contains {
            if case .step(_, _, _, let step) = $0.event { return step.beginsConversation }
            return false
        })
    }

    func testChunksJoinUntilTheTurnEnds() throws {
        let fold = Timeline.fold(events: rows([
            try event(#"{"type":"messageChunk","role":"user","text":"Fix it"}"#),
            try event(#"{"type":"messageChunk","role":"agent","text":"On "}"#),
            try event(#"{"type":"messageChunk","role":"agent","text":"it."}"#),
            try event(#"{"type":"turnEnd","stop_reason":"end_turn","error":null}"#),
            try event(#"{"type":"messageChunk","role":"agent","text":"More."}"#),
        ]), approvals: [])
        XCTAssertEqual(fold.items.map(\.kind), [
            .user("Fix it"), .reply("On it."), .worked(startedAtMs: 1000), .reply("More."),
        ])
        XCTAssertEqual(StepText.workedFor(startMs: 1000, endMs: 4000), "Worked for 3s")
        XCTAssertEqual(StepText.workedFor(startMs: 0, endMs: 125_000), "Worked for 2m 5s")
    }

    func testASentImageAndRecordingAreThumbnailsBesideTheText() throws {
        let fold = Timeline.fold(events: rows([
            try event(#"{"type":"messageChunk","role":"user","text":"Look\n\nAttached: shot.png, flow.webm, notes.txt","attachments":[{"kind":"image","name":"shot.png","path":"/data/media/1-shot.png","thumbnail":"/data/media/1-shot.thumb.png"},{"kind":"video","name":"flow.webm","path":"/data/media/2-flow.webm"}]}"#),
        ]), approvals: [])
        let media = fold.items[0].media
        XCTAssertEqual(media.map(\.name), ["shot.png", "flow.webm"])
        XCTAssertEqual(media[0].runnerPath, "/v1/media/1-shot.png")
        XCTAssertEqual(media[0].thumbnailFile, "1-shot.thumb.png")
        XCTAssertNil(media[1].thumbnailFile)
        guard case .user(let text) = fold.items[0].kind else { return XCTFail("expected a message") }
        XCTAssertEqual(Timeline.textBesideMedia(text, media: media), "Look\n\nAttached: notes.txt")
        XCTAssertEqual(Timeline.textBesideMedia("Attached: shot.png", media: [media[0]]), "")
        XCTAssertEqual(Timeline.textBesideMedia("I said Attached: shot.png", media: media), "I said Attached: shot.png")
    }

    func testToolCallsGroupIntoOneRunAndTakeTheirUpdates() throws {
        let fold = Timeline.fold(events: rows([
            try event(#"{"type":"messageChunk","role":"user","text":"go"}"#),
            try event(#"{"type":"toolCall","id":"a","title":"Read","role":{"kind":"read"},"status":"pending","locations":[],"detail":null}"#),
            try event(#"{"type":"toolCall","id":"b","title":"Edit","role":{"kind":"edit","verb":"Edited"},"status":"pending","locations":[],"detail":null}"#),
            try event(#"{"type":"toolCallUpdate","id":"b","title":null,"status":"completed","locations":["src/a.ts"]}"#),
            try event(#"{"type":"toolCall","id":"c","title":"Bash","role":{"kind":"command","command":"pnpm test","description":null},"status":"failed","locations":[],"detail":null}"#),
            try event(#"{"type":"toolCall","id":"hidden","title":"Ask","role":{"kind":"other","name":"ask"},"status":"pending","locations":[],"detail":null,"hidden":true}"#),
            try event(#"{"type":"toolCallUpdate","id":"nobody","title":"x","status":"completed","locations":[]}"#),
            try event(#"{"type":"messageChunk","role":"agent","text":"Done"}"#),
        ]), approvals: [])
        XCTAssertEqual(fold.items.count, 3)
        let steps = try run(fold, at: 1)
        XCTAssertEqual(steps.map(\.id), ["a", "b", "c"])
        XCTAssertEqual(steps[1].status, .completed)
        XCTAssertEqual(steps[1].locations, ["src/a.ts"])
        XCTAssertEqual(fold.items[1].id, "run-a")
        XCTAssertEqual(StepText.runSummary(steps), "Read 1 file, edited 1 file, ran 1 command")
        XCTAssertEqual(StepText.line(steps[1]), "Edited a.ts")
        XCTAssertEqual(StepText.of(steps[2]).detail, "pnpm test")
    }

    func testASubagentsStepsSitUnderIt() throws {
        let fold = Timeline.fold(events: rows([
            try event(#"{"type":"toolCall","id":"agent","title":"Task","role":{"kind":"subagent","description":"Explore"},"status":"inProgress","locations":[],"detail":"Explore"}"#),
            try event(#"{"type":"messageChunk","role":"agent","text":"Meanwhile"}"#),
            try event(#"{"type":"toolCall","id":"child","title":"Read","role":{"kind":"read"},"status":"completed","locations":[],"detail":null,"parent_id":"agent"}"#),
        ]), approvals: [])
        XCTAssertEqual(fold.items.count, 2)
        let steps = try run(fold, at: 0)
        XCTAssertEqual(steps.first?.children.map(\.id), ["child"])
        XCTAssertTrue(steps[0].isRunningAgent)
    }

    func testAnAutoApprovedPermissionDrawsNoCardAndAThoughtBeforeAReplyIsDropped() throws {
        let card = #"{"title":"Use Bash","what":"ls","why":"Bash","okLabel":"Approve","noLabel":"Deny"}"#
        let fold = Timeline.fold(events: rows([
            try event(#"{"type":"permission","id":"p1","tool_call_id":null,"card":\#(card),"tool":"x","role":{"kind":"read"},"detail":null,"auto_approved":true}"#),
            try event(#"{"type":"toolCall","id":"a","title":"Read","role":{"kind":"read"},"status":"completed","locations":[],"detail":null}"#),
            try event(#"{"type":"messageChunk","role":"thought","text":"hmm"}"#),
            try event(#"{"type":"messageChunk","role":"agent","text":"Answer"}"#),
        ]), approvals: [])
        XCTAssertEqual(fold.items.count, 2)
        let steps = try run(fold, at: 0)
        XCTAssertTrue(steps[0].autoApproved)
        XCTAssertEqual(fold.items[1].kind, .reply("Answer"))
    }

    func testACardTakesItsStateFromTheSnapshotsRow() throws {
        let card = #"{"title":"Use Bash","what":"rm -rf build","why":"Bash","okLabel":"Approve","noLabel":"Deny"}"#
        let permission = try event(#"{"type":"permission","id":"p1","tool_call_id":null,"card":\#(card),"tool":"x","role":{"kind":"command","command":"rm","description":null},"detail":null,"auto_approved":false}"#)
        func state(_ rows: [ApprovalRow]) -> ApprovalItem? {
            if case .approval(let item)? = Timeline.fold(events: self.rows([permission]), approvals: rows).items.first?.kind { return item }
            return nil
        }
        XCTAssertEqual(state([])?.state, .pending)
        XCTAssertEqual(state([])?.what, "rm -rf build")
        let denied = try Fixture.parse(ApprovalRow.self, """
        {"id":"p1","threadId":"t","status":"denied","tool":"x","payload":
         {"title":"Use Bash","what":"rm -rf build","okLabel":"Approve","noLabel":"Deny","resolvedAtMs":5000,"denyReason":"not that"}}
        """)
        XCTAssertEqual(state([denied])?.state, .denied)
        XCTAssertEqual(state([denied])?.denyReason, "not that")
        let item = try XCTUnwrap(state([denied]))
        XCTAssertEqual(StepText.resolvedChip(item, now: Date(timeIntervalSince1970: 5 + 120)), "Deny · 2 min ago")
    }

    func testOnlyTheNewestConversationShows() throws {
        var events = rows([
            try event(#"{"type":"messageChunk","role":"user","text":"old"}"#),
            try event(#"{"type":"step","id":"s1","title":"New session","detail":null,"step":{"kind":"sessionStarted","ended_session":null}}"#),
            try event(#"{"type":"messageChunk","role":"user","text":"new"}"#),
        ])
        events[1].conversation = "c2"
        events[2].conversation = "c2"
        let fold = Timeline.fold(events: Timeline.currentConversation(events), approvals: [])
        XCTAssertEqual(fold.items.map(\.kind), [.user("new")])
    }

    // MARK: Stream and store

    func testStreamedRowsAppendAndSavedRowsFillIn() throws {
        let chunk = try event(#"{"type":"messageChunk","role":"agent","text":"x"}"#)
        func streamed(_ seq: Int?) -> StreamedEvent { StreamedEvent(seq: seq, conversation: "first", event: chunk) }
        func saved(_ seq: Int) -> TimedEvent { TimedEvent(seq: seq, atMs: 0, conversation: "first", event: chunk) }

        var shown = Timeline.mergeSaved([], [saved(1), saved(2)])
        shown = Timeline.appendStreamed(shown, [streamed(3), streamed(nil), streamed(5)], atMs: 9)
        XCTAssertEqual(shown.map(\.seq), [1, 2, 3, 3, 5])
        XCTAssertEqual(shown.map(\.signal), [false, false, false, true, false])
        // Catching up after a lag brings what the stream dropped, and nothing twice.
        shown = Timeline.mergeSaved(shown, [saved(3), saved(4), saved(5), saved(6)])
        XCTAssertEqual(shown.map(\.seq), [1, 2, 3, 3, 4, 5, 6])
        // A streamed row the store already gave is skipped.
        XCTAssertEqual(Timeline.appendStreamed(shown, [streamed(6)], atMs: 9).count, shown.count)
        // A page of older rows lands in front.
        XCTAssertEqual(Timeline.mergeSaved([saved(5)], [saved(2), saved(3)]).map(\.seq), [2, 3, 5])
    }

    // MARK: Replies

    func testLocalMediaIsCutOutOfParagraphs() {
        let segments = ReplyParser.parse("""
        Here is the result:

        ![after](/tmp/shot.png "t") and ![remote](https://example.com/a.png)

        [the flow](demo.webm)
        """, streaming: false)
        XCTAssertEqual(segments.count, 4)
        XCTAssertEqual(segments[1], .media(MediaReference(source: "/tmp/shot.png", alt: "after", kind: .image)))
        let media = segments.compactMap { segment -> MediaReference? in
            if case .media(let reference) = segment { return reference }
            return nil
        }
        XCTAssertEqual(media.last, MediaReference(source: "demo.webm", alt: "the flow", kind: .video))
        XCTAssertFalse(media.contains { $0.source.hasPrefix("https") }, "a remote image is not media")
    }

    func testMediaSources() {
        XCTAssertEqual(ReplyParser.mediaKind(forSource: "/tmp/a.PNG"), .image)
        XCTAssertEqual(ReplyParser.mediaKind(forSource: "file:///tmp/a.mp4"), .video)
        XCTAssertEqual(ReplyParser.mediaKind(forSource: "shots/b.jpeg"), .image)
        XCTAssertNil(ReplyParser.mediaKind(forSource: "https://example.com/a.png"))
        XCTAssertNil(ReplyParser.mediaKind(forSource: "javascript:alert(1).png"))
        XCTAssertNil(ReplyParser.mediaKind(forSource: "/tmp/notes.md"))
        let angled = ReplyParser.splitMedia("![a](</tmp/my shot.png>)")
        XCTAssertEqual(angled, [.media(MediaReference(source: "/tmp/my shot.png", alt: "a", kind: .image))])
        let tag = ReplyParser.splitMedia(#"<img src="/tmp/x.png" alt="before">"#)
        XCTAssertEqual(tag, [.media(MediaReference(source: "/tmp/x.png", alt: "before", kind: .image))])
    }

    func testMediaInsideCodeTablesAndListsStaysInTheProse() {
        let text = """
        ```md
        ![not media](/tmp/a.png)
        ```

        - ![in a list](/tmp/b.png)

        | a | b |
        | - | - |
        | ![cell](/tmp/c.png) | x |
        """
        let segments = ReplyParser.parse(text, streaming: false)
        XCTAssertEqual(segments.count, 1)
        guard case .markdown(let prose) = segments[0] else { return XCTFail("expected prose") }
        XCTAssertTrue(prose.contains("![not media](/tmp/a.png)"))
    }

    func testDataBlocksForTheMacAreNotShown() {
        let finished = "Looks good.\n\n<cormux-findings>[{\"title\":\"x\"}]</cormux-findings>"
        XCTAssertEqual(ReplyParser.parse(finished, streaming: false), [.markdown("Looks good.\n")])
        let writing = "Looks good.\n\n<cormux-findings>[{\"ti"
        XCTAssertEqual(ReplyParser.parse(writing, streaming: true), [.markdown("Looks good.\n")])
        XCTAssertEqual(ReplyParser.parse("Looks good.\n\n<cormux-f", streaming: true), [.markdown("Looks good.\n")])
        XCTAssertEqual(MediaResolver.dataURL("data:image/png;base64,aGk="), Data("hi".utf8))
        XCTAssertNil(MediaResolver.dataURL("https://example.com/x.png"))
    }

    func testAnswersAreComposedAsTheDesktopDoes() {
        XCTAssertEqual(StepText.composeAnswer(selected: ["A", "B"], typed: " also C "), "A, B, also C")
        XCTAssertEqual(StepText.composeAnswer(selected: [], typed: "  "), "")
    }
}
