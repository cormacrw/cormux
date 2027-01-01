import AVKit
import SwiftUI

/// The images and recordings sent with a message, as square tiles above its bubble. Every tile
/// is its final size before its thumbnail loads, so the conversation never moves under the
/// reader. A tap opens the image full screen, or plays the recording.
struct MessageMediaTiles: View {
    let media: [MessageMedia]

    private static let side: CGFloat = 80

    var body: some View {
        HStack(spacing: 6) {
            ForEach(Array(media.enumerated()), id: \.offset) { _, item in
                MessageMediaTile(item: item, side: Self.side)
            }
        }
        .frame(maxWidth: 320, alignment: .trailing)
    }
}

private struct MessageMediaTile: View {
    let item: MessageMedia
    let side: CGFloat
    @Environment(RunnerClient.self) private var client
    @Environment(\.theme) private var theme
    @State private var thumbnail: UIImage?
    @State private var open = false

    var body: some View {
        Button {
            open = true
        } label: {
            ZStack {
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .fill(item.kind == .video ? Color.black : theme.code)
                if let thumbnail {
                    Image(uiImage: thumbnail)
                        .resizable()
                        .scaledToFill()
                } else if item.kind != .video {
                    Image(systemName: "photo")
                        .foregroundStyle(theme.secondary)
                }
                if item.kind == .video {
                    Image(systemName: "play.circle.fill")
                        .font(.system(size: 28))
                        .symbolRenderingMode(.palette)
                        .foregroundStyle(.white, .black.opacity(0.45))
                }
            }
            .frame(width: side, height: side)
            .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
            .overlay {
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .strokeBorder(Color(uiColor: .separator))
            }
        }
        .buttonStyle(.plain)
        .accessibilityLabel(item.name)
        .accessibilityHint(item.kind == .video ? "Plays the recording" : "Shows it full screen")
        .fullScreenCover(isPresented: $open) {
            MessageMediaViewer(item: item)
        }
        .task(id: "\(item.thumbnailFile ?? "")|\(client.link == .connected)") { await load() }
    }

    private func load() async {
        guard thumbnail == nil, let file = item.thumbnailFile, let api = client.api,
              let data = await client.media.fileData(name: file, api: api),
              let decoded = await ImageDecoding.filling(data, side: Int((side * 3).rounded(.up)))
        else { return }
        thumbnail = decoded
    }
}

/// A sent image full screen, or a sent recording playing.
private struct MessageMediaViewer: View {
    let item: MessageMedia
    @Environment(RunnerClient.self) private var client
    @Environment(\.dismiss) private var dismiss
    @State private var image: UIImage?
    @State private var player: AVPlayer?
    @State private var failed = false

    var body: some View {
        Group {
            if let image {
                ImageViewer(image: image, title: item.name)
            } else {
                NavigationStack {
                    ZStack {
                        Color.black.ignoresSafeArea()
                        if let player {
                            VideoPlayer(player: player)
                        } else if failed {
                            Label(
                                client.link == .connected
                                    ? "Couldn’t load \(item.name)"
                                    : "\(item.name) loads when your Mac is reachable",
                                systemImage: item.kind == .video ? "film" : "photo"
                            )
                            .font(.footnote)
                            .foregroundStyle(.white.opacity(0.7))
                        } else {
                            ProgressView().tint(.white)
                        }
                    }
                    .navigationTitle(item.name)
                    .navigationBarTitleDisplayMode(.inline)
                    .toolbar {
                        ToolbarItem(placement: .cancellationAction) {
                            Button("Done") { dismiss() }
                        }
                    }
                    .toolbarBackground(.visible, for: .navigationBar)
                }
            }
        }
        .task { await load() }
        .onDisappear { player?.pause() }
    }

    private func load() async {
        guard let api = client.api else {
            failed = true
            return
        }
        switch item.kind {
        case .video:
            guard let url = api.mediaURLWithToken(path: item.runnerPath) else {
                failed = true
                return
            }
            let player = AVPlayer(url: url)
            self.player = player
            player.play()
        default:
            guard let data = try? await api.mediaData(path: item.runnerPath),
                  let decoded = UIImage(data: data)
            else {
                failed = true
                return
            }
            image = decoded
        }
    }
}
