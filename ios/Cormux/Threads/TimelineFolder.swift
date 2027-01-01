import Foundation

/// `Timeline.fold` as a machine that can be fed more events. A reply streams in as many chunks
/// a second, and folding the whole conversation again for each batch cost time in its length;
/// this keeps where it got to and folds only what is new.
///
/// The one thing that reaches back is a tool call's update, which changes a call already
/// folded. Then the fold goes back to the last checkpoint before that call and folds forward
/// again, which gives what a fold from the start would. Checkpoints are taken every
/// `checkpointEvery` events and only the last few are kept.
struct TimelineFolder {
    /// An event with a tool call's updates folded into it.
    private struct Merged {
        var entry: TimedEvent
        var output: String?
    }

    /// Everything the fold carries from one event to the next.
    private struct State {
        var items: [TimelineItem] = []
        var run: [RunStep] = []
        var runSeq = 0
        var childrenOf: [String: [RunStep]] = [:]
        var known: Set<String> = []
        var autoApproved = false
        var sealMessage = false
        var runStartedAt: Double = 0
        var currentTool: String?
    }

    static let checkpointEvery = 32
    static let checkpointsKept = 6

    private let approvalById: [String: ApprovalRow]
    private var merged: [Merged] = []
    private var callIndex: [String: Int] = [:]
    /// `merged[..<folded]` is in `state`.
    private var folded = 0
    private var state = State()
    private var checkpoints: [(at: Int, state: State)] = []

    init(approvals: [ApprovalRow]) {
        approvalById = Dictionary(keepingFirst: approvals.map { ($0.id, $0) })
    }

    /// Folds events that come after every event already given.
    mutating func append<S: Sequence>(_ events: S) where S.Element == TimedEvent {
        var dirty: Int?
        for entry in events {
            switch entry.event {
            case .toolCall(let call):
                if callIndex[call.id] != nil { continue }
                callIndex[call.id] = merged.count
                merged.append(Merged(entry: entry))
            case .step(let id, _, _, _):
                if callIndex[id] != nil { continue }
                callIndex[id] = merged.count
                merged.append(Merged(entry: entry))
            case .toolCallUpdate(let update):
                // Engines fill in a tool call after announcing it, so each update is folded
                // into its call. A step written twice keeps its first.
                guard let index = callIndex[update.id],
                      case .toolCall(var call) = merged[index].entry.event
                else { continue }
                call.title = update.title ?? call.title
                call.status = update.status ?? call.status
                if !update.locations.isEmpty { call.locations = update.locations }
                merged[index].entry.event = .toolCall(call)
                merged[index].output = update.output ?? merged[index].output
                // A hidden call draws nothing, so what it says doesn't change the fold.
                if index < folded, !call.hidden { dirty = min(dirty ?? index, index) }
            default:
                merged.append(Merged(entry: entry))
            }
        }
        if let dirty { rewind(to: dirty) }
        while folded < merged.count {
            Self.apply(merged[folded], to: &state, approvalById: approvalById)
            folded += 1
            if folded % Self.checkpointEvery == 0 {
                checkpoints.append((folded, state))
                if checkpoints.count > Self.checkpointsKept { checkpoints.removeFirst() }
            }
        }
    }

    /// Goes back to before `merged[index]`, which has changed.
    private mutating func rewind(to index: Int) {
        while let last = checkpoints.last, last.at > index { checkpoints.removeLast() }
        if let last = checkpoints.last {
            folded = last.at
            state = last.state
        } else {
            folded = 0
            state = State()
        }
    }

    /// What the conversation shows, from everything folded so far.
    func result() -> TimelineFold {
        var state = state
        Self.flushRun(&state)
        let childrenOf = state.childrenOf
        func withChildren(_ step: RunStep) -> RunStep {
            guard let children = childrenOf[step.id] else { return step }
            var step = step
            step.children = children.map(withChildren)
            return step
        }
        // A thought right before the reply can hold the answer too, so the reply stands alone.
        let items = state.items
        var shown: [TimelineItem] = []
        shown.reserveCapacity(items.count)
        for (index, item) in items.enumerated() {
            if case .thought = item.kind, index + 1 < items.count, case .reply = items[index + 1].kind {
                continue
            }
            if case .toolRun(let steps) = item.kind, !childrenOf.isEmpty {
                var item = item
                item.kind = .toolRun(steps.map(withChildren))
                shown.append(item)
            } else {
                shown.append(item)
            }
        }
        return TimelineFold(items: shown, currentTool: state.currentTool)
    }

    // MARK: One event

    private static func flushRun(_ state: inout State) {
        guard let first = state.run.first else { return }
        state.items.append(TimelineItem(id: "run-\(first.id)", seq: state.runSeq, atMs: 0, kind: .toolRun(state.run)))
        state.run.removeAll()
    }

    private static func message(
        _ state: inout State,
        _ make: (String) -> TimelineItem.Kind,
        _ name: String,
        _ text: String,
        _ seq: Int,
        _ atMs: Double
    ) {
        if !state.sealMessage, let last = state.items.indices.last {
            // Each message from you is whole and its own; only the agent's stream in chunks.
            var joined: String?
            switch (state.items[last].kind, name) {
            case (.reply(let before), "reply"), (.thought(let before), "thought"):
                joined = before
            default:
                break
            }
            if joined != nil {
                // Let go of the item's copy first, so the text grows in place rather than
                // being copied whole for every chunk.
                state.items[last].kind = .worked(startedAtMs: 0)
                joined! += text
                state.items[last].kind = make(joined!)
                state.items[last].seq = seq
                state.sealMessage = false
                return
            }
        }
        state.items.append(TimelineItem(id: "\(name)-\(seq)", seq: seq, atMs: atMs, kind: make(text)))
        state.sealMessage = false
    }

    private static func apply(_ merged: Merged, to state: inout State, approvalById: [String: ApprovalRow]) {
        let seq = merged.entry.seq
        let atMs = merged.entry.atMs
        let event = merged.entry.event
        if event.endsTurn {
            flushRun(&state)
            if state.runStartedAt > 0, atMs >= state.runStartedAt {
                state.items.append(TimelineItem(
                    id: "run-worked-\(seq)", seq: seq, atMs: atMs,
                    kind: .worked(startedAtMs: state.runStartedAt)
                ))
            }
            state.runStartedAt = 0
            state.sealMessage = true
            state.currentTool = nil
            return
        }
        switch event {
        case .messageChunk(let role, let text, let attachments):
            flushRun(&state)
            if role == "user" {
                if state.runStartedAt == 0, atMs > 0 { state.runStartedAt = atMs }
                message(&state, { .user($0) }, "user", text, seq, atMs)
                state.items[state.items.count - 1].media = attachments
            } else if role == "agent" {
                message(&state, { .reply($0) }, "reply", text, seq, atMs)
            } else {
                message(&state, { .thought($0) }, "thought", text, seq, atMs)
            }
        case .threadReports(let reports):
            flushRun(&state)
            if state.runStartedAt == 0, atMs > 0 { state.runStartedAt = atMs }
            state.items.append(TimelineItem(id: "reports-\(seq)", seq: seq, atMs: atMs, kind: .reports(reports)))
            state.sealMessage = true
        case .step(let id, let title, let detail, let step):
            if !step.joinsRun {
                flushRun(&state)
                state.items.append(TimelineItem(id: id, seq: seq, atMs: atMs, kind: .event(title: title, detail: detail)))
                break
            }
            if state.run.isEmpty { state.runSeq = seq }
            state.run.append(RunStep(id: id, role: nil, title: title, detail: detail, autoApproved: state.autoApproved))
            state.autoApproved = false
        case .toolCall(let call):
            // A question or a plan asking to start shows as its approval card instead.
            if call.hidden { break }
            if state.run.isEmpty { state.runSeq = seq }
            let step = RunStep(
                id: call.id, role: call.role, title: call.title, detail: call.detail,
                locations: call.locations, status: call.status, autoApproved: state.autoApproved
            )
            state.autoApproved = false
            state.known.insert(call.id)
            if let parent = call.parentId, state.known.contains(parent) {
                // A subagent's steps can land runs after the step that spawned them.
                state.childrenOf[parent, default: []].append(step)
                break
            }
            state.run.append(step)
        case .plan(let steps):
            flushRun(&state)
            // An agent re-sends its list as it works: that ticks the turn's plan off.
            let lastUser = state.items.lastIndex {
                switch $0.kind {
                case .user, .reports: return true
                default: return false
                }
            } ?? -1
            let current = state.items.lastIndex {
                if case .plan = $0.kind { return true }
                return false
            } ?? -1
            if current > lastUser {
                state.items[current].kind = .plan(steps)
            } else {
                state.items.append(TimelineItem(id: "plan-\(seq)", seq: seq, atMs: atMs, kind: .plan(steps)))
            }
        case .permission(let id, let card, let auto):
            flushRun(&state)
            if auto {
                state.autoApproved = true
                break
            }
            state.items.append(TimelineItem(
                id: id, seq: seq, atMs: atMs,
                kind: .approval(Timeline.approvalItem(id: id, card: card, row: approvalById[id]))
            ))
        case .currentTool(let title):
            flushRun(&state)
            state.sealMessage = true
            state.currentTool = title.isEmpty ? nil : title
        case .sessionStarted, .usage:
            flushRun(&state)
            state.sealMessage = true
        case .toolCallUpdate, .streamLagged, .turnEnd, .engineExited, .other:
            break
        }
    }
}
