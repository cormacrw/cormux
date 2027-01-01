import Foundation

// A thread's transcript on the wire. `AgentEvent` and `HostEvent` fields are snake_case, as the
// Mac exports them.

enum ToolCallStatus: String, LenientEnum {
    case pending, inProgress, completed, failed, unknown
}

/// What a tool call does, as the engine's adapter understood it.
struct ToolRole: Decodable, Equatable {
    var kind: String
    var verb: String?
    var command: String?
    var server: String?
    var action: String?

    static let other = ToolRole(kind: "other")
}

struct ToolCall: Equatable {
    var id: String
    var title: String
    var role: ToolRole
    var status: ToolCallStatus
    var locations: [String]
    var detail: String?
    var hidden: Bool
    var parentId: String?
}

struct ToolCallUpdate: Equatable {
    var id: String
    var title: String?
    var status: ToolCallStatus?
    var locations: [String]
    var output: String?
}

struct PlanStep: Decodable, Equatable {
    var content: String
    var status: String
}

struct ThreadReport: Decodable, Equatable {
    var threadId: String
    var title: String
    var status: String
    var body: String

    enum CodingKeys: String, CodingKey {
        case threadId = "thread_id"
        case title, status, body
    }
}

/// Something the core did in a thread. Only what decides where its row goes is read.
struct TimelineStep: Decodable, Equatable {
    var kind: String
    /// A legacy step says itself whether it joins a run of tool steps.
    var run: Bool?

    /// `CONVERSATION_STEP_KINDS` in the bindings: a step that begins a conversation.
    var beginsConversation: Bool { kind == "sessionStarted" || kind == "sessionResumed" }

    /// `STEP_ROW` in the desktop's `timeline/fold.ts`: these sit among the tool steps.
    var joinsRun: Bool {
        if kind == "legacy" { return run ?? false }
        return kind == "findingsReceived" || kind == "findingsFixed"
    }
}

enum TranscriptEvent: Decodable, Equatable {
    /// `role` is `user`, `agent` or `thought`. A message from the user holds the images and
    /// recordings sent with it.
    case messageChunk(role: String, text: String, attachments: [MessageMedia] = [])
    case threadReports([ThreadReport])
    case streamLagged
    case toolCall(ToolCall)
    case toolCallUpdate(ToolCallUpdate)
    case plan([PlanStep])
    case permission(id: String, card: ApprovalPayload, autoApproved: Bool)
    case currentTool(title: String)
    case step(id: String, title: String, detail: String?, step: TimelineStep)
    case turnEnd(error: String?)
    case engineExited
    case sessionStarted
    case usage
    /// A briefing, or an event type this build doesn't know: nothing is drawn for it.
    case other(String)

    /// `TURN_ENDING_EVENTS` in the bindings.
    var endsTurn: Bool {
        switch self {
        case .turnEnd, .engineExited: return true
        default: return false
        }
    }

    private enum K: String, CodingKey {
        case type, role, text, reports, id, title, status, locations, detail, hidden
        case parentId = "parent_id"
        case output, entries, card
        case autoApproved = "auto_approved"
        case step, error, attachments
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        let type = try c.decode(String.self, forKey: .type)
        switch type {
        case "messageChunk":
            self = .messageChunk(
                role: c.value(.role, or: "agent"),
                text: c.value(.text, or: ""),
                attachments: c.lossy(MessageMedia.self, .attachments)
            )
        case "threadReports":
            self = .threadReports(c.lossy(ThreadReport.self, .reports))
        case "streamLagged":
            self = .streamLagged
        case "toolCall":
            self = .toolCall(ToolCall(
                id: try c.decode(String.self, forKey: .id),
                title: c.value(.title, or: ""),
                role: c.value(.role, or: ToolRole.other),
                status: c.value(.status, or: .unknown),
                locations: c.lossy(String.self, .locations),
                detail: c.optional(String.self, .detail),
                hidden: c.value(.hidden, or: false),
                parentId: c.optional(String.self, .parentId)
            ))
        case "toolCallUpdate":
            self = .toolCallUpdate(ToolCallUpdate(
                id: try c.decode(String.self, forKey: .id),
                title: c.optional(String.self, .title),
                status: c.optional(ToolCallStatus.self, .status),
                locations: c.lossy(String.self, .locations),
                output: c.optional(String.self, .output)
            ))
        case "plan":
            self = .plan(c.lossy(PlanStep.self, .entries))
        case "permission":
            self = .permission(
                id: try c.decode(String.self, forKey: .id),
                card: try c.decode(ApprovalPayload.self, forKey: .card),
                autoApproved: c.value(.autoApproved, or: false)
            )
        case "currentTool":
            self = .currentTool(title: c.value(.title, or: ""))
        case "step":
            self = .step(
                id: try c.decode(String.self, forKey: .id),
                title: c.value(.title, or: ""),
                detail: c.optional(String.self, .detail),
                step: c.value(.step, or: TimelineStep(kind: "legacy", run: false))
            )
        case "turnEnd":
            self = .turnEnd(error: c.optional(String.self, .error))
        case "engineExited":
            self = .engineExited
        case "sessionStarted":
            self = .sessionStarted
        case "usage":
            self = .usage
        default:
            self = .other(type)
        }
    }
}

/// A row read from the store.
struct SavedEvent: Decodable {
    var seq: Int
    var atMs: Double
    var conversation: String
    var event: TranscriptEvent
}

/// An event as the stream sends it: `seq` is nil for a signal that was never saved.
struct StreamedEvent: Decodable {
    var seq: Int?
    var conversation: String
    var event: TranscriptEvent
}

/// A window of a thread's transcript, oldest first.
struct TranscriptPage: Decodable {
    var events: [SavedEvent]
    var oldestSeq: Int?
    var newestSeq: Int?
    var hasOlder: Bool
    var hasNewer: Bool

    enum CodingKeys: String, CodingKey { case events, oldestSeq, newestSeq, hasOlder, hasNewer }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        events = c.lossy(SavedEvent.self, .events)
        oldestSeq = c.optional(Int.self, .oldestSeq)
        newestSeq = c.optional(Int.self, .newestSeq)
        hasOlder = c.value(.hasOlder, or: false)
        hasNewer = c.value(.hasNewer, or: false)
    }
}
