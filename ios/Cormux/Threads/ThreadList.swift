import Foundation

/// One thread as the list shows it.
struct ThreadSummary: Identifiable, Equatable {
    /// What a thread is waiting on, or `nil` while its agent works.
    enum Need: Equatable {
        case approval(ApprovalRow)
        case question(ApprovalRow)
        case setupFailed
        case paused
        case finished
    }

    var id: String
    var workspaceId: String
    var title: String
    var repoId: String
    var repoName: String
    /// The repo's thumbnail in the Mac's media folder; nil shows its letter badge.
    var repoThumbnail: String? = nil
    var branch: String
    var engine: String
    var status: ThreadStatus
    var worktreePath: String?
    var need: Need?
    /// When the thread last moved, which is when it started waiting.
    var lastActivityMs: Double?
    var pendingApprovals: [ApprovalRow]
    /// Its workspace's own thread on a branch of its own, so Delete once merged applies.
    var canDeleteWhenMerged = false
    /// The Mac deletes it once its branch's pull request is merged.
    var deleteWhenMerged = false
    /// The pull request for the thread's branch, the one the Mac's sidebar shows.
    var pr: ThreadPr? = nil
    /// What its agent attached with `attach_entity`, oldest first, without the branch's PR,
    /// which `pr` already shows.
    var references: [ThreadReference] = []

    var isWaiting: Bool { need != nil }

    var stateText: String {
        switch need {
        case .approval: return "Wants your approval"
        case .question: return "Asked you a question"
        case .setupFailed: return "Setup failed"
        case .paused: return "Paused"
        case .finished: return "Finished its turn"
        case nil:
            switch status {
            case .provisioning: return "Setting up"
            case .running: return "Working"
            case .paused: return "Paused"
            default: return "Idle"
            }
        }
    }

    /// What the list says under the title. The sections already say which threads finished and
    /// which are working, so only what they don't say is spelled out.
    var listNote: String? {
        switch need {
        case .approval, .question, .setupFailed, .paused: return stateText
        case .finished: return nil
        case nil: return status == .provisioning ? stateText : nil
        }
    }

    /// Waiting on the user, and moved since they last had it open on this phone. A thread never
    /// opened here counts from `baselineMs`, when the phone first read the list.
    func isUnread(seenAtMs: Double?, baselineMs: Double) -> Bool {
        isWaiting && (lastActivityMs ?? 0) > (seenAtMs ?? baselineMs)
    }

    /// The first approval waiting, which the list can answer without opening the thread.
    var firstPending: ApprovalRow? { pendingApprovals.first }
}

/// A branch's pull request, as `branchPullRequest` in `src/lib/changes/branch-pr.ts` finds it.
/// Merged and queued come from gh-stack, which the snapshot doesn't carry, so the phone tells
/// apart only the open states.
struct ThreadPr: Equatable {
    enum State: String, Equatable {
        case open, draft, approved
    }

    var number: Int
    var url: URL?
    var state: State

    var label: String {
        switch state {
        case .open: return "PR #\(number) open"
        case .draft: return "Draft PR #\(number)"
        case .approved: return "PR #\(number) approved"
        }
    }

    /// The PR the workspace opened from this branch, or else a synced one with it as its head.
    static func find(
        repoId: String,
        branch: String,
        opened: (number: Int, url: String?)?,
        synced: [PrRow]
    ) -> ThreadPr? {
        let inRepo = synced.filter { ($0.payload.repoId ?? $0.repoId) == repoId }
        let match: PrPayload?
        let number: Int
        let url: String?
        if let opened {
            match = inRepo.first { $0.payload.num == opened.number }?.payload
            number = opened.number
            url = match?.htmlUrl ?? opened.url
        } else if let found = inRepo.first(where: { $0.payload.head == branch })?.payload {
            match = found
            number = found.num
            url = found.htmlUrl
        } else {
            return nil
        }
        let state: State = match?.isDraft == true ? .draft : match?.review == "approved" ? .approved : .open
        return ThreadPr(number: number, url: url.flatMap { $0.isEmpty ? nil : URL(string: $0) }, state: state)
    }
}

/// Everything the screens read of a snapshot, worked out once, off the main actor.
struct HomeModel: Equatable {
    var version: Int
    /// Waiting on the user, most recently active first.
    var waiting: [ThreadSummary]
    /// Working, most recently active first.
    var working: [ThreadSummary]
    var repos: [RepoRecord]
    var defaultRepoId: String?
    var defaultEngine: String
    var remoteState: RemoteState
    var power: PowerStatus
    var keepAwake: Bool
    var batteryFloor: Int
    /// Every approval a live thread has, pending or answered, by thread.
    var approvalsByThread: [String: [ApprovalRow]]

    var all: [ThreadSummary] { waiting + working }

    func thread(_ id: String) -> ThreadSummary? {
        all.first { $0.id == id }
    }

    /// Which threads wait on the user is the Mac's call: a workspace is in
    /// `workspacesNeedingAttention` or it isn't. A workspace can hold more than one thread, so
    /// within one that needs attention, a thread waits when it has an approval pending or its
    /// agent isn't working. Nothing else is decided here.
    init(snapshot: Snapshot) {
        version = snapshot.version
        let persisted = snapshot.persisted
        let live = Dictionary(keepingFirst: snapshot.workspaces.map { ($0.id, $0) })
        let repoNames = Dictionary(keepingFirst: persisted.repos.map { ($0.id, $0.name) })
        let repoThumbnails = Dictionary(keepingFirst: persisted.repos.compactMap { repo in repo.thumbnail.map { (repo.id, $0) } })
        let needing = Set(snapshot.workspacesNeedingAttention)
        let ownThread = Dictionary(keepingFirst: snapshot.workspaceOwnThreads.map { ($0.workspaceId, $0.threadId) })
        let activity = Dictionary(keepingFirst: persisted.threadActivity.map { ($0.threadId, $0.atMs) })
        let created = Dictionary(keepingFirst: persisted.workspaces.compactMap { row in row.createdAtMs.map { (row.id, $0) } })
        let deletingWhenMerged = Set(persisted.deleteWhenMerged)
        let opened = Dictionary(keepingFirst: persisted.workspaces.compactMap { row in row.prNumber.map { (row.id, (number: $0, url: row.prHtmlUrl)) } })
        var approvals: [String: [ApprovalRow]] = [:]
        for row in persisted.approvals { approvals[row.threadId, default: []].append(row) }
        var attached: [String: [EntityRow]] = [:]
        for row in persisted.entities { attached[row.threadId, default: []].append(row) }

        var waiting: [ThreadSummary] = []
        var working: [ThreadSummary] = []
        for thread in persisted.threads where thread.retired != true {
            guard let workspace = live[thread.workspaceId], workspace.status != .tearingDown else { continue }
            let pending = (approvals[thread.id] ?? []).filter { $0.status == .pending }
            let waits = needing.contains(workspace.id) && (!pending.isEmpty || !thread.status.isWorking)
            var need: ThreadSummary.Need?
            if waits {
                if let first = pending.first {
                    need = (first.payload?.questions.isEmpty ?? true) ? .approval(first) : .question(first)
                } else if workspace.status == .provisioningFailed {
                    need = .setupFailed
                } else if thread.status == .paused {
                    need = .paused
                } else {
                    need = .finished
                }
            }
            // A workspace's own thread is titled by its role; the workspace's name says what it is.
            let isOwn = ownThread[workspace.id] == thread.id
            let title = isOwn || thread.title.isEmpty ? workspace.name : thread.title
            let pr = ThreadPr.find(
                repoId: workspace.repoId,
                branch: workspace.branch,
                opened: opened[workspace.id],
                synced: persisted.pullRequests
            )
            let summary = ThreadSummary(
                id: thread.id,
                workspaceId: workspace.id,
                title: title,
                repoId: workspace.repoId,
                repoName: repoNames[workspace.repoId] ?? workspace.repoId,
                repoThumbnail: repoThumbnails[workspace.repoId],
                branch: workspace.branch,
                engine: thread.engine,
                status: thread.status,
                worktreePath: workspace.worktreePath,
                need: need,
                lastActivityMs: activity[thread.id] ?? created[workspace.id],
                pendingApprovals: pending,
                canDeleteWhenMerged: isOwn,
                deleteWhenMerged: deletingWhenMerged.contains(thread.id),
                pr: pr,
                references: ThreadReference.list(attached[thread.id] ?? [], without: pr?.url)
            )
            if waits { waiting.append(summary) } else { working.append(summary) }
        }
        self.waiting = Self.mostRecentFirst(waiting)
        self.working = Self.mostRecentFirst(working)
        repos = persisted.repos
        defaultRepoId = persisted.repos.contains { $0.id == snapshot.settings.defaultRepo }
            ? snapshot.settings.defaultRepo
            : persisted.repos.first?.id
        defaultEngine = snapshot.settings.defaultEngine
        remoteState = snapshot.remote.state
        power = snapshot.remote.power
        keepAwake = snapshot.settings.remoteKeepAwake
        batteryFloor = snapshot.settings.remoteBatteryFloor
        let shown = Set((waiting + working).map(\.id))
        approvalsByThread = approvals.filter { shown.contains($0.key) }
    }

    /// Whatever moved last is on top; a thread that has never moved counts from when it was made.
    static func mostRecentFirst(_ threads: [ThreadSummary]) -> [ThreadSummary] {
        threads.sorted {
            ($0.lastActivityMs ?? 0, $0.id) > ($1.lastActivityMs ?? 0, $1.id)
        }
    }

    /// Without the threads in `ids`, such as ones being deleted.
    func excluding(_ ids: Set<String>) -> HomeModel {
        guard !ids.isEmpty else { return self }
        var copy = self
        copy.waiting = waiting.filter { !ids.contains($0.id) }
        copy.working = working.filter { !ids.contains($0.id) }
        return copy
    }

    func matching(_ query: String) -> HomeModel {
        let needle = query.trimmingCharacters(in: .whitespaces).lowercased()
        guard !needle.isEmpty else { return self }
        func matches(_ thread: ThreadSummary) -> Bool {
            "\(thread.title) \(thread.repoName) \(thread.branch)".lowercased().contains(needle)
        }
        var copy = self
        copy.waiting = waiting.filter(matches)
        copy.working = working.filter(matches)
        return copy
    }
}

/// Putting a thread away for a while. Kept on this phone, as the Mac keeps its own per machine.
enum Snooze {
    /// How long a swipe snoozes for.
    static let durationMs: Double = 3 * 60 * 60 * 1000

    /// Snoozed threads leave their sections for one of their own, soonest back first.
    static func split(
        _ threads: [ThreadSummary],
        until: [String: Double],
        nowMs: Double
    ) -> (awake: [ThreadSummary], snoozed: [ThreadSummary]) {
        func snoozed(_ thread: ThreadSummary) -> Bool { (until[thread.id] ?? 0) > nowMs }
        return (
            threads.filter { !snoozed($0) },
            threads.filter(snoozed).sorted { (until[$0.id] ?? 0, $0.id) < (until[$1.id] ?? 0, $1.id) }
        )
    }
}

enum EngineName {
    /// `ENGINE_OPTIONS` on the desktop; a kind this build doesn't know is shown as it is.
    static func display(_ kind: String) -> String {
        switch kind {
        case "claude": return "Claude"
        case "codex": return "Codex"
        case "antigravity": return "Antigravity"
        default: return kind
        }
    }

    static func asset(_ kind: String) -> String? {
        switch kind {
        case "claude": return "EngineClaude"
        case "codex": return "EngineCodex"
        case "antigravity": return "EngineAntigravity"
        default: return nil
        }
    }
}

enum WaitLabel {
    /// How long ago, as the list says it: `now`, `24 min`, `3 hr`, `2 d`.
    static func since(_ atMs: Double?, now: Date) -> String {
        guard let atMs else { return "" }
        let seconds = max(0, now.timeIntervalSince1970 - atMs / 1000)
        if seconds < 60 { return "now" }
        if seconds < 3600 { return "\(Int(seconds / 60)) min" }
        if seconds < 86400 { return "\(Int(seconds / 3600)) hr" }
        return "\(Int(seconds / 86400)) d"
    }
}

extension Date {
    /// Milliseconds since 1970, the unit the Mac stamps everything in.
    var epochMs: Double { timeIntervalSince1970 * 1000 }
}

extension Dictionary {
    /// From pairs whose keys may repeat; a repeated key keeps its first value.
    init<S: Sequence>(keepingFirst pairs: S) where S.Element == (Key, Value) {
        self.init(pairs, uniquingKeysWith: { first, _ in first })
    }
}
