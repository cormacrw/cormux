import SwiftUI

struct ThreadScreen: View {
    let threadId: String
    @Environment(RunnerClient.self) private var client
    @Environment(Router.self) private var router
    @Environment(\.theme) private var theme
    @State private var actionsOpen = false
    @State private var model: String?

    /// Read from the thread's store, not `client.home`: the snapshot changes with activity in
    /// every thread, and reading it would draw this conversation again each time.
    private var summary: ThreadSummary? { client.store(for: threadId).summary }

    var body: some View {
        let store = client.store(for: threadId)
        ConversationView(store: store, summary: summary)
            .background(theme.page.ignoresSafeArea())
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .principal) {
                    VStack(spacing: 0) {
                        Text(summary?.title ?? "Thread")
                            .font(.headline)
                            .lineLimit(1)
                        if let summary {
                            HStack(spacing: 4) {
                                RepoBadge(name: summary.repoName, thumbnail: summary.repoThumbnail, size: 12)
                                Text(
                                    ([summary.repoName, EngineName.display(summary.engine)] + (model.map { [$0] } ?? []))
                                        .joined(separator: " · ")
                                )
                            }
                                .font(.caption)
                                .foregroundStyle(theme.secondary)
                                .lineLimit(1)
                        }
                    }
                    .accessibilityElement(children: .combine)
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        actionsOpen = true
                    } label: {
                        Label("Thread actions", systemImage: "ellipsis")
                    }
                    .disabled(summary == nil)
                }
            }
            .toolbar(.hidden, for: .bottomBar)
            .sheet(isPresented: $actionsOpen) {
                if let summary {
                    ThreadActionsSheet(thread: summary) {
                        actionsOpen = false
                        router.path.removeAll { $0 == .thread(threadId) }
                    }
                }
            }
            .task(id: threadId) {
                client.markSeen(threadId)
                await store.open()
            }
            .task(id: threadId) {
                model = await client.modelName(threadId: threadId)
            }
            .onDisappear {
                // What arrived while it was open has been read too.
                client.markSeen(threadId)
                store.close()
            }
    }
}

private struct ConversationView: View {
    let store: ThreadStore
    let summary: ThreadSummary?
    @Environment(RunnerClient.self) private var client
    @Environment(Router.self) private var router
    @Environment(\.theme) private var theme

    /// The agent is at work, and not stopped on something it asked.
    private var working: Bool { (summary?.status.isWorking ?? false) && summary?.need == nil }

    private static let bottom = "bottom"
    /// The thread is being put at its end, and then has been. Until it has, the top of what's
    /// loaded is on screen only because nothing is laid out yet, and no earlier page is read.
    @State private var placing = false
    @State private var placed = false
    @State private var endTick = 0

    /// Goes to the end of the conversation. From iOS 18 the scroll view is asked for its edge,
    /// which is right even while rows below are still unmeasured; before that, for the marker.
    private func toEnd(_ proxy: ScrollViewProxy, animated: Bool = true) {
        if #available(iOS 18.0, *) {
            endTick += 1
        } else if animated {
            withAnimation { proxy.scrollTo(Self.bottom, anchor: .bottom) }
        } else {
            proxy.scrollTo(Self.bottom, anchor: .bottom)
        }
    }

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                // Not lazy: a lazy stack guesses the height of rows it hasn't laid out, and on
                // iOS 26 holding the bottom edge through a size change (the keyboard, the field
                // growing a line, the first page landing) then lands past the end, leaving the
                // screen blank. A page is at most `ThreadStore.page` events, folded into rows.
                VStack(alignment: .leading, spacing: 14) {
                    if store.hasOlder {
                        ProgressView()
                            .frame(maxWidth: .infinity)
                            // Named for the page above it, so each page gets a marker of its own
                            // to appear; one marker kept across pages only ever appears once.
                            .id("older-\(store.items.first?.id ?? "")")
                            .onAppear { reachedTop(proxy) }
                    }
                    let progress = Timeline.progressReplyIds(store.items)
                    ForEach(store.items) { item in
                        TimelineRow(
                            item: item,
                            streaming: working && item.id == store.items.last?.id,
                            progress: progress.contains(item.id),
                            workdir: summary?.worktreePath
                        )
                        .id(item.id)
                    }
                    if let sending = store.sending, !sentIsShown(sending) {
                        UserBubble(text: sending).opacity(0.6)
                    }
                    if working {
                        HStack(spacing: 10) {
                            ProgressView()
                            Text(store.currentTool ?? summary?.stateText ?? "Working")
                                .font(.subheadline)
                                .foregroundStyle(theme.secondary)
                                .lineLimit(1)
                        }
                        .accessibilityElement(children: .combine)
                    }
                    Color.clear.frame(height: 1).id(Self.bottom)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
            }
            .conversationAnchors()
            .scrollsToEnd(on: endTick)
            .loadsOlderNearTop(enabled: placed && store.hasOlder, loading: store.loadingOlder) { loadOlder(proxy) }
            .scrollDismissesKeyboard(.interactively)
            .overlay { emptyState }
            // The keyboard takes half the screen; keep the end of the conversation above it.
            .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardDidShowNotification)) { _ in
                toEnd(proxy)
            }
            // The anchors above don't always hold when the first page lands after the view is
            // laid out, so a thread is put at its end once, by hand.
            .onChange(of: store.items.isEmpty, initial: true) { _, empty in
                guard !empty, !placing else { return }
                placing = true
                Task { @MainActor in
                    // Rows are laid out as they come on screen, so the first jump lands on a
                    // guess; the later ones land on the real end.
                    for pause in [50, 250, 600] {
                        try? await Task.sleep(nanoseconds: UInt64(pause) * 1_000_000)
                        toEnd(proxy, animated: false)
                    }
                    // Only now is the top of what's loaded somewhere the reader scrolled to.
                    try? await Task.sleep(nanoseconds: 300_000_000)
                    placed = true
                }
            }
            .onChange(of: store.sending) { _, sending in
                guard sending != nil else { return }
                Task { @MainActor in
                    try? await Task.sleep(nanoseconds: 80_000_000)
                    toEnd(proxy)
                }
            }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                VStack(spacing: 0) {
                    // A failed first read already says why, above.
                    if store.loaded || store.loadError == nil { ConnectionNotice() }
                    Composer(store: store, summary: summary) {
                        toEnd(proxy)
                    }
                }
                .background(alignment: .bottom) { composerFade }
            }
        }
    }

    /// Quietens the conversation as it passes behind the composer: it fades into the page from
    /// a little above the field, so the glass has something calm under it.
    private var composerFade: some View {
        let page = theme.pageEnd
        return LinearGradient(
            stops: [
                .init(color: page.opacity(0), location: 0),
                .init(color: page.opacity(0.8), location: 0.4),
                .init(color: page, location: 1),
            ],
            startPoint: .top,
            endPoint: .bottom
        )
        .padding(.top, -36)
        .ignoresSafeArea(edges: .bottom)
        .allowsHitTesting(false)
    }

    private func sentIsShown(_ text: String) -> Bool {
        if case .user(let last)? = store.items.last(where: {
            if case .user = $0.kind { return true }
            return false
        })?.kind {
            return last.hasPrefix(text)
        }
        return false
    }

    @ViewBuilder
    private var emptyState: some View {
        if !store.loaded {
            if let error = store.loadError {
                ErrorStateView(
                    failure: .thread(error),
                    retry: { await store.loadNewest() },
                    secondary: error as? RunnerError == .unauthorized
                        ? ("Open Settings", { router.path.append(.settings) })
                        : nil
                )
                .background(theme.page.ignoresSafeArea())
            } else {
                ConversationSkeleton()
            }
        } else if store.items.isEmpty, store.sending == nil, !working {
            ContentUnavailableView(
                "Nothing here yet",
                systemImage: "bubble.left.and.text.bubble.right",
                description: Text("Send a message to start.")
            )
        }
    }

    /// The marker above the oldest row came on screen. From iOS 18 the scroll view says when
    /// the reader nears the top, which doesn't wait for the marker.
    private func reachedTop(_ proxy: ScrollViewProxy) {
        if #available(iOS 18.0, *) { return }
        guard placed else { return }
        loadOlder(proxy)
    }

    /// Reads a page back and keeps the reader where they were. From iOS 18 the scroll view
    /// holds its distance from the end as rows arrive above; before that, the row that was on
    /// top is put back there.
    private func loadOlder(_ proxy: ScrollViewProxy) {
        guard !store.loadingOlder else { return }
        let top = store.items.first?.id
        Task {
            await store.loadOlder()
            if #available(iOS 18.0, *) { return }
            if let top { proxy.scrollTo(top, anchor: .top) }
        }
    }
}

private struct TimelineRow: View {
    let item: TimelineItem
    let streaming: Bool
    /// A reply the agent wrote on its way to the answer, drawn quieter than the answer.
    var progress = false
    let workdir: String?
    @Environment(\.theme) private var theme

    var body: some View {
        switch item.kind {
        case .user(let text):
            UserBubble(text: text, media: item.media)
        case .reply(let text):
            ReplyView(text: text, streaming: streaming, workdir: workdir, progress: progress)
        case .thought(let text):
            Expandable {
                Text(text)
                    .font(.subheadline)
                    .foregroundStyle(theme.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.top, 4)
            } label: {
                Label("Thinking", systemImage: "brain")
                    .font(.subheadline)
                    .foregroundStyle(theme.secondary)
            }
        case .toolRun(let steps):
            ToolRunRow(steps: steps, active: streaming)
        case .worked(let startedAtMs):
            Text(StepText.workedFor(startMs: startedAtMs, endMs: item.atMs))
                .font(.footnote)
                .foregroundStyle(theme.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
        case .plan(let steps):
            PlanCard(steps: steps)
        case .approval(let approval):
            ApprovalCard(item: approval)
        case .event(let title, let detail):
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Image(systemName: "circle.fill")
                    .font(.system(size: 5))
                    .foregroundStyle(theme.secondary)
                    .accessibilityHidden(true)
                Text(detail.map { "\(title) · \($0)" } ?? title)
                    .font(.footnote)
                    .foregroundStyle(theme.secondary)
            }
        case .reports(let reports):
            ForEach(reports, id: \.threadId) { report in
                VStack(alignment: .leading, spacing: 6) {
                    Label("Report from \(report.title)", systemImage: "arrow.turn.down.right")
                        .font(.subheadline.weight(.semibold))
                    ReplyView(text: report.body, workdir: workdir)
                }
                .padding(14)
                .background(theme.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
            }
        }
    }
}

struct UserBubble: View {
    let text: String
    var media: [MessageMedia] = []
    @Environment(\.theme) private var theme

    private var shown: String { Timeline.textBesideMedia(text, media: media) }

    var body: some View {
        VStack(alignment: .trailing, spacing: 6) {
            if !media.isEmpty {
                MessageMediaTiles(media: media)
            }
            if !shown.isEmpty {
                Text(shown)
                    .textSelection(.enabled)
                    .foregroundStyle(theme.onFill)
                    .padding(.horizontal, 15)
                    .padding(.vertical, 10)
                    .background(theme.fill, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
                    .frame(maxWidth: 320, alignment: .trailing)
                    .accessibilityLabel("You said: \(shown)")
            }
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
    }
}

/// A run of tool calls, collapsed to one line: `Read 9 files, ran 3 searches`.
private struct ToolRunRow: View {
    let steps: [RunStep]
    let active: Bool
    @Environment(\.theme) private var theme

    private var failed: Bool { steps.contains { $0.status == .failed } }

    var body: some View {
        Expandable {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(steps) { step in
                    StepLine(step: step, depth: 0)
                }
            }
            .padding(.top, 8)
        } label: {
            HStack(spacing: 10) {
                if active {
                    ProgressView().controlSize(.small)
                } else {
                    Image(systemName: failed ? "exclamationmark.circle" : "checkmark")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(failed ? Color.orange : Color.green)
                }
                Text(StepText.runSummary(steps))
                    .font(.subheadline)
                    .foregroundStyle(theme.secondary)
                    .multilineTextAlignment(.leading)
            }
        }
    }
}

/// A line that opens to show more when tapped, with no chevron to say so.
private struct Expandable<Label: View, Content: View>: View {
    @ViewBuilder var content: () -> Content
    @ViewBuilder var label: () -> Label
    @State private var open = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button {
                withAnimation(.snappy) { open.toggle() }
            } label: {
                label()
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityValue(open ? "Expanded" : "Collapsed")
            .accessibilityHint(open ? "Collapses" : "Expands")
            if open { content() }
        }
    }
}

private struct StepLine: View {
    let step: RunStep
    let depth: Int
    @Environment(\.theme) private var theme

    var body: some View {
        let text = StepText.of(step)
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text(text.title)
                    .font(.footnote.weight(.medium))
                if let detail = text.detail {
                    Text(detail)
                        .font(.footnote.monospaced())
                        .foregroundStyle(theme.secondary)
                        .lineLimit(2)
                }
                if step.status == .failed {
                    Image(systemName: "xmark.circle.fill")
                        .font(.caption)
                        .foregroundStyle(.red)
                        .accessibilityLabel("Failed")
                }
            }
            if depth < 2 {
                ForEach(step.children) { child in
                    StepLine(step: child, depth: depth + 1)
                }
            }
        }
        .padding(.leading, CGFloat(depth) * 14 + (depth == 0 ? 0 : 4))
    }
}

private struct PlanCard: View {
    let steps: [PlanStep]
    @Environment(\.theme) private var theme

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Plan").font(.subheadline.weight(.semibold))
            ForEach(Array(steps.enumerated()), id: \.offset) { _, step in
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Image(systemName: symbol(step.status))
                        .foregroundStyle(step.status == "completed" ? Color.green : theme.secondary)
                        .font(.footnote)
                    Text(step.content)
                        .font(.subheadline)
                        .strikethrough(step.status == "completed", color: theme.secondary)
                        .foregroundStyle(step.status == "completed" ? theme.secondary : Color.primary)
                }
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(theme.code, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
    }

    private func symbol(_ status: String) -> String {
        switch status {
        case "completed": return "checkmark.circle.fill"
        case "inProgress", "in_progress": return "circle.dotted"
        default: return "circle"
        }
    }
}

/// What the design's thread sheet shows that the runner can do: the thread's facts, copying
/// its branch, stopping the agent, and deleting the thread.
struct ThreadActionsSheet: View {
    let thread: ThreadSummary
    var onDeleted: () -> Void
    @Environment(RunnerClient.self) private var client
    @Environment(\.dismiss) private var dismiss
    @Environment(\.theme) private var theme
    @State private var copied = false
    @State private var failure: String?
    /// What the toggle shows until the Mac's next snapshot says.
    @State private var deleteWhenMerged: Bool?

    private func setDeleteWhenMerged(_ on: Bool) {
        deleteWhenMerged = on
        Task {
            do {
                try await client.setDeleteWhenMerged(threadId: thread.id, on: on)
            } catch {
                deleteWhenMerged = nil
                failure = error.localizedDescription
            }
        }
    }

    /// Room for Delete once merged and its note without pushing Delete thread out of sight, and
    /// for the references, which can run long, to scroll on up.
    private var detents: Set<PresentationDetent> {
        let referenceCount = thread.references.count + (thread.pr?.url == nil ? 0 : 1)
        switch (thread.canDeleteWhenMerged, referenceCount) {
        case (false, 0): return [.medium]
        case (true, 0), (false, 1): return [.fraction(0.72), .large]
        default: return [.large]
        }
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    LabeledContent("Agent", value: EngineName.display(thread.engine))
                    LabeledContent("Repo") {
                        HStack(spacing: 6) {
                            RepoBadge(name: thread.repoName, thumbnail: thread.repoThumbnail, size: 18)
                            Text(thread.repoName)
                        }
                    }
                    LabeledContent("Branch") {
                        Text(thread.branch).font(.subheadline.monospaced())
                    }
                }
                if thread.pr?.url != nil || !thread.references.isEmpty {
                    Section("References") {
                        if let pr = thread.pr, let url = pr.url {
                            ReferenceRow(url: url, name: "PR #\(pr.number)", source: thread.repoName) {
                                PrMark(pr: pr, size: 18)
                            }
                        }
                        ForEach(thread.references) { reference in
                            ReferenceRow(url: reference.url, name: reference.name, source: reference.source) {
                                if let symbol = reference.kind.symbol {
                                    Image(systemName: symbol)
                                        .resizable()
                                        .scaledToFit()
                                        .frame(width: 18, height: 18)
                                        .foregroundStyle(theme.secondary)
                                } else {
                                    PrOutline(size: 18)
                                }
                            }
                        }
                    }
                }
                Section {
                    Button {
                        UIPasteboard.general.string = thread.branch
                        copied = true
                    } label: {
                        Label(copied ? "Copied" : "Copy branch name", systemImage: copied ? "checkmark" : "doc.on.doc")
                    }
                    if thread.status.isWorking {
                        Button {
                            Task {
                                do {
                                    try await client.stop(threadId: thread.id)
                                    dismiss()
                                } catch {
                                    failure = error.localizedDescription
                                }
                            }
                        } label: {
                            Label("Stop the agent", systemImage: "stop.fill")
                        }
                    }
                } footer: {
                    if let failure { Text(failure).foregroundStyle(.red) }
                }
                if thread.canDeleteWhenMerged {
                    Section {
                        Toggle(isOn: Binding(
                            get: { deleteWhenMerged ?? thread.deleteWhenMerged },
                            set: { on in setDeleteWhenMerged(on) }
                        )) {
                            Label("Delete once merged", systemImage: "arrow.triangle.merge")
                        }
                        .tint(theme.fill)
                    } footer: {
                        Text("Deletes the worktree and branch once the PR merges, unless there are uncommitted changes.")
                    }
                }
                Section {
                    Button(role: .destructive) {
                        client.requestDelete(thread)
                        onDeleted()
                    } label: {
                        Label("Delete thread", systemImage: "trash")
                            .foregroundStyle(.red)
                    }
                }
            }
            .tint(.primary)
            .navigationTitle("Thread")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Close", systemImage: "xmark") { dismiss() }
                }
            }
        }
        .presentationDetents(detents)
        .presentationBackground(theme.backgroundTop)
    }
}

/// One link in the thread sheet's References: tap opens it, in its own app when it has one, and
/// a long press copies or shares it.
private struct ReferenceRow<Icon: View>: View {
    let url: URL
    let name: String
    let source: String
    @ViewBuilder var icon: Icon
    @Environment(\.theme) private var theme

    var body: some View {
        Button {
            AppLink.open(url)
        } label: {
            Label {
                VStack(alignment: .leading, spacing: 2) {
                    Text(name).lineLimit(2)
                    Text(source)
                        .font(.caption)
                        .foregroundStyle(theme.secondary)
                        .lineLimit(1)
                }
            } icon: {
                icon
            }
        }
        .contextMenu {
            Button("Copy link", systemImage: "doc.on.doc") { UIPasteboard.general.url = url }
            ShareLink(item: url)
        }
        .accessibilityHint(source)
    }
}

extension ThreadReference.Kind {
    /// The SF Symbol nearest the Lucide icon the Mac's References card draws; nil for a pull
    /// request, which draws Lucide's own.
    var symbol: String? {
        switch self {
        case .pullRequest: return nil
        case .issue: return "smallcircle.filled.circle"
        case .ticket: return "ticket"
        case .doc: return "doc.text"
        case .link: return "link"
        }
    }
}
