import SwiftUI

struct ThreadListView: View {
    @Environment(RunnerClient.self) private var client
    @Environment(Router.self) private var router
    @Environment(\.theme) private var theme
    @AppStorage(Prefs.workingOpen) private var workingOpen = true
    @AppStorage(Prefs.snoozedOpen) private var snoozedOpen = false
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
                // The head from the app icon stands in for the title; the title still names the screen.
                ToolbarItem(placement: .principal) {
                    Image("HeadMark")
                        .resizable()
                        .scaledToFit()
                        .frame(height: 34)
                        .accessibilityLabel("Threads")
                        .accessibilityAddTraits(.isHeader)
                }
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
        if let home = client.home?.excluding(client.deleting).matching(query) {
            // Ticks so a snooze that runs out while the list is up brings its thread back.
            TimelineView(.periodic(from: .now, by: 30)) { context in
                list(home, nowMs: context.date.timeIntervalSince1970 * 1000)
            }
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

    private func list(_ home: HomeModel, nowMs: Double) -> some View {
        let until = client.snoozedUntilMs
        let waiting = Snooze.split(home.waiting, until: until, nowMs: nowMs).awake
        let working = Snooze.split(home.working, until: until, nowMs: nowMs).awake
        let snoozed = Snooze.split(home.all, until: until, nowMs: nowMs).snoozed
        let unread = waiting.filter(client.isUnread)
        let read = waiting.filter { !client.isUnread($0) }
        return List {
            if waiting.isEmpty {
                Section {
                    Text(query.isEmpty ? "Nothing needs you right now." : "No waiting threads match.")
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .center)
                        .padding(.vertical, 20)
                        .listRowBackground(Color.clear)
                }
            }
            if !unread.isEmpty {
                Section {
                    ForEach(unread) { thread in
                        row(thread)
                    }
                } header: {
                    sectionTitle("Unread", count: unread.count)
                }
            }
            if !read.isEmpty {
                Section {
                    ForEach(read) { thread in
                        row(thread)
                    }
                } header: {
                    // Alone, the list needs no name.
                    if !unread.isEmpty { sectionTitle("Earlier", count: read.count) }
                }
            }
            if !working.isEmpty {
                Section {
                    if workingOpen {
                        ForEach(working) { thread in
                            row(thread)
                        }
                    }
                } header: {
                    Button {
                        withAnimation(.snappy) { workingOpen.toggle() }
                    } label: {
                        HStack(spacing: 6) {
                            sectionTitle("Working", count: working.count)
                            Spacer()
                            Image(systemName: "chevron.down")
                                .font(.subheadline.weight(.bold))
                                .rotationEffect(.degrees(workingOpen ? 0 : -90))
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Working, \(working.count)")
                    .accessibilityValue(workingOpen ? "Expanded" : "Collapsed")
                }
            }
            if !snoozed.isEmpty {
                Section {
                    if snoozedOpen {
                        ForEach(snoozed) { thread in
                            row(thread, snoozedUntilMs: until[thread.id])
                        }
                    }
                } header: {
                    Button {
                        withAnimation(.snappy) { snoozedOpen.toggle() }
                    } label: {
                        HStack(spacing: 6) {
                            sectionTitle("Snoozed", count: snoozed.count)
                            Spacer()
                            Image(systemName: "chevron.down")
                                .font(.subheadline.weight(.bold))
                                .rotationEffect(.degrees(snoozedOpen ? 0 : -90))
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Snoozed, \(snoozed.count)")
                    .accessibilityValue(snoozedOpen ? "Expanded" : "Collapsed")
                }
            }
        }
        .listStyle(.insetGrouped)
        .contentMargins(.top, 8, for: .scrollContent)
        .animation(.snappy, value: unread.map(\.id))
        .animation(.snappy, value: read.map(\.id))
        .animation(.snappy, value: working.map(\.id))
        .animation(.snappy, value: snoozed.map(\.id))
    }

    private func sectionTitle(_ title: String, count: Int) -> some View {
        HStack(spacing: 6) {
            Text(title)
                .font(.headline)
                .foregroundStyle(.primary)
            Text("\(count)")
                .font(.body)
                .foregroundStyle(.secondary)
        }
        .textCase(nil)
        .accessibilityElement(children: .combine)
    }

    private func row(_ thread: ThreadSummary, snoozedUntilMs: Double? = nil) -> some View {
        Button {
            router.open(thread: thread.id)
        } label: {
            ThreadRowView(thread: thread, snoozedUntilMs: snoozedUntilMs)
        }
        .buttonStyle(.plain)
        .listRowBackground(rowBackground(thread))
        // A full swipe right puts the thread away, or brings a snoozed one back.
        .swipeActions(edge: .leading, allowsFullSwipe: true) {
            if snoozedUntilMs != nil {
                Button {
                    withAnimation(.snappy) { client.unsnooze(thread.id) }
                } label: {
                    Label("Unsnooze", systemImage: "bell")
                }
                .tint(.indigo)
            } else {
                Button {
                    withAnimation(.snappy) { client.snooze(thread.id) }
                } label: {
                    Label("Snooze", systemImage: "moon.zzz")
                }
                .tint(.indigo)
                leadingAction(thread)
            }
        }
        .swipeActions(edge: .trailing, allowsFullSwipe: false) {
            // No destructive role: that takes the row away before the question is answered.
            Button {
                withAnimation(.snappy) { client.requestDelete(thread) }
            } label: {
                Label("Delete", systemImage: "trash")
            }
            .tint(.red)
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
    /// When a snoozed thread comes back; its row says that where its age would be.
    var snoozedUntilMs: Double?
    @Environment(\.theme) private var theme

    private var urgent: Bool {
        switch thread.need {
        case .approval, .question, .setupFailed: return true
        default: return false
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(thread.title)
                    .font(.headline)
                    .lineLimit(1)
                Spacer(minLength: 0)
                if let snoozedUntilMs {
                    Text(Date(timeIntervalSince1970: snoozedUntilMs / 1000), style: .time)
                        .font(.subheadline)
                        .foregroundStyle(theme.secondary)
                } else if thread.isWaiting {
                    TimelineView(.periodic(from: .now, by: 30)) { context in
                        Text(WaitLabel.since(thread.lastActivityMs, now: context.date))
                            .font(.subheadline)
                            .foregroundStyle(theme.secondary)
                    }
                } else if thread.status.isWorking {
                    ProgressView()
                        .controlSize(.small)
                        .accessibilityLabel("Working")
                }
            }
            if let note = thread.listNote {
                Text(note)
                    .font(.subheadline)
                    .foregroundStyle(urgent ? theme.attentionText : theme.secondary)
            }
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
                RepoBadge(name: thread.repoName, thumbnail: thread.repoThumbnail, size: 16)
                Text(thread.repoName)
                Text("·").accessibilityHidden(true)
                EngineMark(engine: thread.engine, size: 14)
                Text(EngineName.display(thread.engine))
                if let pr = thread.pr {
                    PrMark(pr: pr)
                        .padding(.leading, 2)
                }
            }
            .font(.footnote)
            .foregroundStyle(theme.secondary)
            .lineLimit(1)
            .padding(.top, 4)
        }
        .padding(.vertical, 4)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }
}

/// A repo's thumbnail, picked on the Mac, or until it has one (or while it loads) a tile with
/// its initial coloured by its name. The Mac's sidebar colours the letter the same way: keep the
/// hash and the palette's order in step with `src/lib/components/repo/repo-badge.ts`.
struct RepoBadge: View {
    let name: String
    /// The file in the Mac's media folder, from `RepoRecord.thumbnail`.
    var thumbnail: String? = nil
    var size: CGFloat = 18

    @Environment(RunnerClient.self) private var client: RunnerClient?
    @State private var image: UIImage?

    /// Decoded thumbnails by file name, so a list scrolling back to a row draws it at once.
    @MainActor private static let decoded = NSCache<NSString, UIImage>()

    private var color: Color {
        let palette: [Color] = [.teal, .indigo, .pink, .orange, .green, .blue, .purple, .brown]
        let sum = name.unicodeScalars.reduce(0) { ($0 &* 31 &+ Int($1.value)) & 0xffff }
        return palette[sum % palette.count]
    }

    private var shown: UIImage? {
        guard let thumbnail else { return nil }
        return image ?? Self.decoded.object(forKey: thumbnail as NSString)
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: size * 0.25, style: .continuous)
        Group {
            if let shown {
                Image(uiImage: shown)
                    .resizable()
                    .scaledToFill()
                    .frame(width: size, height: size)
                    .clipShape(shape)
            } else {
                shape
                    .fill(color.gradient)
                    .frame(width: size, height: size)
                    .overlay {
                        Text(name.prefix(1).uppercased())
                            .font(.system(size: size * 0.6, weight: .bold, design: .rounded))
                            .foregroundStyle(.white)
                    }
            }
        }
        .accessibilityHidden(true)
        .task(id: thumbnail) { await load() }
    }

    private func load() async {
        guard let thumbnail else {
            image = nil
            return
        }
        if let cached = Self.decoded.object(forKey: thumbnail as NSString) {
            image = cached
            return
        }
        image = nil
        guard let client, let api = client.api,
              let data = await client.media.fileData(name: thumbnail, api: api),
              let decoded = UIImage(data: data)
        else { return }
        Self.decoded.setObject(decoded, forKey: thumbnail as NSString)
        image = decoded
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
