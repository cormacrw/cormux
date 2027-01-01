import Foundation

// The runner's JSON, as `src/lib/ipc/bindings.ts` has it. Only the parts the phone uses are
// read: the snapshot is the window's and carries far more. Everything decodes leniently, since
// the Mac app adds fields and enum cases.

// MARK: - Snapshot

struct Snapshot: Decodable {
    var version: Int
    var settings: SnapshotSettings
    var persisted: PersistedSnapshot
    /// Every live workspace.
    var workspaces: [WorkspaceRecord]
    var remote: RemoteStatus
    var workspaceOwnThreads: [WorkspaceOwnThread]
    var workspacesNeedingAttention: [String]
    var workspacePendingApprovals: [WorkspacePendingApprovals]

    enum CodingKeys: String, CodingKey {
        case version, settings, persisted, workspaces, remote, workspaceOwnThreads,
             workspacesNeedingAttention, workspacePendingApprovals
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        version = try c.decode(Int.self, forKey: .version)
        settings = c.value(.settings, or: SnapshotSettings())
        persisted = try c.decode(PersistedSnapshot.self, forKey: .persisted)
        workspaces = c.lossy(WorkspaceRecord.self, .workspaces)
        remote = c.value(.remote, or: RemoteStatus())
        workspaceOwnThreads = c.lossy(WorkspaceOwnThread.self, .workspaceOwnThreads)
        workspacesNeedingAttention = c.lossy(String.self, .workspacesNeedingAttention)
        workspacePendingApprovals = c.lossy(WorkspacePendingApprovals.self, .workspacePendingApprovals)
    }
}

struct SnapshotSettings: Decodable {
    var remoteBatteryFloor: Int = 30
    var remoteKeepAwake: Bool = true
    var defaultEngine: String = "claude"
    var defaultRepo: String = ""

    enum CodingKeys: String, CodingKey {
        case remoteBatteryFloor, remoteKeepAwake, defaultEngine, defaultRepo
    }

    init() {}

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        remoteBatteryFloor = c.value(.remoteBatteryFloor, or: 30)
        remoteKeepAwake = c.value(.remoteKeepAwake, or: true)
        defaultEngine = c.value(.defaultEngine, or: "claude")
        defaultRepo = c.value(.defaultRepo, or: "")
    }
}

struct PersistedSnapshot: Decodable {
    var repos: [RepoRecord]
    var workspaces: [WorkspaceRow]
    var threads: [ThreadRow]
    var threadActivity: [ThreadActivityRow]
    var approvals: [ApprovalRow]
    /// The threads the Mac deletes once their branch's pull request is merged.
    var deleteWhenMerged: [String]
    /// The PRs the Mac has synced from GitHub.
    var pullRequests: [PrRow]
    /// What the open threads' agents pinned with `attach_entity`, oldest first.
    var entities: [EntityRow]

    enum CodingKeys: String, CodingKey {
        case repos, workspaces, threads, threadActivity, approvals, deleteWhenMerged, pullRequests, entities
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        repos = c.lossy(RepoRecord.self, .repos)
        workspaces = c.lossy(WorkspaceRow.self, .workspaces)
        threads = c.lossy(ThreadRow.self, .threads)
        threadActivity = c.lossy(ThreadActivityRow.self, .threadActivity)
        approvals = c.lossy(ApprovalRow.self, .approvals)
        deleteWhenMerged = c.lossy(String.self, .deleteWhenMerged)
        pullRequests = c.lossy(PrRow.self, .pullRequests)
        entities = c.lossy(EntityRow.self, .entities)
    }
}

/// A PR, ticket, doc or link a thread's agent attached to its work.
struct EntityRow: Decodable {
    var threadId: String
    var name: String
    var url: String
}

/// A synced pull request. Only what the PR icon and its link read.
struct PrRow: Decodable {
    var repoId: String?
    var payload: PrPayload
}

struct PrPayload: Decodable {
    var num: Int
    var head: String
    var review: String
    var isDraft: Bool
    var htmlUrl: String
    var repoId: String?

    enum CodingKeys: String, CodingKey {
        case num, head, review, isDraft, htmlUrl, repoId
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        num = try c.decode(Int.self, forKey: .num)
        head = c.value(.head, or: "")
        review = c.value(.review, or: "")
        isDraft = c.value(.isDraft, or: false)
        htmlUrl = c.value(.htmlUrl, or: "")
        repoId = c.optional(String.self, .repoId)
    }
}

struct RepoRecord: Decodable, Identifiable, Equatable {
    var id: String
    var name: String
    var defaultBranch: String?
    /// The file in the Mac's media folder the repo shows as its thumbnail; nil for its letter.
    var thumbnail: String?
}

struct WorkspaceRow: Decodable, Identifiable {
    var id: String
    var repoId: String
    var name: String
    var branch: String
    var worktreePath: String?
    var createdAtMs: Double?
    var archivedAt: String?
    /// The PR the workspace opened from its branch, if it opened one.
    var prNumber: Int?
    var prHtmlUrl: String?
}

enum WorkspaceLifecycle: String, LenientEnum {
    case provisioning, ready, running, paused, idle, tearingDown, provisioningFailed, unknown
}

/// A live workspace, with what only the running app knows of it.
struct WorkspaceRecord: Decodable, Identifiable {
    var id: String
    var repoId: String
    var name: String
    var branch: String
    var worktreePath: String?
    var status: WorkspaceLifecycle
    var activity: WorkspaceActivity?
}

struct WorkspaceActivity: Decodable {
    var kind: String
}

enum ThreadStatus: String, LenientEnum {
    case provisioning, running, paused, idle, unknown

    /// `WORKING_THREAD_STATUSES` in the bindings: an agent working or starting.
    var isWorking: Bool { self == .running || self == .provisioning }
}

struct ThreadRow: Decodable, Identifiable {
    var id: String
    var workspaceId: String
    var title: String
    var role: String?
    var engine: String
    var status: ThreadStatus
    var retired: Bool?
    var parentThreadId: String?
}

struct ThreadActivityRow: Decodable {
    var threadId: String
    var atMs: Double
}

struct WorkspaceOwnThread: Decodable {
    var workspaceId: String
    var threadId: String
}

struct WorkspacePendingApprovals: Decodable {
    var workspaceId: String
    var count: Int
}

// MARK: - Approvals

enum ApprovalStatus: String, LenientEnum {
    case pending, approved, denied, unknown
}

struct ApprovalRow: Decodable, Identifiable, Equatable {
    var id: String
    var threadId: String
    var status: ApprovalStatus
    var tool: String?
    /// Nil when the stored card can't be read; the timeline falls back to the permission event.
    var payload: ApprovalPayload?

    enum CodingKeys: String, CodingKey { case id, threadId, status, tool, payload }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        threadId = try c.decode(String.self, forKey: .threadId)
        status = c.value(.status, or: .unknown)
        tool = c.optional(String.self, .tool)
        payload = c.optional(ApprovalPayload.self, .payload)
    }
}

/// What an approval card shows, and how it was answered.
struct ApprovalPayload: Decodable, Equatable {
    var title: String
    var what: String
    var why: String
    var okLabel: String
    var noLabel: String
    var resolvedAtMs: Double?
    var denyReason: String?
    var questions: [AgentQuestion]
    var answers: [String: String]

    enum CodingKeys: String, CodingKey {
        case title, what, why, okLabel, noLabel, resolvedAtMs, denyReason, questions, answers
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        title = c.value(.title, or: "")
        what = c.value(.what, or: "")
        why = c.value(.why, or: "")
        okLabel = c.value(.okLabel, or: "Approve")
        noLabel = c.value(.noLabel, or: "Deny")
        resolvedAtMs = c.optional(Double.self, .resolvedAtMs)
        denyReason = c.optional(String.self, .denyReason)
        questions = c.lossy(AgentQuestion.self, .questions)
        answers = c.value(.answers, or: [:])
    }
}

struct AgentQuestion: Decodable, Equatable {
    var question: String
    var header: String?
    var options: [QuestionOption]
    var multiSelect: Bool

    enum CodingKeys: String, CodingKey { case question, header, options, multiSelect }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        question = try c.decode(String.self, forKey: .question)
        header = c.optional(String.self, .header)
        options = c.lossy(QuestionOption.self, .options)
        multiSelect = c.value(.multiSelect, or: false)
    }
}

struct QuestionOption: Decodable, Equatable {
    var label: String
    var description: String?
}

// MARK: - The runner

enum RemoteState: String, LenientEnum {
    case off, waitingForTailscale, listening, failed, unknown
}

struct RemoteStatus: Decodable {
    var state: RemoteState = .unknown
    var port: Int = 47600
    var address: String?
    var power: PowerStatus = PowerStatus()

    enum CodingKeys: String, CodingKey { case state, port, address, power }

    init() {}

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        state = c.value(.state, or: .unknown)
        port = c.value(.port, or: 47600)
        address = c.optional(String.self, .address)
        power = c.value(.power, or: PowerStatus())
    }
}

struct PowerStatus: Decodable, Equatable {
    var keepingAwake: Bool = false
    var onAc: Bool = false
    /// Nil on a Mac with no battery, and until the first reading.
    var batteryPercent: Int?

    enum CodingKeys: String, CodingKey { case keepingAwake, onAc, batteryPercent }

    init() {}

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        keepingAwake = c.value(.keepingAwake, or: false)
        onAc = c.value(.onAc, or: false)
        batteryPercent = c.optional(Double.self, .batteryPercent).map { Int($0.rounded()) }
    }
}

struct Health: Decodable {
    var app: String
    var version: String
    var name: String
}

struct Paired: Decodable {
    var deviceId: String
    var token: String
}

struct ApiErrorBody: Decodable {
    var kind: String?
    var message: String?
}

// MARK: - Engines and new threads

struct EngineStatus: Decodable, Identifiable {
    var kind: String
    var installed: Bool
    var signedIn: Bool?
    var id: String { kind }
}

struct ThreadModels: Decodable {
    var current: String?
    var options: [ModelOption]

    enum CodingKeys: String, CodingKey { case current, options }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        current = c.optional(String.self, .current)
        options = c.lossy(ModelOption.self, .options)
    }
}

struct ModelOption: Decodable, Identifiable, Equatable {
    var id: String
    var label: String
}

/// A Claude Code skill the composer's `/` picker offers. Plugin skills are named `plugin:skill`.
struct Skill: Decodable, Identifiable, Equatable {
    var name: String
    var description: String
    var id: String { name }
}

struct PromptAttachment: Encodable {
    var name: String
    var dataBase64: String
}

struct CreateWorkspaceInput: Encodable {
    var repoId: String
    /// Empty to have one drafted from the goal.
    var name: String = ""
    /// Empty to have one drafted from the goal.
    var branch: String = ""
    var base: String? = nil
    var goal: String
    var model: String?
    var effort: String? = nil
    var engine: String?
    var attachments: [PromptAttachment] = []

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: AnyKey.self)
        try c.encode(repoId, forKey: AnyKey("repoId"))
        try c.encode(name, forKey: AnyKey("name"))
        try c.encode(branch, forKey: AnyKey("branch"))
        // The Mac reads a missing key and a null differently for some of these: send them all.
        try c.encode(base, forKey: AnyKey("base"))
        try c.encode(goal, forKey: AnyKey("goal"))
        try c.encode(model, forKey: AnyKey("model"))
        try c.encode(effort, forKey: AnyKey("effort"))
        try c.encode(engine, forKey: AnyKey("engine"))
        try c.encode(attachments, forKey: AnyKey("attachments"))
    }
}

struct CreatedThread: Decodable {
    var workspaceId: String
    var threadId: String
}

/// What deleting a thread takes with it, as the Mac worked it out.
struct TeardownPreview: Decodable, Equatable {
    struct DataLoss: Decodable, Equatable {
        /// The worktree has uncommitted changes, or git couldn't say, so the user confirms first.
        var askFirst: Bool
        var warning: String?

        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            // A Mac too old to say asks, as it always did.
            askFirst = try c.decodeIfPresent(Bool.self, forKey: .askFirst) ?? true
            warning = try c.decodeIfPresent(String.self, forKey: .warning)
        }

        private enum CodingKeys: String, CodingKey { case askFirst, warning }
    }

    var branch: String
    /// Whether the Mac would delete the branch too; it keeps one holding work found nowhere else.
    var deleteBranchDefault: Bool
    var dataLoss: DataLoss?
}

struct SentMessage: Decodable {
    var seq: Int
    var text: String
}

// MARK: - Media

enum MediaKind: String, LenientEnum {
    case image, video, unknown
}

/// An image or recording sent with a message: a copy in the Mac's media folder, and a square
/// thumbnail beside it (none for a WebM recording). `MessageMedia` in the bindings.
struct MessageMedia: Decodable, Equatable {
    var kind: MediaKind
    var name: String
    /// A path on the Mac; the runner serves it by its file name.
    var path: String
    var thumbnail: String?

    /// The copy's path on the runner, `/v1/media/<file>`.
    var runnerPath: String { "/v1/media/\(RunnerAPI.segment(Self.fileName(path)))" }
    /// The thumbnail's file name, which `MediaResolver.fileData` fetches.
    var thumbnailFile: String? { thumbnail.map(Self.fileName) }

    private static func fileName(_ path: String) -> String {
        path.split(separator: "/").last.map(String.init) ?? path
    }
}

struct RemoteMedia: Decodable {
    var kind: MediaKind
    var name: String
    /// A path on the runner, `/v1/media/<file>`.
    var url: String
    /// A data URL for an image small enough to show at once.
    var previewUrl: String?
}

// MARK: - The live connection

struct NotificationPayload: Decodable, Equatable {
    var body: String
    var workspaceId: String?
    var threadId: String?
}

struct ToastPayload: Decodable, Equatable {
    var tone: String?
    var parts: [ToastPart]
    var workspaceId: String?
    var threadId: String?

    enum CodingKeys: String, CodingKey { case tone, parts, workspaceId, threadId }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        tone = c.optional(String.self, .tone)
        parts = c.lossy(ToastPart.self, .parts)
        workspaceId = c.optional(String.self, .workspaceId)
        threadId = c.optional(String.self, .threadId)
    }

    var text: String { parts.map(\.value).joined() }
}

struct ToastPart: Decodable, Equatable {
    var type: String
    var value: String
}

/// What the runner sends on the WebSocket.
enum ServerMessage: Decodable {
    case hello(version: Int)
    case stateChanged(version: Int)
    case resync
    case notification(NotificationPayload)
    case toast(ToastPayload)
    case threadEvent(threadId: String, event: StreamedEvent)
    case error(message: String)
    /// A message type this build doesn't know.
    case unknown(String)

    enum CodingKeys: String, CodingKey { case type, version, payload, threadId, event, message }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let type = try c.decode(String.self, forKey: .type)
        switch type {
        case "hello":
            self = .hello(version: try c.decode(Int.self, forKey: .version))
        case "stateChanged":
            self = .stateChanged(version: try c.decode(Int.self, forKey: .version))
        case "resync":
            self = .resync
        case "notification":
            self = .notification(try c.decode(NotificationPayload.self, forKey: .payload))
        case "toast":
            self = .toast(try c.decode(ToastPayload.self, forKey: .payload))
        case "threadEvent":
            self = .threadEvent(
                threadId: try c.decode(String.self, forKey: .threadId),
                event: try c.decode(StreamedEvent.self, forKey: .event)
            )
        case "error":
            self = .error(message: c.value(.message, or: ""))
        default:
            self = .unknown(type)
        }
    }
}
