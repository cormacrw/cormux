import SwiftUI

// MARK: Skeletons

/// A soft highlight that sweeps across placeholder shapes while something loads. Still when the
/// reader asks for less motion.
private struct Shimmer: ViewModifier {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var phase: CGFloat = -1

    func body(content: Content) -> some View {
        content
            .overlay {
                if !reduceMotion {
                    GeometryReader { geo in
                        LinearGradient(
                            colors: [.white.opacity(0), .white.opacity(0.35), .white.opacity(0)],
                            startPoint: .leading,
                            endPoint: .trailing
                        )
                        .frame(width: geo.size.width * 0.6)
                        .offset(x: phase * geo.size.width * 1.6)
                        .blendMode(.plusLighter)
                    }
                    .mask(content)
                    .allowsHitTesting(false)
                }
            }
            .onAppear {
                guard !reduceMotion else { return }
                withAnimation(.linear(duration: 1.4).delay(0.2).repeatForever(autoreverses: false)) {
                    phase = 1
                }
            }
    }
}

/// Shows its content only once a load has taken long enough to notice, so a quick one doesn't
/// flash placeholders.
private struct AfterDelay: ViewModifier {
    var delay: Double = 0.15
    @State private var shown = false

    func body(content: Content) -> some View {
        content
            .opacity(shown ? 1 : 0)
            .task {
                try? await Task.sleep(nanoseconds: UInt64(delay * 1_000_000_000))
                withAnimation(.easeOut(duration: 0.25)) { shown = true }
            }
    }
}

extension View {
    fileprivate func shimmering() -> some View { modifier(Shimmer()) }
    fileprivate func afterDelay() -> some View { modifier(AfterDelay()) }
}

/// One grey bar standing in for a line of text.
private struct Bone: View {
    var width: CGFloat?
    var height: CGFloat = 12
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        RoundedRectangle(cornerRadius: height / 2, style: .continuous)
            .fill(Color.primary.opacity(scheme == .dark ? 0.14 : 0.08))
            .frame(width: width, height: height)
            .frame(maxWidth: width == nil ? .infinity : nil, alignment: .leading)
    }
}

/// The thread list's shape while the first snapshot is read: a section of rows laid out like
/// `ThreadRowView`, title, note and branch.
struct ThreadListSkeleton: View {
    @Environment(\.theme) private var theme

    /// Varied so the rows don't read as a grid.
    private static let rows: [(title: CGFloat, note: CGFloat, branch: CGFloat)] = [
        (210, 150, 180), (170, 0, 140), (240, 190, 200), (150, 120, 160), (200, 0, 130), (180, 160, 190),
    ]

    var body: some View {
        List {
            Section {
                ForEach(Self.rows.indices, id: \.self) { index in
                    let row = Self.rows[index]
                    VStack(alignment: .leading, spacing: 9) {
                        HStack {
                            Bone(width: row.title, height: 15)
                            Spacer(minLength: 0)
                            Bone(width: 34, height: 11)
                        }
                        if row.note > 0 { Bone(width: row.note, height: 12) }
                        HStack(spacing: 8) {
                            Bone(width: 12, height: 11)
                            Bone(width: row.branch, height: 11)
                        }
                    }
                    .padding(.vertical, 6)
                    .listRowBackground(theme.cell)
                }
            } header: {
                Bone(width: 80, height: 14).padding(.bottom, 2)
            }
        }
        .listStyle(.insetGrouped)
        .contentMargins(.top, 8, for: .scrollContent)
        .scrollDisabled(true)
        .shimmering()
        .afterDelay()
        .accessibilityElement()
        .accessibilityLabel("Loading threads")
    }
}

/// A conversation's shape while its history is read: your messages on the right, the agent's
/// replies as lines of text.
struct ConversationSkeleton: View {
    @Environment(\.theme) private var theme

    var body: some View {
        VStack(alignment: .leading, spacing: 22) {
            bubble(width: 210)
            reply([1, 1, 0.9, 0.55])
            bubble(width: 150)
            reply([1, 0.95, 1, 0.8, 0.4])
            bubble(width: 240)
            reply([1, 0.7])
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 16)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .shimmering()
        .afterDelay()
        .accessibilityElement()
        .accessibilityLabel("Loading the conversation")
    }

    private func bubble(width: CGFloat) -> some View {
        RoundedRectangle(cornerRadius: 20, style: .continuous)
            .fill(theme.card)
            .frame(width: width, height: 42)
            .frame(maxWidth: .infinity, alignment: .trailing)
    }

    private func reply(_ fractions: [CGFloat]) -> some View {
        GeometryReader { geo in
            VStack(alignment: .leading, spacing: 10) {
                ForEach(fractions.indices, id: \.self) { index in
                    Bone(width: geo.size.width * fractions[index], height: 12)
                }
            }
        }
        .frame(height: CGFloat(fractions.count) * 22 - 10)
    }
}

// MARK: Errors

/// What went wrong reading something from the Mac, said for a person rather than a log.
struct LoadFailure: Equatable {
    enum Kind: Equatable { case unreachable, notPaired, gone, unreadable, other }

    var kind: Kind
    var title: String
    var message: String
    /// The runner's own words, when they add something to the message.
    var detail: String?

    var symbol: String {
        switch kind {
        case .unreachable: return "wifi.slash"
        case .notPaired: return "link.badge.plus"
        case .gone: return "tray"
        case .unreadable: return "arrow.triangle.2.circlepath"
        case .other: return "exclamationmark.triangle"
        }
    }

    /// Whether asking again could help.
    var retryable: Bool { kind != .notPaired && kind != .gone }

    static let unreachable = LoadFailure(
        kind: .unreachable,
        title: "Can’t reach your Mac",
        message: "It may be asleep, off Tailscale, or Cormux may be closed."
    )

    static let notPaired = LoadFailure(
        kind: .notPaired,
        title: "This phone isn’t paired",
        message: "Pair it again from Settings › Remote in Cormux on your Mac."
    )

    /// A failed read of one thread.
    static func thread(_ error: Error) -> LoadFailure {
        switch error as? RunnerError {
        case .unreachable?:
            return .unreachable
        case .unauthorized?:
            return .notPaired
        case .rejected(let status, _, let message)? where status == 404:
            return LoadFailure(
                kind: .gone,
                title: "This thread is gone",
                message: "It may have been deleted on your Mac.",
                detail: message.isEmpty ? nil : message
            )
        case .rejected(_, _, let message)?:
            return LoadFailure(
                kind: .other,
                title: "Couldn’t load this thread",
                message: "Cormux on your Mac ran into a problem reading it.",
                detail: message.isEmpty ? nil : message
            )
        case .unreadable(let what)?:
            return LoadFailure(
                kind: .unreadable,
                title: "Couldn’t read this thread",
                message: "Cormux on your Mac may be newer than this app. Update the app, then try again.",
                detail: what
            )
        case nil:
            return LoadFailure(
                kind: .other,
                title: "Couldn’t load this thread",
                message: "Something went wrong reading it from your Mac.",
                detail: error.localizedDescription
            )
        }
    }
}

/// A full-screen failure: what happened, what to check, and a way on.
struct ErrorStateView: View {
    let failure: LoadFailure
    /// Shown as the main button when asking again could help.
    var retry: (() async -> Void)?
    /// A second way on, such as opening Settings.
    var secondary: (title: String, action: () -> Void)?
    @Environment(\.theme) private var theme
    @State private var retrying = false

    var body: some View {
        VStack(spacing: 18) {
            Image(systemName: failure.symbol)
                .font(.system(size: 30, weight: .medium))
                .foregroundStyle(theme.tint)
                .frame(width: 72, height: 72)
                .background(theme.tint.opacity(0.12), in: Circle())
                .accessibilityHidden(true)

            VStack(spacing: 8) {
                Text(failure.title)
                    .font(.title3.weight(.semibold))
                    .multilineTextAlignment(.center)
                Text(failure.message)
                    .font(.subheadline)
                    .foregroundStyle(theme.secondary)
                    .multilineTextAlignment(.center)
                if let detail = failure.detail {
                    Text(detail)
                        .font(.footnote.monospaced())
                        .foregroundStyle(theme.secondary)
                        .multilineTextAlignment(.center)
                        .lineLimit(3)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 8)
                        .background(theme.code, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                        .padding(.top, 4)
                        .textSelection(.enabled)
                }
            }
            .fixedSize(horizontal: false, vertical: true)

            VStack(spacing: 10) {
                if let retry, failure.retryable {
                    Button {
                        guard !retrying else { return }
                        retrying = true
                        Task {
                            await retry()
                            retrying = false
                        }
                    } label: {
                        ZStack {
                            Text("Try again").opacity(retrying ? 0 : 1)
                            if retrying { ProgressView().tint(theme.onFill) }
                        }
                        .font(.body.weight(.semibold))
                        .frame(minWidth: 160, minHeight: 24)
                    }
                    .buttonStyle(.borderedProminent)
                    .buttonBorderShape(.capsule)
                    .controlSize(.large)
                    .tint(theme.fill)
                    .foregroundStyle(theme.onFill)
                    .accessibilityLabel(retrying ? "Trying again" : "Try again")
                }
                if let secondary {
                    Button(secondary.title, action: secondary.action)
                        .font(.body.weight(.medium))
                        .buttonStyle(.borderless)
                }
            }
            .padding(.top, 6)
        }
        .padding(.horizontal, 36)
        .frame(maxWidth: 420)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .transition(.opacity)
    }
}

#if DEBUG
/// The loading and failure screens, and the thread sheet with references, for looking at them
/// without a Mac. See `CormuxApp.states`.
struct LoadingStatesGallery: View {
    let only: String
    @Environment(\.theme) private var theme

    var body: some View {
        NavigationStack {
            Group {
                switch only {
                case "list-error":
                    ErrorStateView(failure: .unreachable, retry: {
                        try? await Task.sleep(nanoseconds: 1_500_000_000)
                    })
                    .background(theme.grouped.ignoresSafeArea())
                case "thread-loading":
                    ConversationSkeleton().background(theme.page.ignoresSafeArea())
                case "thread-error":
                    ErrorStateView(
                        failure: .thread(RunnerError.unreadable("events: missing seq")),
                        retry: { try? await Task.sleep(nanoseconds: 1_500_000_000) }
                    )
                    .background(theme.page.ignoresSafeArea())
                case "thread-sheet":
                    ConversationSkeleton()
                        .background(theme.page.ignoresSafeArea())
                        .sheet(isPresented: .constant(true)) {
                            ThreadActionsSheet(thread: Self.sampleThread) {}
                        }
                default:
                    ThreadListSkeleton()
                        .scrollContentBackground(.hidden)
                        .background(theme.grouped.ignoresSafeArea())
                }
            }
            .navigationTitle(only.hasPrefix("thread") ? "Fix the loading state" : "Threads")
            .navigationBarTitleDisplayMode(.inline)
        }
    }

    private static let sampleThread: ThreadSummary = {
        let references = [
            ("iOS references section", "https://linear.app/acme/issue/COR-204"),
            ("Phone runner design", "https://www.notion.so/acme/phone-runner"),
            ("Show references on the Mac", "https://github.com/acme/cormux/pull/48"),
            ("Apple HIG: Sheets", "https://developer.apple.com/design/human-interface-guidelines/sheets"),
        ].compactMap { ThreadReference(name: $0.0, url: $0.1) }
        return ThreadSummary(
            id: "sample", workspaceId: "w", title: "Fix the loading state", repoId: "r",
            repoName: "cormux", branch: "feat/ios-references-section", engine: "claude",
            status: .running, pendingApprovals: [],
            pr: ThreadPr(number: 60, url: URL(string: "https://github.com/acme/cormux/pull/60"), state: .draft),
            references: references
        )
    }()
}
#endif
