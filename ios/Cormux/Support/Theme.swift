import SwiftUI
import UIKit

/// The eight colour themes of the design. Neutral is the system's own colours; the others tint
/// the backgrounds. The design gives the light values; the dark ones are derived from each
/// theme's fill, since the design has no dark variant.
enum AppTheme: String, CaseIterable, Identifiable {
    case neutral, blue, violet, pink, red, orange, green, teal

    var id: String { rawValue }
    var name: String { rawValue.capitalized }

    private struct Light {
        var top: UInt32, bottom: UInt32, cell: UInt32, secondary: UInt32
        var tint: UInt32, fill: UInt32, code: UInt32, bubble: UInt32
    }

    private var light: Light {
        switch self {
        case .neutral: return Light(top: 0xf1f2f7, bottom: 0xf1f2f7, cell: 0xffffff, secondary: 0x66666c, tint: 0x0a63d1, fill: 0x0a63d1, code: 0xf1f2f7, bubble: 0xe9e9ee)
        case .blue: return Light(top: 0xdae7fe, bottom: 0xbad1fa, cell: 0xf0f5fe, secondary: 0x435577, tint: 0x154fc3, fill: 0x1f5ed9, code: 0xeaf1fe, bubble: 0xe2ecfe)
        case .violet: return Light(top: 0xe6e2fe, bottom: 0xd2c9f7, cell: 0xf5f3fe, secondary: 0x564f74, tint: 0x653cbd, fill: 0x7046cf, code: 0xf1eefd, bubble: 0xece8fc)
        case .pink: return Light(top: 0xfedaed, bottom: 0xefbfdb, cell: 0xfdf1f7, secondary: 0x6d485d, tint: 0xa01675, fill: 0xb12083, code: 0xfbebf4, bubble: 0xfae3f0)
        case .red: return Light(top: 0xf6e0df, bottom: 0xe5c9c7, cell: 0xfaf3f3, secondary: 0x654f4e, tint: 0xb00727, fill: 0xc2152f, code: 0xf8eeed, bubble: 0xf5e8e7)
        case .orange: return Light(top: 0xf5e2d8, bottom: 0xe4cbbd, cell: 0xfaf4f0, secondary: 0x635147, tint: 0x8f4100, fill: 0xa54b00, code: 0xf8efea, bubble: 0xf5e9e2)
        case .green: return Light(top: 0xddeae1, bottom: 0xc5d6ca, cell: 0xf2f6f3, secondary: 0x4c5950, tint: 0x036639, fill: 0x027e47, code: 0xedf3ee, bubble: 0xe6eee8)
        case .teal: return Light(top: 0xbbf1f4, bottom: 0x7ddee2, cell: 0xe3f8f9, secondary: 0x255f62, tint: 0x026266, fill: 0x02787d, code: 0xd7f6f7, bubble: 0xc9f2f4)
        }
    }

    private func dynamic(_ lightHex: UInt32, dark: UIColor) -> Color {
        Color(light: UIColor(hex: lightHex), dark: dark)
    }

    /// The fill, mixed towards black or white: how the dark values are made.
    private func shade(_ amount: CGFloat, towards other: UIColor = .black) -> UIColor {
        UIColor(hex: light.fill).mixed(with: other, amount: amount)
    }

    var tint: Color {
        self == .neutral
            ? dynamic(light.tint, dark: UIColor(hex: 0x4c9bff))
            : dynamic(light.tint, dark: shade(0.5, towards: .white))
    }

    /// Behind a button that carries white text. Dark mode lifts it only a little: at 12% Green
    /// and Teal fell below WCAG AA (4.5:1) against white; at 5% every theme clears 4.7:1.
    var fill: Color {
        self == .neutral
            ? dynamic(light.fill, dark: UIColor(hex: 0x2f7fe6))
            : dynamic(light.fill, dark: shade(0.05, towards: .white))
    }

    var secondary: Color {
        self == .neutral ? Color(uiColor: .secondaryLabel) : dynamic(light.secondary, dark: shade(0.62, towards: .white))
    }

    /// Behind lists.
    var grouped: LinearGradient {
        gradient(top: backgroundTop, bottom: backgroundBottom)
    }

    /// Behind a conversation. The design keeps it white in Neutral and tinted otherwise.
    var page: LinearGradient {
        self == .neutral
            ? gradient(top: Color(uiColor: .systemBackground), bottom: Color(uiColor: .systemBackground))
            : grouped
    }

    /// The colour a conversation's background ends on, which text fades into behind the composer.
    var pageEnd: Color {
        self == .neutral ? Color(uiColor: .systemBackground) : backgroundBottom
    }

    private func gradient(top: Color, bottom: Color) -> LinearGradient {
        LinearGradient(colors: [top, bottom], startPoint: .top, endPoint: .bottom)
    }

    var backgroundTop: Color {
        self == .neutral ? Color(uiColor: .systemGroupedBackground) : dynamic(light.top, dark: shade(0.86))
    }

    var backgroundBottom: Color {
        self == .neutral ? Color(uiColor: .systemGroupedBackground) : dynamic(light.bottom, dark: shade(0.92))
    }

    var cell: Color {
        self == .neutral ? Color(uiColor: .secondarySystemGroupedBackground) : dynamic(light.cell, dark: shade(0.78))
    }

    var code: Color {
        self == .neutral ? Color(uiColor: .secondarySystemBackground) : dynamic(light.code, dark: shade(0.74))
    }

    var bubble: Color {
        self == .neutral ? dynamic(light.bubble, dark: UIColor(hex: 0x2c2c2e)) : dynamic(light.bubble, dark: shade(0.68))
    }

    /// Behind an approval or question card.
    var attention: Color {
        dynamic(0xfff3e2, dark: UIColor(hex: 0xff9500).withAlphaComponent(0.2))
    }

    /// A row in the list that wants approving.
    var attentionCell: Color {
        dynamic(0xfffaf2, dark: UIColor(hex: 0xff9500).withAlphaComponent(0.13))
    }

    var attentionText: Color {
        dynamic(0xa34a00, dark: UIColor(hex: 0xffb340))
    }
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

    func mixed(with other: UIColor, amount: CGFloat) -> UIColor {
        var r1: CGFloat = 0, g1: CGFloat = 0, b1: CGFloat = 0, a1: CGFloat = 0
        var r2: CGFloat = 0, g2: CGFloat = 0, b2: CGFloat = 0, a2: CGFloat = 0
        getRed(&r1, green: &g1, blue: &b1, alpha: &a1)
        other.getRed(&r2, green: &g2, blue: &b2, alpha: &a2)
        return UIColor(
            red: r1 + (r2 - r1) * amount,
            green: g1 + (g2 - g1) * amount,
            blue: b1 + (b2 - b1) * amount,
            alpha: 1
        )
    }
}

private struct ThemeKey: EnvironmentKey {
    static let defaultValue = AppTheme.neutral
}

extension EnvironmentValues {
    var theme: AppTheme {
        get { self[ThemeKey.self] }
        set { self[ThemeKey.self] = newValue }
    }
}

/// The keys the app keeps in app storage, in one place.
enum Prefs {
    static let theme = "theme"
    static let workingOpen = "workingOpen"
    static let snoozedOpen = "snoozedOpen"
    static let faceIDToApprove = "faceIDToApprove"
    static let showBanners = "showBanners"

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
