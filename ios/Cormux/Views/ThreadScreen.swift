import SwiftUI

struct ThreadScreen: View {
    let threadId: String
    @Environment(RunnerClient.self) private var client
    @Environment(\.theme) private var theme
    @State private var actionsOpen = false

    private var summary: ThreadSummary? { client.home?.thread(threadId) }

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
                            Text("\(summary.repoName), \(EngineName.display(summary.engine))")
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
                if let summary { ThreadActionsSheet(thread: summary) }
            }
            .task(id: threadId) {
                await store.open()
            }
            .onDisappear { store.close() }
    }
}

private struct ConversationView: View {
    let store: ThreadStore
    let summary: ThreadSummary?
    @Environment(RunnerClient.self) private var client
    @Environment(\.theme) private var theme

    /// The agent is at work, and not stopped on something it asked.
    private var working: Bool { (summary?.status.isWorking ?? false) && summary?.need == nil }

    private static let bottom = "bottom"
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
                LazyVStack(alignment: .leading, spacing: 14) {
                    if store.hasOlder {
                        ProgressView()
                            .frame(maxWidth: .infinity)
                            .onAppear { loadOlder(proxy) }
                    }
                    ForEach(store.items) { item in
                        TimelineRow(
                            item: item,
                            streaming: working && item.id == store.items.last?.id,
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
            .scrollDismissesKeyboard(.interactively)
            .overlay { emptyState }
            // The keyboard takes half the screen; keep the end of the conversation above it.
            .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardDidShowNotification)) { _ in
                toEnd(proxy)
            }
            // The anchors above don't always hold when the first page lands after the view is
            // laid out, so a thread is put at its end once, by hand.
            .onChange(of: store.items.isEmpty, initial: true) { _, empty in
                guard !empty, !placed else { return }
                placed = true
                Task { @MainActor in
                    // Rows are laid out as they come on screen, so the first jump lands on a
                    // guess; the later ones land on the real end.
                    for pause in [50, 250, 600] {
                        try? await Task.sleep(nanoseconds: UInt64(pause) * 1_000_000)
                        toEnd(proxy, animated: false)
                    }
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
                    ConnectionNotice()
                    Composer(store: store, summary: summary) {
                        toEnd(proxy)
                    }
                }
            }
        }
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
                ContentUnavailableView {
                    Label("Couldn’t load this thread", systemImage: "exclamationmark.triangle")
                } description: {
                    Text(error)
                } actions: {
                    Button("Try again") { Task { await store.loadNewest() } }
                }
            } else {
                ProgressView()
            }
        } else if store.items.isEmpty, store.sending == nil, !working {
            ContentUnavailableView(
                "Nothing here yet",
                systemImage: "bubble.left.and.text.bubble.right",
                description: Text("Send a message to start.")
            )
        }
    }

    /// Reads a page back and keeps the row that was on top where it was.
    private func loadOlder(_ proxy: ScrollViewProxy) {
        guard !store.loadingOlder else { return }
        let top = store.items.first?.id
        Task {
            await store.loadOlder()
            if let top { proxy.scrollTo(top, anchor: .top) }
        }
    }
}

private struct TimelineRow: View {
    let item: TimelineItem
    let streaming: Bool
    let workdir: String?
    @Environment(\.theme) private var theme

    var body: some View {
        switch item.kind {
        case .user(let text):
            UserBubble(text: text)
        case .reply(let text):
            ReplyView(text: text, streaming: streaming, workdir: workdir)
        case .thought(let text):
            DisclosureGroup {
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
            .tint(theme.secondary)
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
                .background(theme.bubble, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
            }
        }
    }
}

struct UserBubble: View {
    let text: String
    @Environment(\.theme) private var theme

    var body: some View {
        Text(text)
            .textSelection(.enabled)
            .padding(.horizontal, 15)
            .padding(.vertical, 10)
            .background(theme.bubble, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
            .frame(maxWidth: 320, alignment: .trailing)
            .frame(maxWidth: .infinity, alignment: .trailing)
            .accessibilityLabel("You said: \(text)")
    }
}

/// A run of tool calls, collapsed to one line: `Read 9 files, ran 3 searches`.
private struct ToolRunRow: View {
    let steps: [RunStep]
    let active: Bool
    @Environment(\.theme) private var theme
    @State private var open = false

    private var failed: Bool { steps.contains { $0.status == .failed } }

    var body: some View {
        DisclosureGroup(isExpanded: $open) {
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
        .tint(theme.secondary)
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
/// its branch, and stopping the agent.
struct ThreadActionsSheet: View {
    let thread: ThreadSummary
    @Environment(RunnerClient.self) private var client
    @Environment(\.dismiss) private var dismiss
    @Environment(\.theme) private var theme
    @State private var copied = false
    @State private var failure: String?

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    LabeledContent("Agent", value: EngineName.display(thread.engine))
                    LabeledContent("Repo", value: thread.repoName)
                    LabeledContent("Branch") {
                        Text(thread.branch).font(.subheadline.monospaced())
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
        .presentationDetents([.medium])
        .presentationBackground(theme.backgroundTop)
    }
}
