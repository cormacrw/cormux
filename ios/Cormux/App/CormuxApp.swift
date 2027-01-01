import SwiftUI

@main
struct CormuxApp: App {
    @State private var client = RunnerClient()
    @State private var router = Router()
    @AppStorage(Prefs.accent) private var accentName = Accent.standard.rawValue
    @Environment(\.scenePhase) private var scenePhase
    /// The debug galleries skip it, so their screenshots aren't of the splash.
    @State private var splashVisible = Self.states == nil && Self.gallery == nil

    private var theme: Accent { Accent(rawValue: accentName) ?? .standard }

    init() {
        Prefs.migrateTheme()
    }

    /// `CORMUX_DEBUG_SCHEME=dark` or `light` in a debug build's launch environment fixes the
    /// appearance, for screenshots. Otherwise, and always in release, the phone's setting.
    private static let forcedScheme: ColorScheme? = {
        #if DEBUG
        switch ProcessInfo.processInfo.environment["CORMUX_DEBUG_SCHEME"] {
        case "dark": return .dark
        case "light": return .light
        default: return nil
        }
        #else
        return nil
        #endif
    }()

    /// `CORMUX_DEBUG_GALLERY=all` (or a sample's name) opens the reply block gallery instead.
    private static let gallery: String? = {
        #if DEBUG
        return ProcessInfo.processInfo.environment["CORMUX_DEBUG_GALLERY"]
        #else
        return nil
        #endif
    }()

    /// `CORMUX_DEBUG_STATES=list-loading`, `list-error`, `thread-loading` or `thread-error`
    /// shows that loading or failure screen, with no Mac needed.
    private static let states: String? = {
        #if DEBUG
        return ProcessInfo.processInfo.environment["CORMUX_DEBUG_STATES"]
        #else
        return nil
        #endif
    }()

    @ViewBuilder
    private var root: some View {
        #if DEBUG
        if let states = Self.states {
            LoadingStatesGallery(only: states)
        } else if let gallery = Self.gallery {
            BlockGallery(only: gallery)
        } else {
            RootView()
        }
        #else
        RootView()
        #endif
    }

    var body: some Scene {
        WindowGroup {
            root
                .environment(client)
                .environment(router)
                .environment(\.theme, theme)
                .tint(theme.tint)
                .preferredColorScheme(Self.forcedScheme)
                .overlay {
                    if splashVisible { SplashView(visible: $splashVisible) }
                }
                // The Camera app opens `cormux://pair?…`; nothing else is accepted.
                .onOpenURL { url in
                    if let link = PairingLink(url: url) { router.pendingPairing = link }
                }
                .task { client.start() }
                .onChange(of: scenePhase) { _, phase in
                    if phase == .active { client.cameToForeground() }
                }
        }
    }
}

/// Where the app is: which screens are pushed, and a pairing link waiting to be confirmed.
@MainActor
@Observable
final class Router {
    enum Route: Hashable {
        case thread(String)
        case newThread
        case settings
    }

    var path: [Route] = []
    var pendingPairing: PairingLink?

    func open(thread id: String) {
        if path.last != .thread(id) { path.append(.thread(id)) }
    }

    /// Replaces the screen on top, as when a new thread turns into the thread itself.
    func replaceTop(with route: Route) {
        if !path.isEmpty { path.removeLast() }
        path.append(route)
    }
}
