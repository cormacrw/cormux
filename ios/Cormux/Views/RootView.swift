import SwiftUI

struct RootView: View {
    @Environment(RunnerClient.self) private var client
    @Environment(Router.self) private var router
    @Environment(\.theme) private var theme

    var body: some View {
        @Bindable var router = router
        Group {
            if client.pairing == nil {
                PairingView()
            } else {
                NavigationStack(path: $router.path) {
                    ThreadListView()
                        .navigationDestination(for: Router.Route.self) { route in
                            switch route {
                            case .thread(let id): ThreadScreen(threadId: id)
                            case .newThread: NewThreadView()
                            case .settings: SettingsView()
                            case .theme: ThemePicker()
                            }
                        }
                }
                // What's on the stack keeps its thread's history, for when it's popped back to.
                .onChange(of: router.path, initial: true) { _, path in
                    client.threadsOnStack = Set(path.compactMap { route in
                        if case .thread(let id) = route { return id }
                        return nil
                    })
                }
            }
        }
        .overlay(alignment: .top) { BannerStack() }
        .deletionAlerts()
        .sheet(item: $router.pendingPairing) { link in
            PairConfirmSheet(link: link)
        }
    }
}

extension PairingLink: Identifiable {
    var id: String { "\(endpoint.host):\(endpoint.port)/\(code)" }
}

/// What the Mac raised while the app is open, shown over whatever screen is up.
struct BannerStack: View {
    @Environment(RunnerClient.self) private var client
    @Environment(Router.self) private var router

    var body: some View {
        VStack(spacing: 8) {
            ForEach(client.banners) { banner in
                Button {
                    client.dismiss(banner.id)
                    if let thread = banner.threadId, client.home?.thread(thread) != nil {
                        router.open(thread: thread)
                    }
                } label: {
                    HStack(alignment: .firstTextBaseline, spacing: 10) {
                        Image(systemName: icon(banner.tone))
                            .foregroundStyle(color(banner.tone))
                        Text(banner.text)
                            .font(.subheadline)
                            .foregroundStyle(.primary)
                            .multilineTextAlignment(.leading)
                            .lineLimit(3)
                        Spacer(minLength: 0)
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 12)
                    .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
                    .shadow(color: .black.opacity(0.12), radius: 12, y: 4)
                }
                .buttonStyle(.plain)
                .transition(.move(edge: .top).combined(with: .opacity))
                .accessibilityHint(banner.threadId == nil ? "Dismisses" : "Opens the thread")
            }
        }
        .padding(.horizontal, 12)
        .padding(.top, 4)
        .animation(.snappy, value: client.banners)
    }

    private func icon(_ tone: Banner.Tone) -> String {
        switch tone {
        case .plain: return "bell.fill"
        case .good: return "checkmark.circle.fill"
        case .bad: return "exclamationmark.triangle.fill"
        }
    }

    private func color(_ tone: Banner.Tone) -> Color {
        switch tone {
        case .plain: return .secondary
        case .good: return .green
        case .bad: return .red
        }
    }
}

/// Says which of the connection's states the app is in, when it isn't simply connected.
struct ConnectionNotice: View {
    @Environment(RunnerClient.self) private var client
    @Environment(Router.self) private var router

    var body: some View {
        switch client.link {
        case .connected, .unpaired:
            EmptyView()
        case .connecting:
            notice("Connecting to \(client.macName)…", symbol: nil, action: nil)
        case .unreachable:
            notice(
                "Can’t reach \(client.macName). It may be asleep, off Tailscale, or Cormux may be closed.",
                symbol: "moon.zzz.fill",
                action: ("Try again", { client.reconnectNow() })
            )
        case .notPaired:
            notice(
                "This phone isn’t paired with \(client.macName) any more.",
                symbol: "link.badge.plus",
                action: ("Settings", { if router.path.last != .settings { router.path.append(.settings) } })
            )
        }
    }

    private func notice(_ text: String, symbol: String?, action: (String, () -> Void)?) -> some View {
        HStack(spacing: 10) {
            if let symbol {
                Image(systemName: symbol).foregroundStyle(.secondary)
            } else {
                ProgressView()
            }
            Text(text)
                .font(.footnote)
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
            if let action {
                Button(action.0, action: action.1)
                    .font(.footnote.weight(.semibold))
                    .buttonStyle(.bordered)
                    .buttonBorderShape(.capsule)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
        .padding(.horizontal, 16)
        .padding(.bottom, 6)
        .accessibilityElement(children: .combine)
    }
}
