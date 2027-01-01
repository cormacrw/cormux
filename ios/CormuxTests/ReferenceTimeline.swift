@testable import Cormux

// `Timeline.fold` as it was before it was made incremental, kept word for word as the oracle
// the incremental fold is checked against. Don't change this to match the app: a difference
// between the two is what the tests are looking for.
enum ReferenceTimeline {
    private struct Merged {
        var entry: TimedEvent
        var output: String?
    }

    /// Engines fill in a tool call after announcing it, so each update is folded into its call.
    /// A step written twice keeps its first.
    private static func mergeToolUpdates(_ events: [TimedEvent]) -> [Merged] {
        var merged: [Merged] = []
        var callIndex: [String: Int] = [:]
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
                guard let index = callIndex[update.id],
                      case .toolCall(var call) = merged[index].entry.event
                else { continue }
                call.title = update.title ?? call.title
                call.status = update.status ?? call.status
                if !update.locations.isEmpty { call.locations = update.locations }
                merged[index].entry.event = .toolCall(call)
                merged[index].output = update.output ?? merged[index].output
            default:
                merged.append(Merged(entry: entry))
            }
        }
        return merged
    }

    static func fold(events: [TimedEvent], approvals: [ApprovalRow]) -> TimelineFold {
        let approvalById = Dictionary(keepingFirst: approvals.map { ($0.id, $0) })
        var items: [TimelineItem] = []
        var run: [RunStep] = []
        var runSeq = 0
        var childrenOf: [String: [RunStep]] = [:]
        var known: Set<String> = []
        var autoApproved = false
        var sealMessage = false
        var runStartedAt: Double = 0
        var currentTool: String?

        func flushRun() {
            guard let first = run.first else { return }
            items.append(TimelineItem(id: "run-\(first.id)", seq: runSeq, atMs: 0, kind: .toolRun(run)))
            run.removeAll()
        }

        func message(_ make: (String) -> TimelineItem.Kind, _ name: String, _ text: String, _ seq: Int, _ atMs: Double) {
            if !sealMessage, let last = items.last {
                switch (last.kind, name) {
                // Each message from you is whole and its own; only the agent's stream in chunks.
                case (.reply(let before), "reply"), (.thought(let before), "thought"):
                    items[items.count - 1].kind = make(before + text)
                    items[items.count - 1].seq = seq
                    sealMessage = false
                    return
                default:
                    break
                }
            }
            items.append(TimelineItem(id: "\(name)-\(seq)", seq: seq, atMs: atMs, kind: make(text)))
            sealMessage = false
        }

        for merged in mergeToolUpdates(events) {
            let seq = merged.entry.seq
            let atMs = merged.entry.atMs
            let event = merged.entry.event
            if event.endsTurn {
                flushRun()
                if runStartedAt > 0, atMs >= runStartedAt {
                    items.append(TimelineItem(
                        id: "run-worked-\(seq)", seq: seq, atMs: atMs,
                        kind: .worked(startedAtMs: runStartedAt)
                    ))
                }
                runStartedAt = 0
                sealMessage = true
                currentTool = nil
                continue
            }
            switch event {
            case .messageChunk(let role, let text, let attachments):
                flushRun()
                if role == "user" {
                    if runStartedAt == 0, atMs > 0 { runStartedAt = atMs }
                    message({ .user($0) }, "user", text, seq, atMs)
                    items[items.count - 1].media = attachments
                } else if role == "agent" {
                    message({ .reply($0) }, "reply", text, seq, atMs)
                } else {
                    message({ .thought($0) }, "thought", text, seq, atMs)
                }
            case .threadReports(let reports):
                flushRun()
                if runStartedAt == 0, atMs > 0 { runStartedAt = atMs }
                items.append(TimelineItem(id: "reports-\(seq)", seq: seq, atMs: atMs, kind: .reports(reports)))
                sealMessage = true
            case .step(let id, let title, let detail, let step):
                if !step.joinsRun {
                    flushRun()
                    items.append(TimelineItem(id: id, seq: seq, atMs: atMs, kind: .event(title: title, detail: detail)))
                    break
                }
                if run.isEmpty { runSeq = seq }
                run.append(RunStep(id: id, role: nil, title: title, detail: detail, autoApproved: autoApproved))
                autoApproved = false
            case .toolCall(let call):
                // A question or a plan asking to start shows as its approval card instead.
                if call.hidden { break }
                if run.isEmpty { runSeq = seq }
                let step = RunStep(
                    id: call.id, role: call.role, title: call.title, detail: call.detail,
                    locations: call.locations, status: call.status, autoApproved: autoApproved
                )
                autoApproved = false
                known.insert(call.id)
                if let parent = call.parentId, known.contains(parent) {
                    // A subagent's steps can land runs after the step that spawned them.
                    childrenOf[parent, default: []].append(step)
                    break
                }
                run.append(step)
            case .plan(let steps):
                flushRun()
                // An agent re-sends its list as it works: that ticks the turn's plan off.
                let lastUser = items.lastIndex {
                    switch $0.kind {
                    case .user, .reports: return true
                    default: return false
                    }
                } ?? -1
                let current = items.lastIndex {
                    if case .plan = $0.kind { return true }
                    return false
                } ?? -1
                if current > lastUser {
                    items[current].kind = .plan(steps)
                } else {
                    items.append(TimelineItem(id: "plan-\(seq)", seq: seq, atMs: atMs, kind: .plan(steps)))
                }
            case .permission(let id, let card, let auto):
                flushRun()
                if auto {
                    autoApproved = true
                    break
                }
                items.append(TimelineItem(
                    id: id, seq: seq, atMs: atMs,
                    kind: .approval(Timeline.approvalItem(id: id, card: card, row: approvalById[id]))
                ))
            case .currentTool(let title):
                flushRun()
                sealMessage = true
                currentTool = title.isEmpty ? nil : title
            case .sessionStarted, .usage:
                flushRun()
                sealMessage = true
            case .toolCallUpdate, .streamLagged, .turnEnd, .engineExited, .other:
                break
            }
        }
        flushRun()

        func withChildren(_ step: RunStep) -> RunStep {
            guard let children = childrenOf[step.id] else { return step }
            var step = step
            step.children = children.map(withChildren)
            return step
        }
        // A thought right before the reply can hold the answer too, so the reply stands alone.
        var shown: [TimelineItem] = []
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
        return TimelineFold(items: shown, currentTool: currentTool)
    }
}
