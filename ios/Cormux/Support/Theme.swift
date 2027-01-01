import SwiftUI
import UIKit

/// The accent, the same seven the Mac offers (ACCENTS in src/lib/state/appearance-tokens.ts,
/// converted to sRGB; appearance-tokens.test.ts checks the two agree). The backgrounds, cells
/// and text stay the system's neutral colours whatever the accent: it colours the buttons,
/// links, selected states and your messages. Attention amber never takes it.
enum Accent: String, CaseIterable, Identifiable {
    case blue, violet, pink, orange, green, teal, graphite

    static let standard = Accent.blue

    /// The colour themes accents replaced, and the accent each one carries over to, as on the Mac.
    static let legacyThemes: [String: Accent] = [
        "neutral": .graphite, "blue": .blue, "violet": .violet, "pink": .pink,
        "red": .orange, "orange": .orange, "green": .green, "teal": .teal,
    ]

    var id: String { rawValue }
    var name: String { rawValue.capitalized }

    private struct Swatch {
        /// Behind a button, in light and dark mode, and the text on it in each.
        var light: UInt32, onLight: UInt32, dark: UInt32, onDark: UInt32
        /// The accent as text in dark mode, where the fill is too dark to read on the page.
        var inkDark: UInt32
    }

    private var swatch: Swatch {
        switch self {
        case .blue: return Swatch(light: 0x0369da, onLight: 0xfafafa, dark: 0x1665c8, onDark: 0xfafafa, inkDark: 0x5e9ffa)
        case .violet: return Swatch(light: 0x7046cf, onLight: 0xfafafa, dark: 0x7150c9, onDark: 0xfafafa, inkDark: 0xa791fa)
        case .pink: return Swatch(light: 0xbf308f, onLight: 0xfafafa, dark: 0xb5347d, onDark: 0xfafafa, inkDark: 0xf080b8)
        case .orange: return Swatch(light: 0xac5107, onLight: 0xfafafa, dark: 0xa55115, onDark: 0xfafafa, inkDark: 0xf59740)
        case .green: return Swatch(light: 0x007f4e, onLight: 0xfafafa, dark: 0x0b764d, onDark: 0xfafafa, inkDark: 0x38c789)
        case .teal: return Swatch(light: 0x007c87, onLight: 0xfafafa, dark: 0x087479, onDark: 0xfafafa, inkDark: 0x24c1c9)
        case .graphite: return Swatch(light: 0x303338, onLight: 0xfafafa, dark: 0xdcdee1, onDark: 0x14161b, inkDark: 0xdcdee1)
        }
    }

    private func dynamic(_ light: UInt32, dark: UInt32) -> Color {
        Color(light: UIColor(hex: light), dark: UIColor(hex: dark))
    }

    /// The accent as text and icons: links, the app's tint.
    var tint: Color { dynamic(swatch.light, dark: swatch.inkDark) }

    /// Behind a button or your message; `onFill` goes on top of it.
    var fill: Color { dynamic(swatch.light, dark: swatch.dark) }

    var onFill: Color { dynamic(swatch.onLight, dark: swatch.onDark) }

    /// Behind a swipe action, whose icon the system always draws white. Graphite's dark fill is
    /// light, so it keeps its light-mode fill there.
    var swipeFill: Color {
        dynamic(swatch.light, dark: swatch.onDark == 0xfafafa ? swatch.dark : swatch.light)
    }

    // The surfaces below are the same for every accent.

    var secondary: Color { Color(uiColor: .secondaryLabel) }

    /// Behind lists.
    var grouped: LinearGradient {
        gradient(top: backgroundTop, bottom: backgroundBottom)
    }

    /// Behind a conversation.
    var page: LinearGradient {
        gradient(top: pageEnd, bottom: pageEnd)
    }

    /// The colour a conversation's background ends on, which text fades into behind the composer.
    var pageEnd: Color { Color(uiColor: .systemBackground) }

    private func gradient(top: Color, bottom: Color) -> LinearGradient {
        LinearGradient(colors: [top, bottom], startPoint: .top, endPoint: .bottom)
    }

    var backgroundTop: Color { Color(uiColor: .systemGroupedBackground) }

    var backgroundBottom: Color { Color(uiColor: .systemGroupedBackground) }

    var cell: Color { Color(uiColor: .secondarySystemGroupedBackground) }

    var code: Color { Color(uiColor: .secondarySystemBackground) }

    /// Behind a card in a conversation, such as a report from another thread.
    var card: Color { dynamic(0xe9e9ee, dark: 0x2c2c2e) }

    /// Behind an approval or question card.
    var attention: Color {
        Color(light: UIColor(hex: 0xfff3e2), dark: UIColor(hex: 0xff9500).withAlphaComponent(0.2))
    }

    /// A row in the list that wants approving.
    var attentionCell: Color {
        Color(light: UIColor(hex: 0xfffaf2), dark: UIColor(hex: 0xff9500).withAlphaComponent(0.13))
    }

    var attentionText: Color { dynamic(0xa34a00, dark: 0xffb340) }
}

extension Color {
    /// One colour in light mode and another in dark.
    init(light: UIColor, dark: UIColor) {
        self.init(uiColor: UIColor { $0.userInterfaceStyle == .dark ? dark : light })
    }
}

extension UIColor {
    convenience init(hex: UInt32) {
        self.init(
            red: CGFloat((hex >> 16) & 0xff) / 255,
            green: CGFloat((hex >> 8) & 0xff) / 255,
            blue: CGFloat(hex & 0xff) / 255,
            alpha: 1
        )
    }
}

private struct ThemeKey: EnvironmentKey {
    static let defaultValue = Accent.standard
}

extension EnvironmentValues {
    var theme: Accent {
        get { self[ThemeKey.self] }
        set { self[ThemeKey.self] = newValue }
    }
}

/// The keys the app keeps in app storage, in one place.
enum Prefs {
    static let accent = "accent"
    /// Where the colour theme was kept before accents; read once to carry it over.
    static let legacyTheme = "theme"
    static let workingOpen = "workingOpen"
    static let snoozedOpen = "snoozedOpen"
    static let faceIDToApprove = "faceIDToApprove"
    static let showBanners = "showBanners"

    /// Carries a colour theme saved before accents over to its accent, once.
    static func migrateTheme() {
        let defaults = UserDefaults.standard
        guard let old = defaults.string(forKey: legacyTheme) else { return }
        if defaults.string(forKey: accent) == nil, let carried = Accent.legacyThemes[old] {
            defaults.set(carried.rawValue, forKey: accent)
        }
        defaults.removeObject(forKey: legacyTheme)
    }

    /// A switch that is on or off until the user says otherwise.
    static func flag(_ key: String, default fallback: Bool) -> Bool {
        UserDefaults.standard.object(forKey: key) == nil ? fallback : UserDefaults.standard.bool(forKey: key)
    }
}

extension View {
    /// A conversation opens at its newest message, and one shorter than the screen sits at the
    /// top. Before iOS 18 the two can't be told apart, so a short one sits at the bottom.
    @ViewBuilder
    func conversationAnchors() -> some View {
        if #available(iOS 18.0, *) {
            self
                .defaultScrollAnchor(.bottom, for: .initialOffset)
                .defaultScrollAnchor(.bottom, for: .sizeChanges)
                .defaultScrollAnchor(.top, for: .alignment)
        } else {
            self.defaultScrollAnchor(.bottom)
        }
    }
}

@available(iOS 18.0, *)
private struct EndScroller: ViewModifier {
    let tick: Int
    @State private var position = ScrollPosition(edge: .bottom)

    func body(content: Content) -> some View {
        content
            .scrollPosition($position)
            .onChange(of: tick) { position.scrollTo(edge: .bottom) }
    }
}

extension View {
    /// Scrolls to the bottom edge each time `tick` changes. Does nothing before iOS 18.
    @ViewBuilder
    func scrollsToEnd(on tick: Int) -> some View {
        if #available(iOS 18.0, *) {
            modifier(EndScroller(tick: tick))
        } else {
            self
        }
    }

    /// Reads an earlier page when the reader comes within a couple of screens of the top.
    @ViewBuilder
    func loadsOlderNearTop(enabled: Bool, loading: Bool, load: @escaping () -> Void) -> some View {
        if #available(iOS 18.0, *) {
            modifier(OlderLoader(enabled: enabled, loading: loading, load: load))
        } else {
            self
        }
    }
}

extension View {
    /// Says why something the user asked for didn't happen, until they dismiss it.
    func failureAlert(_ failure: Binding<String?>, title: String = "That didn’t go through") -> some View {
        alert(title, isPresented: .constant(failure.wrappedValue != nil), presenting: failure.wrappedValue) { _ in
            Button("OK") { failure.wrappedValue = nil }
        } message: { text in
            Text(text)
        }
    }

    /// Liquid Glass where the system has it, and a thin blur before that.
    @ViewBuilder
    func glass<S: Shape>(in shape: S, interactive: Bool = false) -> some View {
        if #available(iOS 26.0, *) {
            glassEffect(interactive ? .regular.interactive() : .regular, in: shape)
        } else {
            background(.ultraThinMaterial, in: shape)
        }
    }

    /// The system's glass button for the pills under a message field, and a bordered capsule
    /// before it had one.
    @ViewBuilder
    func glassPills() -> some View {
        if #available(iOS 26.0, *) {
            buttonStyle(.glass).buttonBorderShape(.capsule)
        } else {
            buttonStyle(.bordered).buttonBorderShape(.capsule)
        }
    }
}

@available(iOS 18.0, *)
private struct OlderLoader: ViewModifier {
    let enabled: Bool
    let loading: Bool
    let load: () -> Void
    @State private var nearTop = false

    func body(content: Content) -> some View {
        content
            .onScrollGeometryChange(for: Bool.self) { geometry in
                geometry.contentOffset.y + geometry.contentInsets.top < 1200
            } action: { _, near in
                nearTop = near
                if near, enabled { load() }
            }
            .onChange(of: enabled) { _, enabled in
                if enabled, nearTop { load() }
            }
            // A short page can leave the reader still near the top, with nothing to scroll past
            // to ask again. Checked once the new rows are laid out.
            .onChange(of: loading) { _, loading in
                guard !loading else { return }
                Task { @MainActor in
                    try? await Task.sleep(nanoseconds: 300_000_000)
                    if enabled, nearTop { load() }
                }
            }
    }
}
