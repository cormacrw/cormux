import PhotosUI
import SwiftUI

/// A photo picked for a message, ready to send as base64.
struct ComposerPhoto: Identifiable, Equatable {
    let id = UUID()
    var name: String
    var data: Data
    var thumbnail: UIImage

    var attachment: PromptAttachment {
        PromptAttachment(name: name, dataBase64: data.base64EncodedString())
    }

    /// Photos are re-encoded as JPEG no wider than 2048 points: a phone's originals are large,
    /// and often HEIC, which the agent's tools may not read.
    static func load(_ item: PhotosPickerItem, index: Int) async -> ComposerPhoto? {
        guard let raw = try? await item.loadTransferable(type: Data.self),
              let image = UIImage(data: raw)
        else { return nil }
        let longest = max(image.size.width, image.size.height)
        let scale = min(1, 2048 / max(longest, 1))
        let size = CGSize(width: image.size.width * scale, height: image.size.height * scale)
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let resized = UIGraphicsImageRenderer(size: size, format: format).image { _ in
            image.draw(in: CGRect(origin: .zero, size: size))
        }
        guard let data = resized.jpegData(compressionQuality: 0.82) else { return nil }
        let thumb = resized.preparingThumbnail(of: CGSize(width: 160, height: 160)) ?? resized
        return ComposerPhoto(name: "photo-\(index + 1).jpg", data: data, thumbnail: thumb)
    }
}

extension View {
    /// Reads each photo picked into `photos`, then empties the picker for the next pick.
    func loadsPhotos(from picks: Binding<[PhotosPickerItem]>, into photos: Binding<[ComposerPhoto]>) -> some View {
        onChange(of: picks.wrappedValue) { _, items in
            guard !items.isEmpty else { return }
            Task {
                var loaded = photos.wrappedValue
                for item in items {
                    if let photo = await ComposerPhoto.load(item, index: loaded.count) { loaded.append(photo) }
                }
                photos.wrappedValue = loaded
                picks.wrappedValue = []
            }
        }
    }
}

/// The round arrow that sends what is in a message field.
struct SendButton: View {
    let label: String
    let enabled: Bool
    let action: () -> Void
    @Environment(\.theme) private var theme

    var body: some View {
        Button(action: action) {
            Image(systemName: "arrow.up")
                .font(.body.weight(.bold))
                .foregroundStyle(enabled ? Color.white : theme.secondary)
                .frame(width: 36, height: 36)
                .background(enabled ? AnyShapeStyle(theme.fill) : AnyShapeStyle(.quaternary), in: Circle())
        }
        .disabled(!enabled)
        .accessibilityLabel(label)
    }
}

/// The strip of picked photos above a message field.
struct PhotoStrip: View {
    @Binding var photos: [ComposerPhoto]

    var body: some View {
        if !photos.isEmpty {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(photos) { photo in
                        Image(uiImage: photo.thumbnail)
                            .resizable()
                            .scaledToFill()
                            .frame(width: 64, height: 64)
                            .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                            .overlay(alignment: .topTrailing) {
                                Button {
                                    photos.removeAll { $0.id == photo.id }
                                } label: {
                                    Image(systemName: "xmark.circle.fill")
                                        .symbolRenderingMode(.palette)
                                        .foregroundStyle(.white, .black.opacity(0.6))
                                        .font(.title3)
                                }
                                .offset(x: 6, y: -6)
                                .accessibilityLabel("Remove \(photo.name)")
                            }
                    }
                }
                .padding(.top, 8)
                .padding(.horizontal, 4)
            }
        }
    }
}

/// Bangs saved on the Mac, offered while the last word typed starts with `!`.
struct BangSuggestions: View {
    @Binding var text: String
    let bangs: [Bang]

    private var matches: (prefix: Substring, found: [Bang])? {
        guard !bangs.isEmpty,
              let word = text.split(separator: " ", omittingEmptySubsequences: false).last
                ?? text[...].split(separator: "\n").last,
              word.hasPrefix("!"), !word.contains("\n")
        else { return nil }
        let needle = word.dropFirst().lowercased()
        let starts = bangs.filter { $0.name.lowercased().hasPrefix(needle) }
        let rest = bangs.filter { !$0.name.lowercased().hasPrefix(needle) && $0.name.lowercased().contains(needle) }
        let found = starts + rest
        return found.isEmpty ? nil : (word, found)
    }

    var body: some View {
        if let matches {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(matches.found.prefix(5)) { bang in
                    Button {
                        text = String(text.dropLast(matches.prefix.count)) + bang.prompt
                    } label: {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("!\(bang.name)").font(.subheadline.monospaced())
                            Text(bang.prompt)
                                .font(.footnote)
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 16)
                        .padding(.vertical, 8)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.vertical, 6)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
            .accessibilityLabel("Bangs")
        }
    }
}

/// The message field under a conversation: photos, a send button, and stop while the agent works.
struct Composer: View {
    let store: ThreadStore
    let summary: ThreadSummary?
    var onSent: () -> Void
    @Environment(RunnerClient.self) private var client
    @Environment(\.theme) private var theme
    @State private var draft = ""
    @State private var picks: [PhotosPickerItem] = []
    @State private var photos: [ComposerPhoto] = []
    @State private var sending = false
    @State private var failure: String?
    @FocusState private var focused: Bool
    /// The message just sent, for the moment after: the keyboard can commit an autocorrection
    /// after the field is cleared, which writes the sent words back into it.
    @State private var justSent: (text: String, until: Date)?

    private var text: String { draft.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var working: Bool { summary?.status.isWorking ?? false }
    private var canSend: Bool { (!text.isEmpty || !photos.isEmpty) && !sending && client.link == .connected }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            BangSuggestions(text: $draft, bangs: client.home?.bangs ?? [])
            HStack(alignment: .bottom, spacing: 8) {
                PhotosPicker(selection: $picks, maxSelectionCount: 6, matching: .images) {
                    Image(systemName: "plus")
                        .font(.body.weight(.semibold))
                        .frame(width: 44, height: 44)
                        .glass(in: Circle(), interactive: true)
                }
                .accessibilityLabel("Attach photos")

                VStack(alignment: .leading, spacing: 0) {
                    PhotoStrip(photos: $photos)
                    HStack(alignment: .bottom, spacing: 8) {
                        TextField(
                            "Message \(EngineName.display(summary?.engine ?? "the agent"))",
                            text: $draft,
                            axis: .vertical
                        )
                        .lineLimit(1...7)
                        .focused($focused)
                        .padding(.vertical, 7)

                        if working && text.isEmpty && photos.isEmpty {
                            Button {
                                stop()
                            } label: {
                                Image(systemName: "stop.fill")
                                    .font(.subheadline)
                                    .foregroundStyle(Color(uiColor: .systemBackground))
                                    .frame(width: 36, height: 36)
                                    .background(Color.primary, in: Circle())
                            }
                            .accessibilityLabel("Stop the agent")
                        } else {
                            SendButton(label: "Send", enabled: canSend, action: send)
                        }
                    }
                }
                .padding(.leading, 16)
                .padding(.trailing, 6)
                .padding(.vertical, 4)
                .glass(in: RoundedRectangle(cornerRadius: 24, style: .continuous))
            }
        }
        .padding(.horizontal, 12)
        .padding(.top, 6)
        .padding(.bottom, 8)
        .onChange(of: draft) { _, now in
            guard let justSent, !now.isEmpty else { return }
            if Date() > justSent.until {
                self.justSent = nil
            } else if Self.isEcho(now, of: justSent.text) {
                draft = ""
            }
        }
        .loadsPhotos(from: $picks, into: $photos)
        .failureAlert($failure, title: "Couldn’t send")
    }

    private func send() {
        guard canSend else { return }
        let message = text
        let attachments = photos
        sending = true
        // Dictation can finish well after the tap, so the window is generous.
        justSent = (message, Date().addingTimeInterval(1.5))
        draft = ""
        photos = []
        Task {
            do {
                try await store.send(text: message, attachments: attachments.map(\.attachment))
                onSent()
            } catch {
                // Nothing was sent: the words go back in the field, and aren't an echo.
                justSent = nil
                draft = message
                photos = attachments
                failure = error.localizedDescription
            }
            sending = false
        }
    }

    /// Whether text that turned up in the field right after a send is the sent message coming
    /// back, perhaps with its last word corrected, and not something newly typed.
    static func isEcho(_ text: String, of sent: String) -> Bool {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let sent = sent.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !text.isEmpty, !sent.isEmpty else { return false }
        if text == sent { return true }
        // The whole message back, perhaps with a word corrected.
        let shared = text.commonPrefix(with: sent).count
        if text.count > 3 && shared >= min(sent.count, text.count) / 2 { return true }
        // Only the last word back: the keyboard committing the autocorrection it had pending.
        guard !text.contains(where: \.isWhitespace),
              let last = sent.split(whereSeparator: \.isWhitespace).last
        else { return false }
        let word = last.trimmingCharacters(in: .punctuationCharacters)
        let bare = text.trimmingCharacters(in: .punctuationCharacters)
        guard !bare.isEmpty, !word.isEmpty else { return false }
        return bare == word || (bare.count > 1 && editDistance(bare, word) <= max(1, word.count / 3))
    }

    /// How many letters must be added, removed or changed to turn one word into the other.
    static func editDistance(_ a: String, _ b: String) -> Int {
        let a = Array(a), b = Array(b)
        guard !a.isEmpty else { return b.count }
        guard !b.isEmpty else { return a.count }
        var row = Array(0...b.count)
        for i in 1...a.count {
            var diagonal = row[0]
            row[0] = i
            for j in 1...b.count {
                let above = row[j]
                row[j] = min(above + 1, row[j - 1] + 1, diagonal + (a[i - 1] == b[j - 1] ? 0 : 1))
                diagonal = above
            }
        }
        return row[b.count]
    }

    private func stop() {
        Task {
            do {
                try await client.stop(threadId: store.threadId)
            } catch {
                failure = error.localizedDescription
            }
        }
    }
}
