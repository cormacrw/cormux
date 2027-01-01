import SwiftUI
import UIKit

/// The PR icon the Mac's thread rows show: Lucide's git-pull-request, its draft, and the
/// approved one Cormux draws, in the same colours.
struct PrMark: View {
    let pr: ThreadPr
    var size: CGFloat = 14
    @Environment(\.theme) private var theme

    private var color: Color {
        switch pr.state {
        case .draft: return theme.secondary
        // Tailwind's emerald-500, the desktop's open and approved colour.
        case .open, .approved: return Color(red: 0x10 / 255, green: 0xB9 / 255, blue: 0x81 / 255)
        }
    }

    var body: some View {
        PrGlyph(state: pr.state)
            .stroke(color, style: StrokeStyle(lineWidth: 2 * size / 24, lineCap: .round, lineJoin: .round))
            .frame(width: size, height: size)
            .accessibilityElement()
            .accessibilityLabel(pr.label)
    }
}

/// Lucide's git-pull-request in grey, for a PR whose state the phone doesn't know, such as one an
/// agent attached to its thread.
struct PrOutline: View {
    var size: CGFloat = 14
    @Environment(\.theme) private var theme

    var body: some View {
        PrGlyph(state: .open)
            .stroke(theme.secondary, style: StrokeStyle(lineWidth: 2 * size / 24, lineCap: .round, lineJoin: .round))
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}

/// Lucide's paths on its 24-point grid, scaled to the frame.
private struct PrGlyph: Shape {
    let state: ThreadPr.State

    func path(in rect: CGRect) -> Path {
        // A quarter circle as a cubic, the usual 0.5523 handle.
        let k: CGFloat = 0.5523
        var p = Path()
        func circle(_ x: CGFloat, _ y: CGFloat) {
            p.addEllipse(in: CGRect(x: x - 3, y: y - 3, width: 6, height: 6))
        }
        func line(_ x1: CGFloat, _ y1: CGFloat, _ x2: CGFloat, _ y2: CGFloat) {
            p.move(to: CGPoint(x: x1, y: y1))
            p.addLine(to: CGPoint(x: x2, y: y2))
        }
        // The base branch: a dot with a line down from it.
        circle(6, 6)
        line(6, 9, 6, 21)
        switch state {
        case .open:
            circle(18, 18)
            // M13 6h3a2 2 0 0 1 2 2v7
            p.move(to: CGPoint(x: 13, y: 6))
            p.addLine(to: CGPoint(x: 16, y: 6))
            p.addCurve(to: CGPoint(x: 18, y: 8), control1: CGPoint(x: 16 + 2 * k, y: 6), control2: CGPoint(x: 18, y: 8 - 2 * k))
            p.addLine(to: CGPoint(x: 18, y: 15))
        case .draft:
            circle(18, 18)
            line(18, 6, 18, 5)
            line(18, 11, 18, 10)
        case .approved:
            // M13 6h3a2 2 0 0 1 2 2v4, then the check m15 18 2 2 4-4
            p.move(to: CGPoint(x: 13, y: 6))
            p.addLine(to: CGPoint(x: 16, y: 6))
            p.addCurve(to: CGPoint(x: 18, y: 8), control1: CGPoint(x: 16 + 2 * k, y: 6), control2: CGPoint(x: 18, y: 8 - 2 * k))
            p.addLine(to: CGPoint(x: 18, y: 12))
            p.move(to: CGPoint(x: 15, y: 18))
            p.addLine(to: CGPoint(x: 17, y: 20))
            p.addLine(to: CGPoint(x: 21, y: 16))
        }
        let scale = min(rect.width, rect.height) / 24
        return p.applying(CGAffineTransform(scaleX: scale, y: scale).translatedBy(x: rect.minX / scale, y: rect.minY / scale))
    }
}

enum AppLink {
    /// Opens a link in the app that claims it (GitHub, Linear, Notion) when one is installed, and
    /// in Safari when none is.
    @MainActor
    static func open(_ url: URL) {
        UIApplication.shared.open(url, options: [.universalLinksOnly: true]) { opened in
            if !opened { UIApplication.shared.open(url) }
        }
    }
}
