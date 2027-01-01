import MarkdownUI
import SwiftUI

/// A reply block, drawn the way the desktop's `ReplyBlock.svelte` draws it.
struct ReplyBlockView: View {
    let block: ReplyBlock

    var body: some View {
        switch block {
        case .diff(let diff): DiffBlockView(diff: diff)
        case .mermaid(let source): WebBlockView(kind: .mermaid, source: source)
        case .chart(let spec): ChartBlockView(spec: spec)
        case .json(let value): JSONBlockView(value: value)
        case .run(let run): RunSummaryView(run: run)
        case .math(let tex): WebBlockView(kind: .math, source: tex)
        case .htmlPreview(let source): HtmlPreviewView(source: source)
        }
    }
}

/// The rounded tile every block sits on, the same as a code block's.
struct BlockCard<Content: View>: View {
    var padding: CGFloat = 14
    @ViewBuilder var content: Content

    var body: some View {
        content
            .padding(padding)
            .blockSurface()
    }
}

/// The tile itself, for a block that pads its own rows.
private struct BlockSurface: ViewModifier {
    @Environment(\.theme) private var theme

    func body(content: Content) -> some View {
        content
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(theme.code, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
    }
}

extension View {
    func blockSurface() -> some View {
        modifier(BlockSurface())
    }
}

/// A block's source as the code block it would have been, for when it can't be drawn.
struct CodeFallback: View {
    let language: String
    let source: String
    @Environment(\.theme) private var theme
    @ScaledMetric(relativeTo: .body) private var bodySize: CGFloat = 17

    var body: some View {
        // A fence longer than any run of backticks in the source, so the source can't close it.
        let longest = source.split(whereSeparator: { $0 != "`" }).map(\.count).max() ?? 0
        let fence = String(repeating: "`", count: max(3, longest + 1))
        Markdown("\(fence)\(language)\n\(source)\n\(fence)\n")
            .markdownTheme(ReplyView.markdownTheme(theme, size: bodySize))
            .textSelection(.enabled)
    }
}

/// The desktop's `--viz-1` … `--viz-5`, light and dark.
enum ChartPalette {
    private static let light: [UInt32] = [0x3b82f6, 0x10a37f, 0xe0912f, 0xd6455d, 0x8b5cf6]
    private static let dark: [UInt32] = [0x4b8df8, 0x18a883, 0xc98424, 0xe4568a, 0x9670f2]

    static func color(_ index: Int) -> Color {
        let at = index % light.count
        return Color(light: UIColor(hex: light[at]), dark: UIColor(hex: dark[at]))
    }
}

/// A mermaid diagram or display math, drawn by `WebBlockRenderer` and shown as a picture.
struct WebBlockView: View {
    let kind: WebBlockRenderer.Kind
    let source: String
    @Environment(\.theme) private var theme
    @Environment(\.colorScheme) private var colorScheme
    @ScaledMetric(relativeTo: .body) private var bodySize: CGFloat = 17
    @State private var width: CGFloat = 0
    @State private var outcome: WebBlockRenderer.Outcome?
    @State private var zoomed = false

    private static let padding: CGFloat = 14

    private var request: WebBlockRenderer.Request? {
        let inner = Int(width - Self.padding * 2)
        guard inner > 40 else { return nil }
        let traits = UITraitCollection(userInterfaceStyle: colorScheme == .dark ? .dark : .light)
        return WebBlockRenderer.Request(
            kind: kind,
            source: source,
            dark: colorScheme == .dark,
            width: inner,
            fontSize: Int(bodySize.rounded()),
            background: Self.css(UIColor(theme.code).resolvedColor(with: traits)),
            color: Self.css(UIColor.label.resolvedColor(with: traits))
        )
    }

    var body: some View {
        content
            .frame(maxWidth: .infinity, alignment: .leading)
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
            .task(id: request) {
                guard let request else { return }
                if let known = WebBlockRenderer.shared.cached(request) {
                    outcome = known
                    return
                }
                outcome = await WebBlockRenderer.shared.render(request)
            }
    }

    @ViewBuilder
    private var content: some View {
        switch outcome {
        case .failed:
            CodeFallback(language: kind == .mermaid ? "mermaid" : "math", source: source)
        case .drawn(let image):
            BlockCard(padding: Self.padding) {
                picture(image)
            }
        case nil:
            BlockCard(padding: Self.padding) {
                ProgressView()
                    .frame(maxWidth: .infinity)
                    .frame(height: placeholderHeight)
            }
            .accessibilityLabel(kind == .mermaid ? "Drawing the diagram" : "Drawing the formula")
        }
    }

    /// The height the picture will be drawn at, when it has been drawn before and let go;
    /// otherwise a guess.
    private var placeholderHeight: CGFloat {
        guard let request, let size = WebBlockRenderer.shared.drawnSize(request), size.width > 0 else {
            return kind == .mermaid ? 160 : 56
        }
        switch kind {
        case .mermaid:
            // Drawn to fit: no wider than itself or the card.
            let inner = width - Self.padding * 2
            return size.width > inner ? size.height * inner / size.width : size.height
        case .math:
            return size.height
        }
    }

    @ViewBuilder
    private func picture(_ image: UIImage) -> some View {
        switch kind {
        case .mermaid:
            Button {
                zoomed = true
            } label: {
                Image(uiImage: image)
                    .resizable()
                    .scaledToFit()
                    .frame(maxWidth: image.size.width)
                    .frame(maxWidth: .infinity)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Diagram")
            .accessibilityHint("Shows it full screen")
            .fullScreenCover(isPresented: $zoomed) {
                ImageViewer(image: image, title: "Diagram", background: Color(uiColor: .systemBackground))
            }
        case .math:
            // Math is as wide as it is; a long formula scrolls rather than shrinks.
            Group {
                if image.size.width <= width - Self.padding * 2 {
                    Image(uiImage: image)
                        .frame(maxWidth: .infinity)
                } else {
                    ScrollView(.horizontal, showsIndicators: false) {
                        Image(uiImage: image)
                    }
                }
            }
            .accessibilityElement()
            .accessibilityLabel(source)
        }
    }

    static func css(_ color: UIColor) -> String {
        var red: CGFloat = 0, green: CGFloat = 0, blue: CGFloat = 0, alpha: CGFloat = 0
        color.getRed(&red, green: &green, blue: &blue, alpha: &alpha)
        func byte(_ value: CGFloat) -> Int { Int((min(max(value, 0), 1) * 255).rounded()) }
        return "rgb(\(byte(red)), \(byte(green)), \(byte(blue)))"
    }
}
