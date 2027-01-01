import XCTest
@testable import Cormux

/// A seeded generator, so a failing sequence can be run again.
private struct SplitMix: RandomNumberGenerator {
    var state: UInt64
    mutating func next() -> UInt64 {
        state &+= 0x9E37_79B9_7F4A_7C15
        var z = state
        z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
        z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
        return z ^ (z >> 31)
    }
}

/// Random events of every kind the fold reads, drawn from small pools of ids so that calls are
/// repeated, updated late, parented and answered.
private struct EventMaker {
    var rng: SplitMix
    let card: ApprovalPayload

    init(seed: UInt64) throws {
        rng = SplitMix(state: seed)
        card = try Fixture.parse(ApprovalPayload.self, #"{"title":"Use Bash","what":"ls","why":"Bash","okLabel":"Approve","noLabel":"Deny"}"#)
    }

    mutating func pick<T>(_ options: [T]) -> T { options.randomElement(using: &rng)! }
    mutating func chance(_ p: Double) -> Bool { Double.random(in: 0..<1, using: &rng) < p }

    mutating func event() -> TranscriptEvent {
        let roll = Int.random(in: 0..<100, using: &rng)
        let callIds = (0..<12).map { "call\($0)" }
        switch roll {
        case 0..<30:
            let role = pick(["agent", "agent", "agent", "thought", "user"])
            return .messageChunk(role: role, text: pick(["a", "bc ", "word ", "\n", "🙂", ""]))
        case 30..<45:
            return .toolCall(ToolCall(
                id: pick(callIds), title: pick(["Read", "Bash", "Edit", "Task"]),
                role: ToolRole(kind: pick(["read", "edit", "command", "subagent", "search", "other"])),
                status: pick([.pending, .inProgress, .completed]),
                locations: chance(0.3) ? ["src/a.ts"] : [], detail: chance(0.5) ? "d" : nil,
                hidden: chance(0.1), parentId: chance(0.25) ? pick(callIds) : nil
            ))
        case 45..<62:
            return .toolCallUpdate(ToolCallUpdate(
                id: chance(0.9) ? pick(callIds) : "nobody",
                title: chance(0.3) ? pick(["Read 2", "Ran"]) : nil,
                status: chance(0.8) ? pick([.inProgress, .completed, .failed]) : nil,
                locations: chance(0.3) ? [pick(["x.swift", "y.swift"])] : [],
                output: chance(0.2) ? "out" : nil
            ))
        case 62..<68:
            return .step(
                id: pick(["s0", "s1", "s2", "s3", "s\(roll)"]), title: "Step", detail: chance(0.5) ? "why" : nil,
                step: TimelineStep(kind: "legacy", run: chance(0.6))
            )
        case 68..<72:
            return .plan([PlanStep(content: "one", status: pick(["pending", "completed"]))])
        case 72..<77:
            return .permission(id: pick(["p0", "p1", "p2", "p3"]), card: card, autoApproved: chance(0.5))
        case 77..<81:
            return .currentTool(title: pick(["", "Reading", "Running tests"]))
        case 81..<88:
            return pick([.turnEnd(error: nil), .engineExited])
        case 88..<91:
            return pick([.sessionStarted, .usage, .other("briefing")])
        case 91..<93:
            return .threadReports([ThreadReport(threadId: "t2", title: "Other", status: "done", body: "Report")])
        default:
            return .messageChunk(role: "agent", text: "more text ")
        }
    }

    mutating func approvals() throws -> [ApprovalRow] {
        var rows: [ApprovalRow] = []
        for id in ["p0", "p1", "p2", "p3"] where chance(0.5) {
            rows.append(try Fixture.parse(ApprovalRow.self, """
            {"id":"\(id)","threadId":"t","status":"\(pick(["pending", "approved", "denied"]))","tool":"x","payload":
             {"title":"Use Bash","what":"ls","okLabel":"Approve","noLabel":"Deny","resolvedAtMs":5000}}
            """))
        }
        return rows
    }
}

final class IncrementalFoldTests: XCTestCase {
    /// Feeding the folder a conversation a batch at a time gives what folding all of it at once
    /// with the old fold does, after every batch.
    func testFoldingInBatchesMatchesTheWholeFoldEveryTime() throws {
        for seed in UInt64(1)...600 {
            var maker = try EventMaker(seed: seed)
            let approvals = try maker.approvals()
            let length = Int.random(in: 1...260, using: &maker.rng)
            let events = (0..<length).map { index in
                TimedEvent(seq: index + 1, atMs: Double(index + 1) * 1000, conversation: "c", event: maker.event())
            }
            var folder = TimelineFolder(approvals: approvals)
            var at = 0
            while at < events.count {
                let size = min(events.count - at, Int.random(in: 1...12, using: &maker.rng))
                folder.append(events[at..<(at + size)])
                at += size
                let expected = ReferenceTimeline.fold(events: Array(events[..<at]), approvals: approvals)
                let got = folder.result()
                if got != expected {
                    XCTFail("seed \(seed): differs after \(at) of \(events.count) events")
                    break
                }
            }
            // And in one go, as `Timeline.fold` does it.
            XCTAssertEqual(Timeline.fold(events: events, approvals: approvals),
                           ReferenceTimeline.fold(events: events, approvals: approvals), "seed \(seed)")
        }
    }

    /// The store, fed a stream with signals, late rows already shown and a new conversation
    /// part way, shows what folding its whole history does.
    @MainActor
    func testTheStoreFoldsAStreamAsTheWholeFoldWould() throws {
        for seed in UInt64(1)...150 {
            var maker = try EventMaker(seed: seed)
            let store = ThreadStore(threadId: "t", client: nil)
            var seq = 0
            var conversation = "c1"
            for _ in 0..<Int.random(in: 1...40, using: &maker.rng) {
                for _ in 0..<Int.random(in: 1...10, using: &maker.rng) {
                    if maker.chance(0.02) { conversation = conversation == "c1" ? "c2" : "c1" }
                    var event = maker.event()
                    if case .other = event { event = .usage }
                    let streamedSeq: Int?
                    if maker.chance(0.1) {
                        streamedSeq = nil
                    } else if maker.chance(0.05), seq > 2 {
                        // One the store already has.
                        streamedSeq = Int.random(in: 1..<seq, using: &maker.rng)
                    } else {
                        seq += 1
                        streamedSeq = seq
                    }
                    store.receive(StreamedEvent(seq: streamedSeq, conversation: conversation, event: event))
                }
                store.applyPending()
                let expected = ReferenceTimeline.fold(events: Timeline.currentConversation(store.events), approvals: [])
                if store.items != expected.items || store.currentTool != expected.currentTool {
                    XCTFail("seed \(seed): the store's rows differ from a whole fold")
                    break
                }
            }
        }
    }

    /// A reply streaming in: the time to fold each batch as the old fold did, folding the whole
    /// conversation, and as the store now does.
    func testStreamingAReplyFoldsInTimeLinearInWhatIsNew() throws {
        var maker = try EventMaker(seed: 7)
        // A thread with history, then one long reply arriving 10 chunks a batch.
        var events = (0..<300).map { TimedEvent(seq: $0 + 1, atMs: Double($0 + 1), conversation: "c", event: maker.event()) }
        events.append(TimedEvent(seq: 301, atMs: 301, conversation: "c", event: .turnEnd(error: nil)))
        let history = events.count
        for index in 0..<3000 {
            events.append(TimedEvent(
                seq: history + index + 1, atMs: Double(history + index + 1), conversation: "c",
                event: .messageChunk(role: "agent", text: "a few words ")
            ))
        }
        let batch = 10
        let clock = ContinuousClock()

        let old = clock.measure {
            var end = history
            while end < events.count {
                end = min(events.count, end + batch)
                _ = ReferenceTimeline.fold(events: Array(events[..<end]), approvals: [])
            }
        }
        var last = TimelineFold()
        let new = clock.measure {
            var folder = TimelineFolder(approvals: [])
            folder.append(events[..<history])
            var end = history
            while end < events.count {
                let start = end
                end = min(events.count, end + batch)
                folder.append(events[start..<end])
                last = folder.result()
            }
        }
        XCTAssertEqual(last, ReferenceTimeline.fold(events: events, approvals: []))
        print("TIMING fold while streaming 3000 chunks in 300 batches: whole fold \(old), incremental \(new)")
        XCTAssertLessThan(new * 10, old, "the incremental fold is at least ten times quicker")
    }
}
