import Foundation
import Network
import Observation

/// The Mac this phone is paired with. Host, port and name live in app storage; the token is
/// in the Keychain.
struct Pairing: Equatable, Codable {
    var endpoint: Endpoint
    var macName: String
}

/// How an approval was settled, as far as this phone knows before the snapshot says.
enum Settlement: Equatable {
    case approved
    case denied
    /// The Mac answered it first; the snapshot says which way.
    case elsewhere
}

/// Something the Mac raised while the app is open. There are no push notifications yet:
/// this is the seam where one delivered by APNs would be handed in too (`present`).
struct Banner: Identifiable, Equatable {
    enum Tone: Equatable { case plain, good, bad }

    var id = UUID()
    var text: String
    var threadId: String?
    var tone: Tone = .plain
}

/// The one object that talks to the runner: it holds the pairing, keeps the snapshot current
/// from the WebSocket, reconnects on its own, and says which of the three connection states
/// the app is in. Views read it; nothing in it is a view.
@MainActor
@Observable
final class RunnerClient {
    private(set) var pairing: Pairing?
    private(set) var link: LinkState = .unpaired
    /// Nil until the first snapshot has been read.
    private(set) var home: HomeModel?
    private(set) var banners: [Banner] = []
    /// When the snapshot was last read, for the status screen.
    private(set) var lastSyncedAt: Date?
    /// Approvals answered here or found already answered, until the snapshot says so itself.
    private(set) var settled: [String: Settlement] = [:]

    /// When each thread was last open on this phone, in ms.
    private(set) var seenAtMs: [String: Double] = [:]
    /// When this phone first read the list: what a thread never opened here is unread since.
    private(set) var seenBaselineMs: Double = 0

    /// When each snoozed thread comes back, in ms.
    private(set) var snoozedUntilMs: [String: Double] = [:]

    /// Threads being deleted: gone from the list at once, until the snapshot drops them too
    /// or the Mac says no.
    private(set) var deleting: Set<String> = []
    /// A deletion the Mac says loses uncommitted work, waiting on the user to confirm it.
    var confirmingDeletion: ThreadDeletion?
    /// Why the last deletion didn't go through.
    var deletionFailure: String?

    @ObservationIgnored private let tokens: TokenStore
    /// The Keychain's token, read once: `api` is asked for on every request and image, and a
    /// Keychain read is a synchronous trip to `securityd`. Set wherever the pairing changes.
    @ObservationIgnored private var token: String?
    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private var sync = SnapshotSync()
    @ObservationIgnored private var backoff = Backoff()
    @ObservationIgnored private var loop: Task<Void, Never>?
    @ObservationIgnored private var socket: RunnerSocket?
    @ObservationIgnored private var stores: [String: ThreadStore] = [:]
    @ObservationIgnored private var watchers: [String: Int] = [:]
    /// Threads no screen shows, least recently closed first. Only the last few keep their
    /// history in memory; the rest read it again when opened.
    @ObservationIgnored private var closed: [String] = []
    static let closedStoresKept = 6
    /// Threads with a screen on the navigation stack, shown or pushed over. Set by the root
    /// view. Their stores are never emptied or dropped: a screen pushed over has closed its
    /// store, but holds it, and shows it again as it was when popped back to.
    @ObservationIgnored var threadsOnStack: Set<String> = [] {
        didSet { if threadsOnStack != oldValue { trimClosedStores() } }
    }
    @ObservationIgnored private var pathMonitor: NWPathMonitor?
    @ObservationIgnored private var lastPath: String?
    @ObservationIgnored let media = MediaResolver()

    private static let pairingKey = "pairing"
    private static let seenKey = "seenThreads"
    private static let seenBaselineKey = "seenBaseline"
    private static let snoozedKey = "snoozedThreads"

    init(tokens: TokenStore = KeychainTokenStore(), defaults: UserDefaults = .standard) {
        self.tokens = tokens
        self.defaults = defaults
        #if DEBUG
        Self.adoptDebugPairing(tokens: tokens, defaults: defaults)
        #endif
        if let data = defaults.data(forKey: Self.pairingKey),
           let saved = try? JSONDecoder().decode(Pairing.self, from: data),
           let token = tokens.read() {
            pairing = saved
            self.token = token
            link = .connecting
        }
        if let saved = defaults.dictionary(forKey: Self.seenKey) as? [String: Double] { seenAtMs = saved }
        seenBaselineMs = defaults.double(forKey: Self.seenBaselineKey)
        if let saved = defaults.dictionary(forKey: Self.snoozedKey) as? [String: Double] { snoozedUntilMs = saved }
    }

    #if DEBUG
    /// For the simulator, which can't scan: `CORMUX_DEBUG_PAIR=host:port:token[:name]` in the
    /// launch environment pairs without a code, and `none` unpairs. Debug builds only.
    private static func adoptDebugPairing(tokens: TokenStore, defaults: UserDefaults) {
        guard let value = ProcessInfo.processInfo.environment["CORMUX_DEBUG_PAIR"] else { return }
        if value == "none" {
            // Start as a phone that has never paired.
            tokens.delete()
            defaults.removeObject(forKey: pairingKey)
            return
        }
        let parts = value.split(separator: ":", maxSplits: 3).map(String.init)
        guard parts.count >= 3, let port = Int(parts[1]) else { return }
        let pairing = Pairing(
            endpoint: Endpoint(host: parts[0], port: port),
            macName: parts.count > 3 ? parts[3] : "Mac"
        )
        try? tokens.write(parts[2])
        if let data = try? JSONEncoder().encode(pairing) { defaults.set(data, forKey: pairingKey) }
    }
    #endif

    var api: RunnerAPI? {
        guard let pairing else { return nil }
        return RunnerAPI(endpoint: pairing.endpoint, token: token)
    }

    /// The API, or the error an unpaired phone gets for asking.
    private func pairedAPI() throws -> RunnerAPI {
        guard let api else { throw RunnerError.unauthorized }
        return api
    }

    var macName: String { pairing?.macName ?? "Your Mac" }

    // MARK: Pairing

    /// Trades the one-time code from the QR code for this phone's token.
    func pair(_ pairingLink: PairingLink, deviceName: String) async throws {
        let open = RunnerAPI(endpoint: pairingLink.endpoint, token: nil)
        let paired = try await open.pair(code: pairingLink.code, deviceName: deviceName)
        // The QR code names the Mac; the health route does too, if the code left it out.
        let health = try? await open.health()
        let name = pairingLink.macName ?? health?.name ?? "Mac"
        try tokens.write(paired.token)
        token = paired.token
        savePairing(Pairing(endpoint: pairingLink.endpoint, macName: name))
        resetState()
        link = .connecting
        start()
    }

    func unpair() {
        stop()
        tokens.delete()
        token = nil
        defaults.removeObject(forKey: Self.pairingKey)
        pairing = nil
        resetState()
        link = .unpaired
    }

    /// The port is the one thing about the Mac that can change under a paired phone.
    func setPort(_ port: Int) {
        guard var next = pairing, PairingLink.isPort(port), port != next.endpoint.port else { return }
        next.endpoint.port = port
        savePairing(next)
        reconnectNow()
    }

    private func savePairing(_ next: Pairing) {
        pairing = next
        if let data = try? JSONEncoder().encode(next) { defaults.set(data, forKey: Self.pairingKey) }
    }

    private func resetState() {
        home = nil
        seenAtMs = [:]
        seenBaselineMs = 0
        defaults.removeObject(forKey: Self.seenKey)
        defaults.removeObject(forKey: Self.seenBaselineKey)
        snoozedUntilMs = [:]
        defaults.removeObject(forKey: Self.snoozedKey)
        deleting = []
        confirmingDeletion = nil
        deletionFailure = nil
        settled = [:]
        sync = SnapshotSync()
        backoff.reset()
        for store in stores.values {
            store.reset()
            store.summaryChanged(nil)
        }
        Task { await media.clear() }
    }

    // MARK: The connection

    /// Starts connecting, and keeps a connection for as long as the phone is paired.
    func start() {
        guard pairing != nil, loop == nil else { return }
        if link == .unpaired { link = .connecting }
        watchNetwork()
        startLoop()
    }

    private func startLoop() {
        loop = Task { [weak self] in await self?.run() }
    }

    /// Ends the loop and the socket it holds.
    private func dropConnection() {
        loop?.cancel()
        loop = nil
        socket?.close()
        socket = nil
    }

    func stop() {
        dropConnection()
        pathMonitor?.cancel()
        pathMonitor = nil
        lastPath = nil
    }

    /// Drops whatever wait is under way and tries now: the app came forward, the network
    /// changed, or the user asked.
    func reconnectNow() {
        guard pairing != nil else { return }
        dropConnection()
        backoff.reset()
        if link != .connected { link = link == .notPaired ? .notPaired : .connecting }
        startLoop()
    }

    /// The app is in front again. A connection that still answers is kept; anything else is retried.
    func cameToForeground() {
        guard pairing != nil else { return }
        guard link == .connected, let socket else {
            reconnectNow()
            return
        }
        Task { [weak self] in
            if await socket.isAlive() {
                self?.refresh()
            } else if self?.socket === socket {
                self?.reconnectNow()
            }
        }
    }

    private func watchNetwork() {
        guard pathMonitor == nil else { return }
        let monitor = NWPathMonitor()
        monitor.pathUpdateHandler = { [weak self] path in
            let signature = "\(path.status)|" + path.availableInterfaces.map(\.name).joined(separator: ",")
            Task { @MainActor [weak self] in
                guard let self else { return }
                let previous = self.lastPath
                self.lastPath = signature
                // The first report is the network as it is, not a change.
                guard previous != nil, previous != signature, path.status == .satisfied else { return }
                self.cameToForeground()
            }
        }
        monitor.start(queue: DispatchQueue(label: "cormux.network"))
        pathMonitor = monitor
    }

    private func run() async {
        while !Task.isCancelled, let api {
            let failure: Error
            do {
                try await connect(api)
                failure = RunnerError.unreachable("The connection closed.")
            } catch {
                failure = error
            }
            if Task.isCancelled { return }
            socket = nil
            let state = await LinkDiagnosis.after(
                failure: failure,
                health: { try await api.health() },
                authorised: { _ = try await api.models(engine: nil) }
            )
            if Task.isCancelled { return }
            link = state
            // A phone that has been removed stays removed until it pairs again; asking over
            // and over would only fill the Mac's log.
            if state == .notPaired { return }
            let wait = backoff.next()
            try? await Task.sleep(nanoseconds: UInt64(wait * 1_000_000_000))
        }
    }

    /// One connection, from handshake to close. Returns when it closes cleanly, throws otherwise.
    private func connect(_ api: RunnerAPI) async throws {
        let socket = RunnerSocket(request: try api.socketRequest())
        self.socket = socket
        sync.connectionOpened()
        for try await message in socket.messages() {
            if Task.isCancelled { return }
            handle(message, on: socket)
        }
    }

    private func handle(_ message: ServerMessage, on socket: RunnerSocket) {
        switch message {
        case .hello(let version):
            link = .connected
            backoff.reset()
            // Subscribe first, then read what was missed: the order that leaves no gap.
            for (threadId, count) in watchers where count > 0 {
                socket.subscribe(threadId: threadId)
                stores[threadId]?.connectionRestored()
            }
            perform(sync.hello(version: version))
        case .stateChanged(let version):
            perform(sync.stateChanged(version: version))
        case .resync:
            perform(sync.resync())
        case .notification(let payload):
            present(Banner(text: payload.body, threadId: payload.threadId))
        case .toast(let payload):
            let tone: Banner.Tone = payload.tone == "bad" ? .bad : payload.tone == "ok" ? .good : .plain
            present(Banner(text: payload.text, threadId: payload.threadId, tone: tone))
        case .threadEvent(let threadId, let event):
            stores[threadId]?.receive(event)
        case .error, .unknown:
            break
        }
    }

    // MARK: The snapshot

    /// Asks for a fresh snapshot now.
    func refresh() {
        perform(sync.refresh())
    }

    private func perform(_ action: SnapshotSync.Action) {
        guard action == .fetch, let api else { return }
        Task { [weak self] in
            do {
                // Read and worked out off the main actor: the snapshot is large and the window's.
                let model = try await Self.readHome(api)
                guard let self, self.api?.endpoint == api.endpoint else { return }
                self.adopt(model)
                self.perform(self.sync.fetched(version: model.version))
            } catch {
                guard let self else { return }
                self.sync.fetchFailed()
                if case RunnerError.unauthorized = error {
                    self.link = .notPaired
                    self.stop()
                } else if self.api?.endpoint == api.endpoint {
                    // A socket that is up says nothing if the snapshot can't be read. Drop it,
                    // so the loop works out what is wrong and tries again.
                    self.socket?.close()
                }
            }
        }
    }

    nonisolated private static func readHome(_ api: RunnerAPI) async throws -> HomeModel {
        HomeModel(snapshot: try await api.snapshot())
    }

    /// Takes a snapshot read. Internal so tests can hand one in.
    func adopt(_ model: HomeModel) {
        lastSyncedAt = Date()
        // What the snapshot now says for itself needs no local note.
        for (id, _) in settled {
            let row = model.approvalsByThread.values.joined().first { $0.id == id }
            if row == nil || row?.status != .pending { settled[id] = nil }
        }
        guard model != home else { return }
        home = model
        if seenBaselineMs == 0 {
            seenBaselineMs = Date().epochMs
            defaults.set(seenBaselineMs, forKey: Self.seenBaselineKey)
        }
        // Threads that are gone take their record with them.
        let live = Set(model.all.map(\.id))
        if seenAtMs.keys.contains(where: { !live.contains($0) }) {
            seenAtMs = seenAtMs.filter { live.contains($0.key) }
            defaults.set(seenAtMs, forKey: Self.seenKey)
        }
        // So do snoozes, and ones that have run out.
        let now = Date().epochMs
        let kept = snoozedUntilMs.filter { live.contains($0.key) && $0.value > now }
        if kept.count != snoozedUntilMs.count { saveSnoozes(kept) }
        // A deletion is done once the Mac's snapshot no longer has the thread.
        if deleting.contains(where: { !live.contains($0) }) {
            deleting = deleting.filter { live.contains($0) }
        }
        // A thread that's gone takes its history with it, unless a screen shows it or is on the
        // stack: its workspace can come back (the Mac restarting, a teardown that didn't finish).
        for threadId in stores.keys
        where !live.contains(threadId) && watchers[threadId] == nil && !threadsOnStack.contains(threadId) {
            stores[threadId] = nil
        }
        closed.removeAll { stores[$0] == nil }
        let summaries = Dictionary(keepingFirst: model.all.map { ($0.id, $0) })
        for (threadId, store) in stores {
            store.summaryChanged(summaries[threadId])
            store.approvalsChanged(model.approvalsByThread[threadId] ?? [])
        }
    }

    /// Lets go of the history of threads closed longest ago that no screen on the stack holds.
    /// The store itself is kept, empty, and reads the thread again when it next opens.
    private func trimClosedStores() {
        var evictable = closed.filter { !threadsOnStack.contains($0) && watchers[$0] == nil }
        while evictable.count > Self.closedStoresKept {
            let threadId = evictable.removeFirst()
            closed.removeAll { $0 == threadId }
            stores[threadId]?.reset()
        }
    }

    /// How many threads' histories are held, for tests.
    var heldHistories: Int { stores.values.filter { !$0.events.isEmpty }.count }

    // MARK: Threads

    /// The thread's loaded history, shared by everything showing it.
    func store(for threadId: String) -> ThreadStore {
        if let store = stores[threadId] { return store }
        let store = ThreadStore(threadId: threadId, client: self)
        store.summaryChanged(home?.thread(threadId))
        store.approvalsChanged(home?.approvalsByThread[threadId] ?? [])
        stores[threadId] = store
        return store
    }

    /// Follows a thread on the WebSocket until `unwatch`. Subscribing comes before any read of
    /// its events, so nothing falls between the two.
    func watch(_ threadId: String) {
        closed.removeAll { $0 == threadId }
        watchers[threadId, default: 0] += 1
        if watchers[threadId] == 1 { socket?.subscribe(threadId: threadId) }
    }

    func unwatch(_ threadId: String) {
        guard let count = watchers[threadId] else { return }
        if count <= 1 {
            watchers[threadId] = nil
            socket?.unsubscribe(threadId: threadId)
            closed.append(threadId)
            trimClosedStores()
        } else {
            watchers[threadId] = count - 1
        }
    }

    /// The thread is open on this phone, or just was: what it holds so far has been read.
    func markSeen(_ threadId: String) {
        let now = Date().epochMs
        seenAtMs[threadId] = max(now, home?.thread(threadId)?.lastActivityMs ?? 0)
        defaults.set(seenAtMs, forKey: Self.seenKey)
    }

    /// Puts the thread away for `Snooze.durationMs`.
    func snooze(_ threadId: String) {
        var next = snoozedUntilMs
        next[threadId] = Date().epochMs + Snooze.durationMs
        saveSnoozes(next)
    }

    /// Brings a snoozed thread back now. Sending it a message does too.
    func unsnooze(_ threadId: String) {
        guard snoozedUntilMs[threadId] != nil else { return }
        var next = snoozedUntilMs
        next[threadId] = nil
        saveSnoozes(next)
    }

    private func saveSnoozes(_ next: [String: Double]) {
        snoozedUntilMs = next
        defaults.set(next, forKey: Self.snoozedKey)
    }

    func isUnread(_ thread: ThreadSummary) -> Bool {
        thread.isUnread(seenAtMs: seenAtMs[thread.id], baselineMs: seenBaselineMs)
    }

    /// The name of the model the thread is on, as the Mac's picker shows it.
    func modelName(threadId: String) async -> String? {
        guard let api, let models = try? await api.threadModels(threadId: threadId),
              let current = models.current
        else { return nil }
        return models.options.first { $0.id == current }?.label ?? current
    }

    func createThread(_ input: CreateWorkspaceInput) async throws -> CreatedThread {
        let api = try pairedAPI()
        let created = try await api.createThread(input)
        refresh()
        return created
    }

    func stop(threadId: String) async throws {
        let api = try pairedAPI()
        try await api.stop(threadId: threadId)
    }

    func deletePreview(threadId: String) async throws -> TeardownPreview {
        let api = try pairedAPI()
        return try await api.teardownPreview(threadId: threadId)
    }

    /// Deletes the thread without waiting on the Mac: it leaves the list now, and comes back
    /// only if the Mac says no, or says it has uncommitted work and the user should confirm.
    func requestDelete(_ thread: ThreadSummary) {
        deleting.insert(thread.id)
        Task {
            do {
                let preview = try await deletePreview(threadId: thread.id)
                let deletion = ThreadDeletion(thread: thread, preview: preview)
                // Only uncommitted work is lost for good; anything else goes without asking.
                if deletion.asksFirst {
                    deleting.remove(thread.id)
                    confirmingDeletion = deletion
                } else {
                    await teardown(deletion)
                }
            } catch {
                deletionFailed(thread.id, error)
            }
        }
    }

    /// Deletes a thread the user confirmed after being told what it loses.
    func confirmDelete(_ deletion: ThreadDeletion) {
        deleting.insert(deletion.thread.id)
        Task { await teardown(deletion) }
    }

    /// Deletes the thread on the Mac, branch and all if the Mac's preview said so.
    private func teardown(_ deletion: ThreadDeletion) async {
        do {
            let api = try pairedAPI()
            try await api.teardown(
                threadId: deletion.thread.id,
                deleteBranch: deletion.preview.deleteBranchDefault
            )
            refresh()
        } catch {
            deletionFailed(deletion.thread.id, error)
        }
    }

    private func deletionFailed(_ threadId: String, _ error: Error) {
        deleting.remove(threadId)
        deletionFailure = error.localizedDescription
    }

    func setDeleteWhenMerged(threadId: String, on: Bool) async throws {
        let api = try pairedAPI()
        try await api.setDeleteWhenMerged(threadId: threadId, on: on)
        refresh()
    }

    // MARK: Approvals and questions

    /// How an answer came out. One the Mac got first is not a failure: the card is settled.
    enum AnswerOutcome: Equatable {
        case sent
        case alreadySettled
    }

    func approve(_ id: String) async throws -> AnswerOutcome {
        try await answer(id, as: .approved) { try await $0.resolveApproval(id: id, approved: true, denyReason: nil) }
    }

    func deny(_ id: String, reason: String?) async throws -> AnswerOutcome {
        let reason = reason?.trimmingCharacters(in: .whitespacesAndNewlines)
        return try await answer(id, as: .denied) {
            try await $0.resolveApproval(id: id, approved: false, denyReason: (reason?.isEmpty ?? true) ? nil : reason)
        }
    }

    func answerQuestion(_ id: String, answers: [String: String]) async throws -> AnswerOutcome {
        try await answer(id, as: .approved) { try await $0.answerQuestion(id: id, answers: answers) }
    }

    private func answer(
        _ id: String,
        as state: Settlement,
        send: (RunnerAPI) async throws -> Void
    ) async throws -> AnswerOutcome {
        let api = try pairedAPI()
        do {
            try await send(api)
            settled[id] = state
            refresh()
            return .sent
        } catch RunnerError.rejected(_, let kind, _) where kind == "Approval" {
            // "approval already decided", or the agent stopped waiting: the Mac got there
            // first. The snapshot says how it was answered.
            settled[id] = .elsewhere
            refresh()
            return .alreadySettled
        }
    }

    // MARK: Banners

    /// Shows something the Mac raised. An APNs handler would call this with the same payload.
    func present(_ banner: Banner) {
        guard !banner.text.isEmpty, Prefs.flag(Prefs.showBanners, default: true) else { return }
        banners.append(banner)
        if banners.count > 3 { banners.removeFirst(banners.count - 3) }
        let id = banner.id
        Task { [weak self] in
            try? await Task.sleep(nanoseconds: 6_000_000_000)
            self?.dismiss(id)
        }
    }

    func dismiss(_ id: UUID) {
        banners.removeAll { $0.id == id }
    }
}
