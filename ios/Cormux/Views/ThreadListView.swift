import SwiftUI

struct ThreadListView: View {
    @Environment(RunnerClient.self) private var client
    @Environment(Router.self) private var router
    @Environment(\.theme) private var theme
    @AppStorage(Prefs.workingOpen) private var workingOpen = true
    @State private var query = ""
    @State private var answering: ApprovalTarget?
    @State private var denying: ApprovalTarget?
    @State private var failure: String?

    var body: some View {
        content
            .scrollContentBackground(.hidden)
            .background(theme.grouped.ignoresSafeArea())
            .navigationTitle("Threads")
            .navigationBarTitleDisplayMode(.inline)
            .searchable(text: $query, prompt: "Search")
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        router.path.append(.settings)
                    } label: {
                        Label("Settings", systemImage: "gearshape")
                    }
                }
                bottomBar
            }
            .safeAreaInset(edge: .top, spacing: 0) { ConnectionNotice() }
            .refreshable {
                client.cameToForeground()
                try? await Task.sleep(nanoseconds: 600_000_000)
            }
            .sheet(item: $answering) { target in
                QuestionSheet(target: target)
            }
            .sheet(item: $denying) { target in
                DenySheet(target: target)
            }
            .alert("That didn’t go through", isPresented: .constant(failure != nil), presenting: failure) { _ in
                Button("OK") { failure = nil }
            } message: { text in
                Text(text)
            }
    }

    @ToolbarContentBuilder
    private var bottomBar: some ToolbarContent {
        if #available(iOS 26.0, *) {
            DefaultToolbarItem(kind: .search, placement: .bottomBar)
            ToolbarSpacer(.fixed, placement: .bottomBar)
        } else {
            ToolbarItem(placement: .bottomBar) { Spacer() }
        }
        ToolbarItem(placement: .bottomBar) {
            Button {
                router.path.append(.newThread)
            } label: {
                Label("New thread", systemImage: "square.and.pencil")
            }
            .disabled(client.home?.repos.isEmpty ?? true)
        }
    }

    @ViewBuilder
    private var content: some View {
        if let home = client.home?.matching(query) {
            List {
                if home.waiting.isEmpty {
                    Section {
                        Text(query.isEmpty ? "Nothing needs you right now." : "No waiting threads match.")
                            .foregroundStyle(.secondary)
                            .frame(maxWidth: .infinity, alignment: .center)
                            .padding(.vertical, 20)
                            .listRowBackground(Color.clear)
                    }
                } else {
                    Section {
                        ForEach(home.waiting) { thread in
                            row(thread)
                        }
                    }
                }
                if !home.working.isEmpty {
                    Section {
                        if workingOpen {
                            ForEach(home.working) { thread in
                                row(thread)
                            }
                        }
                    } header: {
                        Button {
                            withAnimation(.snappy) { workingOpen.toggle() }
                        } label: {
                            HStack(spacing: 6) {
                                Text("Working")
                                    .font(.headline)
                                    .foregroundStyle(.primary)
                                Text("\(home.working.count)")
                                    .font(.body)
                                    .foregroundStyle(.secondary)
                                Spacer()
                                Image(systemName: "chevron.down")
                                    .font(.subheadline.weight(.bold))
                                    .rotationEffect(.degrees(workingOpen ? 0 : -90))
                            }
                            .textCase(nil)
                            .contentShape(Rectangle())
                        }
                        .accessibilityLabel("Working, \(home.working.count)")
                        .accessibilityValue(workingOpen ? "Expanded" : "Collapsed")
                    }
                }
            }
            .listStyle(.insetGrouped)
            .contentMargins(.top, 8, for: .scrollContent)
            .animation(.snappy, value: home.waiting.map(\.id))
            .animation(.snappy, value: home.working.map(\.id))
        } else if client.link == .connecting || client.link == .connected {
            ProgressView()
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            // Nothing was ever read, and the notice above says why.
            ContentUnavailableView(
                client.link == .notPaired ? "Not paired" : "Your Mac isn’t answering",
                systemImage: client.link == .notPaired ? "link.badge.plus" : "moon.zzz",
                description: Text(client.link == .notPaired
                    ? "Pair this phone again from Settings › Remote on your Mac."
                    : "Threads show here once Cormux on \(client.macName) can be reached.")
            )
        }
    }

    private func row(_ thread: ThreadSummary) -> some View {
        Button {
            router.open(thread: thread.id)
        } label: {
            ThreadRowView(thread: thread)
        }
        .buttonStyle(.plain)
        .listRowBackground(rowBackground(thread))
        .swipeActions(edge: .leading, allowsFullSwipe: false) {
            leadingAction(thread)
        }
    }

    private func rowBackground(_ thread: ThreadSummary) -> Color {
        if case .approval = thread.need { return theme.attentionCell }
        return theme.cell
    }

    @ViewBuilder
    private func leadingAction(_ thread: ThreadSummary) -> some View {
        switch thread.need {
        case .approval(let row):
            Button {
                approve(row)
            } label: {
                Label("Approve", systemImage: "checkmark")
            }
            .tint(theme.fill)
            Button {
                denying = ApprovalTarget(row: row)
            } label: {
                Label("Deny", systemImage: "xmark")
            }
            .tint(.gray)
        case .question(let row):
            Button {
                answering = ApprovalTarget(row: row)
            } label: {
                Label("Answer", systemImage: "questionmark.bubble")
            }
            .tint(theme.fill)
        case .finished, .paused, .setupFailed:
            Button {
                router.open(thread: thread.id)
            } label: {
                Label("Reply", systemImage: "arrowshape.turn.up.left")
            }
            .tint(theme.fill)
        case nil:
            Button {
                Task {
                    do { try await client.stop(threadId: thread.id) } catch { failure = error.localizedDescription }
                }
            } label: {
                Label("Stop", systemImage: "stop.fill")
            }
            .tint(.gray)
        }
    }

    private func approve(_ row: ApprovalRow) {
        Task {
            guard await Biometrics.confirm("Approve what the agent wants to run") else { return }
            do {
                _ = try await client.approve(row.id)
                Haptics.approved()
            } catch {
                Haptics.failed()
                failure = error.localizedDescription
            }
        }
    }
}

struct ThreadRowView: View {
    let thread: ThreadSummary
    @Environment(\.theme) private var theme

    private var urgent: Bool {
        switch thread.need {
        case .approval, .question, .setupFailed: return true
        default: return false
        }
    }

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Group {
                if thread.isWaiting {
                    Circle()
                        .fill(Color.orange)
                        .frame(width: 10, height: 10)
                        .padding(.top, 6)
                        .accessibilityHidden(true)
                } else {
                    ProgressView()
                        .controlSize(.small)
                        .padding(.top, 1)
                }
            }
            .frame(width: 18)

            VStack(alignment: .leading, spacing: 2) {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text(thread.title)
                        .font(.headline)
                        .lineLimit(1)
                    Spacer(minLength: 0)
                    if thread.isWaiting {
                        TimelineView(.periodic(from: .now, by: 30)) { context in
                            Text(WaitLabel.since(thread.lastActivityMs, now: context.date))
                                .font(.subheadline)
                                .foregroundStyle(theme.secondary)
                        }
                    }
                }
                Text(thread.stateText)
                    .font(.subheadline)
                    .foregroundStyle(urgent ? theme.attentionText : theme.secondary)
                if case .approval(let row) = thread.need, let what = row.payload?.what, !what.isEmpty {
                    Text(what)
                        .font(.footnote.monospaced())
                        .lineLimit(3)
                }
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Image(systemName: "arrow.triangle.branch")
                        .font(.caption)
                        .frame(width: 16)
                        .accessibilityHidden(true)
                    Text(thread.branch)
                        .font(.footnote.monospaced())
                        .lineLimit(2)
                }
                .foregroundStyle(theme.secondary)
                .padding(.top, 4)
                HStack(spacing: 6) {
                    RepoBadge(name: thread.repoName, size: 16)
                    Text(thread.repoName)
                    Text("·").accessibilityHidden(true)
                    EngineMark(engine: thread.engine, size: 14)
                    Text(EngineName.display(thread.engine))
                }
                .font(.footnote)
                .foregroundStyle(theme.secondary)
                .lineLimit(1)
            }
        }
        .padding(.vertical, 4)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }
}

/// The Mac sends no icon for a repo, so it gets a tile with its initial, coloured by its name.
struct RepoBadge: View {
    let name: String
    var size: CGFloat = 18

    private var color: Color {
        let palette: [Color] = [.teal, .indigo, .pink, .orange, .green, .blue, .purple, .brown]
        let sum = name.unicodeScalars.reduce(0) { ($0 &* 31 &+ Int($1.value)) & 0xffff }
        return palette[sum % palette.count]
    }

    var body: some View {
        RoundedRectangle(cornerRadius: size * 0.25, style: .continuous)
            .fill(color.gradient)
            .frame(width: size, height: size)
            .overlay {
                Text(name.prefix(1).uppercased())
                    .font(.system(size: size * 0.6, weight: .bold, design: .rounded))
                    .foregroundStyle(.white)
            }
            .accessibilityHidden(true)
    }
}

struct EngineMark: View {
    let engine: String
    var size: CGFloat = 16

    var body: some View {
        if let asset = EngineName.asset(engine) {
            Image(asset)
                .resizable()
                .scaledToFit()
                .frame(width: size, height: size)
                .accessibilityHidden(true)
        } else {
            Image(systemName: "sparkles")
                .font(.system(size: size * 0.8))
                .accessibilityHidden(true)
        }
    }
}
