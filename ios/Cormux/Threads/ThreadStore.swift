import Foundation
import UIKit
import Observation

/// One thread's loaded history and what its conversation shows. It subscribes before it reads,
/// pages backwards with `beforeSeq`, and catches up with `afterSeq` when the stream lags or the
/// connection comes back.
@MainActor
@Observable
final class ThreadStore {
    let threadId: String

    private(set) var items: [TimelineItem] = []
    /// What the agent last said it is doing, while it works.
    private(set) var currentTool: String?
    /// False until the thread's history has been read once.
    private(set) var loaded = false
    private(set) var hasOlder = false
    private(set) var loadingOlder = false
    /// Why the last read of the history failed, while nothing has been read.
    private(set) var loadError: Error?
    /// A message sent from here that the stream hasn't echoed yet.
    private(set) var sending: String?
    /// The thread as the snapshot lists it. Kept here, and set only when it changes, so a
    /// screen showing the thread isn't drawn again for activity in other threads, which a read
    /// of the whole snapshot would be.
    private(set) var summary: ThreadSummary?

    @ObservationIgnored private weak var client: RunnerClient?
    /// Every event read or streamed, in store order. Readable for tests.
    @ObservationIgnored private(set) var events: [TimedEvent] = []
    @ObservationIgnored private var approvals: [ApprovalRow] = []
    @ObservationIgnored private var oldestSeq: Int?
    @ObservationIgnored private var newestSavedSeq: Int?
    @ObservationIgnored private var pending: [StreamedEvent] = []
    @ObservationIgnored private var flush: Task<Void, Never>?
    @ObservationIgnored private var catchingUp = false
    @ObservationIgnored private var catchUpAgain = false
    @ObservationIgnored private var opens = 0
    /// The conversation folded so far, kept so streamed events fold onto it rather than the
    /// whole conversation being folded again for every batch.
    @ObservationIgnored private var folder = TimelineFolder(approvals: [])
    /// How many of `events` the folder has seen, and which conversation it folded them for.
    @ObservationIgnored private var folded: (events: Int, conversation: String)?

    static let page = 300

    init(threadId: String, client: RunnerClient?) {
        self.threadId = threadId
        self.client = client
    }

    // MARK: Opening and closing

    /// A screen is showing the thread: follow it, then read it.
    func open() async {
        opens += 1
        client?.watch(threadId)
        if loaded {
            await catchUp()
        } else {
            await loadNewest()
        }
    }

    func close() {
        guard opens > 0 else { return }
        opens -= 1
        client?.unwatch(threadId)
    }

    func reset() {
        events = []
        pending = []
        folded = nil
        items = []
        currentTool = nil
        loaded = false
        hasOlder = false
        oldestSeq = nil
        newestSavedSeq = nil
        loadError = nil
        sending = nil
    }

    func loadNewest() async {
        guard let api = client?.api else { return }
        do {
            let page = try await api.events(threadId: threadId, limit: Self.page)
            adoptSaved(page.events)
            oldestSeq = page.oldestSeq
            newestSavedSeq = max(newestSavedSeq ?? 0, page.newestSeq ?? 0)
            hasOlder = page.hasOlder
            loaded = true
            loadError = nil
        } catch is CancellationError {
        } catch {
            loadError = error
        }
    }

    /// Earlier rows, for scrolling back.
    func loadOlder() async {
        guard hasOlder, !loadingOlder, let oldestSeq, let api = client?.api else { return }
        loadingOlder = true
        defer { loadingOlder = false }
        do {
            let page = try await api.events(threadId: threadId, beforeSeq: oldestSeq, limit: Self.page)
            let current = events.last?.conversation
            adoptSaved(page.events)
            self.oldestSeq = page.oldestSeq ?? oldestSeq
            // Only the conversation showing is drawn: once a page reaches back past its start,
            // there is nothing older to show.
            let reachedStart = page.events.first.map { $0.conversation != current } ?? true
            hasOlder = page.hasOlder && !reachedStart
        } catch {
            // Scrolling back again asks again.
        }
    }

    /// Reads whatever was saved after the newest row held: after a lagged stream, a reconnect,
    /// or coming back to a thread that was off screen.
    func catchUp() async {
        guard loaded else {
            await loadNewest()
            return
        }
        if catchingUp {
            catchUpAgain = true
            return
        }
        catchingUp = true
        defer { catchingUp = false }
        repeat {
            catchUpAgain = false
            guard let api = client?.api else { return }
            var after = newestSavedSeq ?? 0
            do {
                while true {
                    let page = try await api.events(threadId: threadId, afterSeq: after, limit: Self.page)
                    adoptSaved(page.events)
                    guard let newest = page.newestSeq, newest > after else { break }
                    after = newest
                    newestSavedSeq = max(newestSavedSeq ?? 0, newest)
                    if !page.hasNewer { break }
                }
            } catch {
                return
            }
        } while catchUpAgain
    }

    func connectionRestored() {
        guard opens > 0 else { return }
        Task { await catchUp() }
    }

    // MARK: The stream

    func receive(_ streamed: StreamedEvent) {
        if case .streamLagged = streamed.event {
            // The stream dropped events to keep up; the store has them.
            Task { await catchUp() }
            return
        }
        pending.append(streamed)
        // Chunks arrive many to a second while a reply is written: fold them once per frame or so.
        guard flush == nil else { return }
        flush = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 50_000_000)
            self?.applyPending()
        }
    }

    /// Folds what has streamed in since the last batch. Internal so tests can run a batch now.
    func applyPending() {
        flush = nil
        let batch = pending
        pending = []
        guard !batch.isEmpty else { return }
        let next = Timeline.appendingStreamed(events, batch, atMs: Date().epochMs)
        events = next.events
        if let newest = batch.compactMap(\.seq).max() {
            newestSavedSeq = max(newestSavedSeq ?? 0, newest)
        }
        if sending != nil, batch.contains(where: {
            if case .messageChunk("user", _, _) = $0.event { return true }
            return false
        }) {
            sending = nil
        }
        rebuild(appended: next.appended)
    }

    private func adoptSaved(_ saved: [SavedEvent]) {
        guard !saved.isEmpty else {
            if !loaded { rebuild() }
            return
        }
        let next = Timeline.mergingSaved(events, saved.map(TimedEvent.init))
        events = next.events
        rebuild(appended: next.appended)
    }

    func summaryChanged(_ next: ThreadSummary?) {
        if next != summary { summary = next }
    }

    func approvalsChanged(_ rows: [ApprovalRow]) {
        guard rows != approvals else { return }
        approvals = rows
        // The folder folded cards against the old rows: whatever folds next starts again, even
        // before the thread has loaded, when streamed events are folding onto it.
        folded = nil
        if loaded { rebuild() }
    }

    /// Folds the conversation again. `appended` says `events` only gained rows at its end since
    /// the last fold, which then picks up where it was.
    private func rebuild(appended: Bool = false) {
        let conversation = events.last?.conversation
        if appended, let folded, folded.conversation == conversation, folded.events <= events.count {
            folder.append(events[folded.events...].lazy.filter { Timeline.shows($0, in: folded.conversation) })
        } else {
            folder = TimelineFolder(approvals: approvals)
            folder.append(Timeline.currentConversation(events))
        }
        folded = conversation.map { (events.count, $0) }
        let fold = folder.result()
        if fold.items != items { items = fold.items }
        if fold.currentTool != currentTool { currentTool = fold.currentTool }
    }

    // MARK: Sending

    func send(text: String, attachments: [PromptAttachment]) async throws {
        guard let api = client?.api else { throw RunnerError.unauthorized }
        sending = text
        do {
            try await api.sendPrompt(threadId: threadId, text: text, attachments: attachments)
            // Talking to a thread you put away brings it back.
            client?.unsnooze(threadId)
            // The message comes back on the stream; if the stream is down, read it.
            if client?.link != .connected { await catchUp() }
            Task { [weak self] in
                try? await Task.sleep(nanoseconds: 4_000_000_000)
                self?.sending = nil
            }
        } catch {
            sending = nil
            throw error
        }
    }
}

/// Resolves a media reference an agent wrote to bytes from the Mac's media folder, once per
/// source and worktree. Only the runner's own `/v1/media/` paths are ever loaded.
actor MediaResolver {
    struct Resolved: Sendable {
        var kind: MediaKind
        var name: String
        /// A path on the runner.
        var path: String
        /// The bytes of a small image the runner sent inline.
        var preview: Data?
    }

    /// How much image data is kept for images off screen, and how many resolutions.
    static let imageCostLimit = 32 << 20
    static let resolvedCountLimit = 500

    /// Reads under way, so two views asking at once share one.
    private var resolving: [String: Task<Resolved?, Never>] = [:]
    private var fetching: [String: Task<Data?, Never>] = [:]
    /// What came back, least recently used let go first.
    private let resolved = CostCache<String, Resolved>(countLimit: MediaResolver.resolvedCountLimit, costLimit: .max)
    private let images = CostCache<String, Data>(countLimit: 300, costLimit: MediaResolver.imageCostLimit)

    /// Counts clears. A read that began before one keeps nothing when it lands, since it may
    /// be from the Mac this phone was paired with before, at the same address.
    private var generation = 0
    private var memoryWarnings: NSObjectProtocol?

    /// What's held, for tests.
    var heldImageBytes: Int { images.totalCost }
    var heldResolutions: Int { resolved.count }

    init() {
        // Image bytes can be read again; memory the system asks for back can't wait.
        memoryWarnings = NotificationCenter.default.addObserver(
            forName: UIApplication.didReceiveMemoryWarningNotification, object: nil, queue: nil
        ) { [weak self] _ in
            Task { await self?.dropImages() }
        }
    }

    deinit {
        if let memoryWarnings { NotificationCenter.default.removeObserver(memoryWarnings) }
    }

    private func dropImages() {
        images.removeAll()
    }

    func clear() {
        generation += 1
        resolving = [:]
        fetching = [:]
        resolved.removeAll()
        images.removeAll()
    }

    func resolve(source: String, workdir: String?, api: RunnerAPI) async -> Resolved? {
        let key = "\(api.endpoint.host)\u{0}\(workdir ?? "")\u{0}\(source)"
        if let known = resolved.value(for: key) { return known }
        if let task = resolving[key] { return await task.value }
        let task = Task<Resolved?, Never> {
            guard let media = try? await api.resolveMedia(source: source, workdir: workdir),
                  media.url.hasPrefix("/v1/media/")
            else { return nil }
            return Resolved(
                kind: media.kind, name: media.name, path: media.url,
                preview: media.previewUrl.flatMap(Self.dataURL)
            )
        }
        resolving[key] = task
        let started = generation
        let value = await task.value
        guard generation == started else { return value }
        resolving[key] = nil
        // Not showable yet isn't never: it's asked again next time.
        if let value { resolved.set(value, for: key) }
        return value
    }

    func imageData(_ media: Resolved, api: RunnerAPI) async -> Data? {
        if let preview = media.preview { return preview }
        return await fetch(path: media.path, api: api)
    }

    /// The bytes of a file the runner names directly, such as a repo's thumbnail, fetched once
    /// per runner. A thumbnail's name changes with every pick, so a kept copy is never stale.
    func fileData(name: String, api: RunnerAPI) async -> Data? {
        guard !name.isEmpty, !name.hasPrefix("."), !name.contains("/") else { return nil }
        return await fetch(path: "/v1/media/\(RunnerAPI.segment(name))", api: api)
    }

    private func fetch(path: String, api: RunnerAPI) async -> Data? {
        let key = "\(api.endpoint.host)\u{0}\(path)"
        if let known = images.value(for: key) { return known }
        if let task = fetching[key] { return await task.value }
        let task = Task<Data?, Never> { try? await api.mediaData(path: path) }
        fetching[key] = task
        let started = generation
        let value = await task.value
        // After a clear, the entry here, if any, is a newer read's, and the bytes aren't kept.
        guard generation == started else { return value }
        fetching[key] = nil
        if let value { images.set(value, for: key, cost: value.count) }
        return value
    }

    /// The bytes of a `data:<mime>;base64,<…>` URL.
    static func dataURL(_ url: String) -> Data? {
        guard url.hasPrefix("data:"), let comma = url.firstIndex(of: ","),
              url[..<comma].hasSuffix(";base64")
        else { return nil }
        return Data(base64Encoded: String(url[url.index(after: comma)...]))
    }
}
