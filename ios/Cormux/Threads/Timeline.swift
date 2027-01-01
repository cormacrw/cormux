import Foundation

// A thread's events folded into what its conversation shows. This follows the desktop's
// `src/lib/thread/timeline/fold.ts` rule for rule; when that changes, change this with it.

/// One event with where the store saved it.
struct TimedEvent: Equatable {
    /// Where the store saved it; for a signal, where the newest saved event before it is.
    var seq: Int
    var atMs: Double
    var conversation: String
    var event: TranscriptEvent
    /// Streamed but never saved, so no read of the store brings it back.
    var signal = false
}

extension TimedEvent {
    /// A row as the store saved it.
    init(_ saved: SavedEvent) {
        self.init(seq: saved.seq, atMs: saved.atMs, conversation: saved.conversation, event: saved.event)
    }
}

/// A tool call the agent made, or something the core did among them.
struct RunStep: Identifiable, Equatable {
    var id: String
    /// Nil for a step the core took.
    var role: ToolRole?
    var title: String
    var detail: String?
    var locations: [String] = []
    var status: ToolCallStatus = .completed
    var autoApproved = false
    var children: [RunStep] = []

    var isRunningAgent: Bool {
        role?.kind == "subagent" && (status == .inProgress || status == .pending)
    }
}

struct ApprovalItem: Equatable {
    enum State: Equatable { case pending, approved, denied }

    var id: String
    var title: String
    var what: String
    var why: String
    var okLabel: String
    var noLabel: String
    var state: State
    var doneAtMs: Double?
    var denyReason: String?
    var questions: [AgentQuestion]
    var answers: [String: String]

    var isQuestion: Bool { !questions.isEmpty }
}

struct TimelineItem: Identifiable, Equatable {
    enum Kind: Equatable {
        case user(String)
        case reply(String)
        case thought(String)
        case toolRun([RunStep])
        /// A turn's end, with when it started.
        case worked(startedAtMs: Double)
        case plan([PlanStep])
        case approval(ApprovalItem)
        /// Something the app did in the thread, not the agent.
        case event(title: String, detail: String?)
        case reports([ThreadReport])
    }

    var id: String
    var seq: Int
    var atMs: Double
    var kind: Kind
    /// A message from the user's images and recordings, drawn as thumbnails.
    var media: [MessageMedia] = []
}

struct TimelineFold: Equatable {
    var items: [TimelineItem] = []
    /// What the agent last said it is doing.
    var currentTool: String?
}

enum Timeline {
    /// `progressReplyIds` in the desktop's `src/lib/thread/live-status.ts`: replies the agent
    /// wrote on its way to the answer, followed by more tool calls in the same turn. They draw
    /// quieter, so the turn's final reply stands out. A reply only becomes one once a tool run
    /// comes after it, so the one being written stays full strength until then.
    static func progressReplyIds(_ items: [TimelineItem]) -> Set<String> {
        var ids = Set<String>()
        var toolsAfter = false
        for item in items.reversed() {
            switch item.kind {
            case .toolRun: toolsAfter = true
            case .user, .worked, .reports: toolsAfter = false
            case .reply: if toolsAfter { ids.insert(item.id) }
            default: break
            }
        }
        return ids
    }

    /// `ATTACHED_LINE_PREFIX` in the bindings.
    static let attachedLinePrefix = "Attached: "

    /// `textBesideMedia` in the desktop's `src/lib/thread/message-media.ts`: a sent message's
    /// text beside its thumbnails, with the attachments they show taken off its last line.
    static func textBesideMedia(_ text: String, media: [MessageMedia]) -> String {
        guard !media.isEmpty, let range = text.range(of: attachedLinePrefix, options: .backwards) else {
            return text
        }
        if range.lowerBound > text.startIndex, text[text.index(before: range.lowerBound)] != "\n" {
            return text
        }
        let line = text[range.upperBound...]
        if line.contains("\n") { return text }
        let shown = Set(media.map(\.name))
        let names = line.components(separatedBy: ", ")
        let left = names.filter { !shown.contains($0) }
        if left.count == names.count { return text }
        let before = String(text[..<range.lowerBound])
            .replacingOccurrences(of: "\\s+$", with: "", options: .regularExpression)
        if left.isEmpty { return before }
        let rest = attachedLinePrefix + left.joined(separator: ", ")
        return before.isEmpty ? rest : "\(before)\n\n\(rest)"
    }

    /// The conversation showing now: the one the newest event is in, without the step that began it.
    static func currentConversation(_ events: [TimedEvent]) -> [TimedEvent] {
        guard let id = events.last?.conversation else { return [] }
        return events.filter { shows($0, in: id) }
    }

    /// Whether the row is drawn in the conversation `id`.
    static func shows(_ row: TimedEvent, in id: String) -> Bool {
        guard row.conversation == id else { return false }
        if case .step(_, _, _, let step) = row.event, step.beginsConversation { return false }
        return true
    }

    static func fold(events: [TimedEvent], approvals: [ApprovalRow]) -> TimelineFold {
        var folder = TimelineFolder(approvals: approvals)
        folder.append(events)
        return folder.result()
    }

    /// The row is the card as answered; until it arrives, the request's own.
    static func approvalItem(id: String, card: ApprovalPayload, row: ApprovalRow?) -> ApprovalItem {
        let shown = row?.payload ?? card
        let state: ApprovalItem.State
        switch row?.status {
        case .approved: state = .approved
        case .denied: state = .denied
        default: state = .pending
        }
        return ApprovalItem(
            id: id, title: shown.title, what: shown.what, why: shown.why,
            okLabel: shown.okLabel, noLabel: shown.noLabel, state: state,
            doneAtMs: shown.resolvedAtMs, denyReason: shown.denyReason,
            questions: shown.questions, answers: shown.answers
        )
    }

    // MARK: Saved and streamed rows

    /// Saved rows laid in among what's shown, in store order, skipping any already there.
    static func mergeSaved(_ shown: [TimedEvent], _ rows: [TimedEvent]) -> [TimedEvent] {
        mergingSaved(shown, rows).events
    }

    /// `mergeSaved`, and whether it only added rows after the ones shown, which a fold already
    /// under way can take from where it is.
    static func mergingSaved(_ shown: [TimedEvent], _ rows: [TimedEvent]) -> (events: [TimedEvent], appended: Bool) {
        let have = Set(shown.filter { !$0.signal }.map(\.seq))
        let fresh = rows.filter { !have.contains($0.seq) }
        guard let first = fresh.first else { return (shown, true) }
        let merged = shown + fresh
        if first.seq > (shown.last?.seq ?? 0) { return (merged, true) }
        // A stable sort: a signal stays after the saved row it followed.
        let sorted = merged.enumerated()
            .sorted { ($0.element.seq, $0.offset) < ($1.element.seq, $1.offset) }
            .map(\.element)
        return (sorted, false)
    }

    /// Streamed events added to what's shown; one a read of the store already brought is skipped.
    static func appendStreamed(_ shown: [TimedEvent], _ batch: [StreamedEvent], atMs: Double) -> [TimedEvent] {
        appendingStreamed(shown, batch, atMs: atMs).events
    }

    /// `appendStreamed`, and whether it only added rows after the ones shown.
    static func appendingStreamed(
        _ shown: [TimedEvent],
        _ batch: [StreamedEvent],
        atMs: Double
    ) -> (events: [TimedEvent], appended: Bool) {
        var newest = shown.last?.seq ?? 0
        var added: [TimedEvent] = []
        var late: [TimedEvent] = []
        for streamed in batch {
            if let seq = streamed.seq {
                let row = TimedEvent(seq: seq, atMs: atMs, conversation: streamed.conversation, event: streamed.event)
                if seq > newest {
                    added.append(row)
                    newest = seq
                } else {
                    late.append(row)
                }
            } else {
                added.append(TimedEvent(
                    seq: newest, atMs: atMs, conversation: streamed.conversation,
                    event: streamed.event, signal: true
                ))
            }
        }
        let next = added.isEmpty ? shown : shown + added
        return late.isEmpty ? (next, true) : mergingSaved(next, late)
    }
}

// MARK: - What a step says

enum StepText {
    static let commandPreview = 50

    /// A step's title and the short detail beside it, as the desktop's `step-text.ts` words them.
    static func of(_ step: RunStep) -> (title: String, detail: String?) {
        guard let role = step.role else { return (step.title, emptyToNil(step.detail)) }
        switch role.kind {
        case "edit":
            return (role.verb ?? "Edited", emptyToNil(step.locations.first))
        case "subagent":
            return ("Agent", step.detail)
        case "command":
            let command = role.command ?? ""
            if command.isEmpty { return ("Ran a command", nil) }
            let preview = command.count > commandPreview
                ? String(command.prefix(commandPreview)).trimmingCharacters(in: .whitespaces) + "…"
                : command
            return ("Ran", preview)
        case "fetch":
            return ("Fetched", shortURL(step.detail))
        case "webSearch":
            return ("Searched the web", step.detail)
        case "skill":
            return ("Used skill", step.detail)
        case "planMode":
            return ("Switched to plan mode", nil)
        case "toolLookup":
            return ("Looked up tools", step.detail)
        case "mcp":
            let action = role.action ?? ""
            let detail = step.detail.map { "\(action) · \($0)" } ?? action
            return ("Used \(role.server ?? "a tool")", emptyToNil(detail))
        default:
            return (step.title, emptyToNil(step.detail ?? step.locations.joined(separator: ", ")))
        }
    }

    static func line(_ step: RunStep) -> String {
        if step.role?.kind == "edit" {
            let path = step.locations.first ?? ""
            let name = path.split(separator: "/").last.map(String.init) ?? path
            return [step.role?.verb ?? "Edited", name].filter { !$0.isEmpty }.joined(separator: " ")
        }
        let text = of(step)
        return [text.title, text.detail ?? ""].filter { !$0.isEmpty }.joined(separator: " ")
    }

    private static func emptyToNil(_ text: String?) -> String? {
        guard let text, !text.isEmpty else { return nil }
        return text
    }

    private static func shortURL(_ url: String?) -> String? {
        guard var url, !url.isEmpty else { return nil }
        if let range = url.range(of: #"^[a-zA-Z]+://"#, options: .regularExpression) { url.removeSubrange(range) }
        if url.hasPrefix("www.") { url.removeFirst(4) }
        if url.hasSuffix("/") { url.removeLast() }
        return url
    }

    /// `Read 12 files, edited 3 files, ran 4 commands`, as the desktop's `tool-run-summary.ts`.
    static func runSummary(_ steps: [RunStep]) -> String {
        func count(_ kinds: String...) -> Int {
            steps.filter { kinds.contains($0.role?.kind ?? "") }.count
        }
        let reads = count("read")
        let searches = count("search", "toolLookup")
        let editSteps = count("edit")
        var seen = Set<String>()
        let edits = steps.filter {
            $0.role?.kind == "edit" && !($0.locations.first ?? "").isEmpty && seen.insert($0.locations[0]).inserted
        }.count
        let commands = count("command")
        let agents = count("subagent")
        let other = steps.count - reads - searches - commands - agents - editSteps
        let parts = [
            reads > 0 ? "read \(plural(reads, "file"))" : "",
            searches > 0 ? "ran \(plural(searches, "search", "searches"))" : "",
            edits > 0 ? "edited \(plural(edits, "file"))" : "",
            commands > 0 ? "ran \(plural(commands, "command"))" : "",
            agents > 0 ? "ran \(plural(agents, "agent"))" : "",
            other > 0 ? plural(other, "other step") : "",
        ].filter { !$0.isEmpty }
        let line = parts.joined(separator: ", ")
        return line.prefix(1).uppercased() + line.dropFirst()
    }

    static func plural(_ count: Int, _ one: String, _ many: String? = nil) -> String {
        "\(count) \(count == 1 ? one : (many ?? one + "s"))"
    }

    /// Under a minute: `Worked for 12s`. Otherwise `Worked for 2m 5s`.
    static func workedFor(startMs: Double, endMs: Double) -> String {
        let elapsed = max(0, endMs - startMs)
        let total = elapsed == 0 ? 0 : max(1, Int((elapsed / 1000).rounded()))
        let minutes = total / 60
        let seconds = total % 60
        return minutes == 0 ? "Worked for \(seconds)s" : "Worked for \(minutes)m \(seconds)s"
    }

    /// What a decided card says instead of its buttons, as `approvals/payload.ts`.
    static func resolvedChip(_ item: ApprovalItem, now: Date) -> String {
        let age = WaitLabel.since(item.doneAtMs ?? now.epochMs, now: now)
        let when = age == "now" ? "just now" : "\(age) ago"
        if item.isQuestion { return "\(item.state == .approved ? "Answered" : "Skipped") · \(when)" }
        if item.state == .approved { return "Approved by you · \(when)" }
        return "\(item.noLabel) · \(when)"
    }

    /// The picked options, then what was typed, as the agent gets them.
    static func composeAnswer(selected: [String], typed: String) -> String {
        (selected + [typed.trimmingCharacters(in: .whitespacesAndNewlines)])
            .filter { !$0.isEmpty }
            .joined(separator: ", ")
    }
}
