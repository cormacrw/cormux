import AVKit
import MarkdownUI
import SwiftUI

/// An agent's reply: Markdown, with the local images and recordings it references shown in
/// place. The text is untrusted. Nothing in it is executed or opened on its own; a link opens
/// in Safari when tapped, and only if it is a web link.
struct ReplyView: View {
    let text: String
    var streaming = false
    var workdir: String?
    /// Written on the way to the answer: muted and italic, so the turn's final reply stands
    /// out. Colour and slant only, never size, so the row keeps its height when it turns into one.
    var progress = false
    @Environment(\.theme) private var theme
    @ScaledMetric(relativeTo: .body) private var bodySize: CGFloat = 17

    var body: some View {
        let segments = ReplyParser.parseCached(text, streaming: streaming)
        let markdownTheme = Self.markdownTheme(theme, size: bodySize, progress: progress)
        VStack(alignment: .leading, spacing: 12) {
            ForEach(Array(segments.enumerated()), id: \.offset) { _, segment in
                switch segment {
                case .markdown(let markdown):
                    Markdown(markdown)
                        .markdownTheme(markdownTheme)
                        .markdownImageProvider(RunnerImageProvider(workdir: workdir))
                        .markdownInlineImageProvider(NoInlineImages())
                        .textSelection(.enabled)
                case .media(let reference):
                    MediaView(reference: reference, workdir: workdir)
                case .block(let block):
                    ReplyBlockView(block: block)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .environment(\.openURL, OpenURLAction { url in
            // Web links go to Safari. Any other scheme in agent output is dropped.
            url.isWebLink ? .systemAction : .discarded
        })
    }

    private struct ThemeKey: Hashable {
        var theme: Accent
        var size: CGFloat
        var progress: Bool
    }

    @MainActor private static var themes: [ThemeKey: Theme] = [:]

    /// The reply's Markdown theme, built once per accent and text size rather than for every
    /// stretch of prose each time a reply is drawn. Its colours adapt to light and dark
    /// themselves, so the scheme isn't part of the key.
    @MainActor static func markdownTheme(_ theme: Accent, size: CGFloat, progress: Bool = false) -> Theme {
        let key = ThemeKey(theme: theme, size: size, progress: progress)
        if let built = themes[key] { return built }
        let built = buildMarkdownTheme(theme, size: size, progress: progress)
        themes[key] = built
        return built
    }

    static func buildMarkdownTheme(_ theme: Accent, size: CGFloat, progress: Bool = false) -> Theme {
        Theme.gitHub
            .text {
                FontSize(size)
                if progress {
                    FontStyle(.italic)
                    ForegroundColor(theme.secondary)
                }
            }
            .link {
                ForegroundColor(progress ? theme.secondary : theme.tint)
            }
            .code {
                FontFamilyVariant(.monospaced)
                FontSize(.em(0.88))
                BackgroundColor(theme.code)
                if progress {
                    FontStyle(.normal)
                }
            }
            .codeBlock { configuration in
                ScrollView(.horizontal, showsIndicators: false) {
                    configuration.label
                        .fixedSize(horizontal: false, vertical: true)
                        .relativeLineSpacing(.em(0.2))
                        .markdownTextStyle {
                            FontFamilyVariant(.monospaced)
                            FontSize(.em(0.8))
                        }
                        .padding(.horizontal, 14)
                        .padding(.vertical, 12)
                }
                .background(theme.code, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                .markdownMargin(top: 0, bottom: 14)
            }
            .table { configuration in
                ScrollView(.horizontal, showsIndicators: false) {
                    configuration.label
                        .fixedSize(horizontal: true, vertical: true)
                        .markdownTableBorderStyle(.init(color: Color(uiColor: .separator)))
                        .markdownTableBackgroundStyle(.alternatingRows(Color.clear, theme.code.opacity(0.6)))
                }
                .markdownMargin(top: 0, bottom: 14)
            }
    }
}

/// Images a reply holds inside a list, table or quote. A local one is asked of the Mac; a
/// remote one is never loaded, only named.
private struct RunnerImageProvider: ImageProvider {
    var workdir: String?

    func makeImage(url: URL?) -> some View {
        let source = url.map { $0.absoluteString.removingPercentEncoding ?? $0.absoluteString } ?? ""
        return Group {
            if ReplyParser.mediaKind(forSource: source) == .image {
                MediaView(
                    reference: MediaReference(source: source, alt: "", kind: .image),
                    workdir: workdir
                )
            } else if let url, url.isWebLink {
                Link(destination: url) {
                    Label(url.host ?? "Image", systemImage: "photo")
                        .font(.subheadline)
                }
            } else {
                Label("Image", systemImage: "photo")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
        }
    }
}

private struct NoInlineImages: InlineImageProvider {
    func image(with url: URL, label: String) async throws -> Image {
        throw URLError(.unsupportedURL)
    }
}

/// An image or recording the agent shared, resolved and loaded from the Mac with the token.
struct MediaView: View {
    let reference: MediaReference
    var workdir: String?
    @Environment(RunnerClient.self) private var client
    @Environment(\.theme) private var theme
    @State private var phase: Phase = .loading
    @State private var zoomed = false

    private enum Phase {
        case loading
        case image(UIImage)
        case video(URL, name: String)
        case missing
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            switch phase {
            case .loading:
                placeholder { ProgressView() }
            case .image(let image):
                Button {
                    zoomed = true
                } label: {
                    Image(uiImage: image)
                        .resizable()
                        .scaledToFit()
                        .frame(maxHeight: 420)
                        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                }
                .buttonStyle(.plain)
                .accessibilityLabel(reference.alt.isEmpty ? "Image" : reference.alt)
                .accessibilityHint("Shows it full screen")
                .fullScreenCover(isPresented: $zoomed) {
                    ImageViewer(image: image, title: reference.alt)
                }
            case .video(let url, _):
                InlineVideo(url: url)
                    .aspectRatio(16 / 9, contentMode: .fit)
                    .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                    // A black tile on a black page needs an edge.
                    .overlay {
                        RoundedRectangle(cornerRadius: 14, style: .continuous)
                            .strokeBorder(Color(uiColor: .separator))
                    }
            case .missing:
                placeholder {
                    Label(
                        client.link == .connected ? "Couldn’t load \(name)" : "\(name) loads when your Mac is reachable",
                        systemImage: reference.kind == .video ? "film" : "photo"
                    )
                    .font(.footnote)
                    .foregroundStyle(theme.secondary)
                    .padding(.horizontal, 12)
                }
            }
            if !reference.alt.isEmpty {
                Text(reference.alt)
                    .font(.footnote)
                    .foregroundStyle(theme.secondary)
            }
        }
        .task(id: "\(reference.source)|\(client.link == .connected)") { await load() }
    }

    private var name: String {
        reference.source.split(separator: "/").last.map(String.init) ?? reference.source
    }

    private func placeholder<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
        RoundedRectangle(cornerRadius: 14, style: .continuous)
            .fill(theme.code)
            .frame(height: 120)
            .overlay(content: content)
    }

    private func load() async {
        if case .image = phase { return }
        if case .video = phase { return }
        guard let api = client.api,
              let media = await client.media.resolve(source: reference.source, workdir: workdir, api: api)
        else {
            phase = .missing
            return
        }
        switch media.kind {
        case .video:
            if let url = api.mediaURLWithToken(path: media.path) {
                phase = .video(url, name: media.name)
            } else {
                phase = .missing
            }
        default:
            guard let data = await client.media.imageData(media, api: api),
                  let image = await Self.decode(data)
            else {
                phase = .missing
                return
            }
            phase = .image(image)
        }
    }

    /// Decoded off the main actor, and no larger than a phone can show.
    nonisolated private static func decode(_ data: Data) async -> UIImage? {
        await ImageDecoding.fitting(data, maxPixelSize: 2400)
    }
}

/// A recording, which plays when the user asks it to.
private struct InlineVideo: View {
    let url: URL
    @State private var player: AVPlayer?

    var body: some View {
        ZStack {
            if let player {
                VideoPlayer(player: player)
            } else {
                Rectangle().fill(.black)
                Button {
                    let player = AVPlayer(url: url)
                    self.player = player
                    player.play()
                } label: {
                    Image(systemName: "play.circle.fill")
                        .font(.system(size: 56))
                        .symbolRenderingMode(.palette)
                        .foregroundStyle(.white, .white.opacity(0.25))
                }
                .accessibilityLabel("Play the recording")
            }
        }
        .onDisappear { player?.pause() }
    }
}

struct ImageViewer: View {
    let image: UIImage
    let title: String
    /// Black for a photo; a diagram drawn for the page's own colours keeps them.
    var background = Color.black
    @Environment(\.dismiss) private var dismiss
    @State private var scale: CGFloat = 1
    @GestureState private var pinch: CGFloat = 1

    var body: some View {
        NavigationStack {
            Image(uiImage: image)
                .resizable()
                .scaledToFit()
                .scaleEffect(max(1, scale * pinch))
                .gesture(
                    MagnifyGesture()
                        .updating($pinch) { value, state, _ in state = value.magnification }
                        .onEnded { value in scale = min(max(1, scale * value.magnification), 5) }
                )
                .onTapGesture(count: 2) { withAnimation { scale = scale > 1 ? 1 : 2.5 } }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(background.ignoresSafeArea())
                .navigationTitle(title)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Done") { dismiss() }
                    }
                    ToolbarItem(placement: .primaryAction) {
                        ShareLink(item: Image(uiImage: image), preview: SharePreview(title.isEmpty ? "Image" : title))
                    }
                }
                .toolbarBackground(.visible, for: .navigationBar)
        }
    }
}
