import Foundation

/// Media an agent shares by referencing a local file in its reply: `![after](/tmp/shot.png)`,
/// `[the flow](demo.webm)`, or a raw `<img>`/`<video>` tag. Remote sources are not media.
struct MediaReference: Equatable {
    var source: String
    var alt: String
    var kind: MediaKind
}

enum ReplySegment: Equatable {
    case markdown(String)
    case media(MediaReference)
    /// A chart, diagram, diff and the like; see `ReplyBlocks.swift`.
    case block(ReplyBlock)
}

/// A reply split into prose, the local media it references and the blocks that render as more
/// than Markdown, following the desktop's `reply/parse.ts` and `reply/media.ts`. Agent output
/// is untrusted: nothing here loads or opens anything; it only says what is where.
enum ReplyParser {
    /// `MEDIA_EXTENSIONS` in the bindings.
    static let mediaExtensions: [String: MediaKind] = [
        "gif": .image, "jpeg": .image, "jpg": .image, "png": .image, "webp": .image,
        "m4v": .video, "mov": .video, "mp4": .video, "webm": .video,
    ]

    /// How Reviewers from older builds ended their replies: findings as JSON, which the
    /// conversation never shows.
    static let findingsTag = "cormux-findings"

    /// Local means no remote scheme: an absolute path, a relative path, or a file URL.
    static func isLocalSource(_ source: String) -> Bool {
        let trimmed = source.trimmingCharacters(in: .whitespaces)
        if trimmed.isEmpty { return false }
        if trimmed.hasPrefix("file://") { return true }
        return trimmed.range(of: #"^[a-zA-Z][a-zA-Z0-9+.\-]*:"#, options: .regularExpression) == nil
    }

    static func mediaKind(forSource source: String) -> MediaKind? {
        guard isLocalSource(source) else { return nil }
        // The extension of the path, without a query or fragment.
        let path = source.split(whereSeparator: { $0 == "?" || $0 == "#" }).first.map(String.init) ?? source
        guard let dot = path.lastIndex(of: "."), !path[dot...].contains("/") else { return nil }
        return mediaExtensions[path[path.index(after: dot)...].lowercased()]
    }

    // One pass: markdown images, markdown links, and raw media tags. A source is either
    // angle-bracketed (so it may contain spaces) or a bare run.
    private static let mediaPattern = try! NSRegularExpression(
        pattern: #"!\[([^\]]*)\]\(\s*(?:<([^>]+)>|([^\s)]+))(?:\s+["'][^"']*["'])?\s*\)|(?<!!)\[([^\]]+)\]\(\s*(?:<([^>]+)>|([^\s)]+))(?:\s+["'][^"']*["'])?\s*\)|<img\b[^>]*?\bsrc\s*=\s*["']([^"']+)["'][^>]*>|<video\b[^>]*?\bsrc\s*=\s*["']([^"']+)["'][^>]*>(?:\s*</video>)?"#,
        options: [.caseInsensitive]
    )

    private static let altPattern = try! NSRegularExpression(
        pattern: #"\balt\s*=\s*["']([^"']*)["']"#, options: [.caseInsensitive]
    )

    /// Text with its local media references cut out, in order.
    static func splitMedia(_ text: String) -> [ReplySegment] {
        let whole = text as NSString
        var parts: [ReplySegment] = []
        var last = 0
        func group(_ match: NSTextCheckingResult, _ index: Int) -> String? {
            let range = match.range(at: index)
            return range.location == NSNotFound ? nil : whole.substring(with: range)
        }
        for match in mediaPattern.matches(in: text, range: NSRange(location: 0, length: whole.length)) {
            let source = group(match, 2) ?? group(match, 3) ?? group(match, 5) ?? group(match, 6)
                ?? group(match, 7) ?? group(match, 8) ?? ""
            guard let kind = mediaKind(forSource: source) else { continue }
            var alt = group(match, 1) ?? group(match, 4) ?? ""
            if group(match, 7) != nil {
                if let found = altPattern.firstCapture(in: whole.substring(with: match.range)) { alt = found }
            }
            if match.range.location > last {
                parts.append(.markdown(whole.substring(with: NSRange(location: last, length: match.range.location - last))))
            }
            parts.append(.media(MediaReference(
                source: source, alt: alt.trimmingCharacters(in: .whitespaces), kind: kind
            )))
            last = match.range.location + match.range.length
        }
        if last < whole.length { parts.append(.markdown(whole.substring(from: last))) }
        return parts
    }

    enum TagBlock: Equatable {
        /// `body` is what sat between the tags; `range` is the whole block with its tags.
        case block(range: Range<String.Index>, body: String)
        /// Still being written: everything from `start` on waits until it is closed.
        case unfinished(start: String.Index)
    }

    /// `tag-block.ts`: the block that counts is the last opening tag, and only once it is
    /// closed. Earlier ones are quotes, so they stay in the prose.
    static func findTagBlock(_ text: String, name: String, streaming: Bool) -> TagBlock? {
        let open = "<\(name)>"
        let close = "</\(name)>"
        guard let start = text.range(of: open, options: .backwards) else {
            guard streaming else { return nil }
            for length in stride(from: open.count - 1, to: 0, by: -1) where text.hasSuffix(String(open.prefix(length))) {
                return .unfinished(start: text.index(text.endIndex, offsetBy: -length))
            }
            return nil
        }
        guard let end = text.range(of: close, range: start.upperBound..<text.endIndex) else {
            return streaming ? .unfinished(start: start.lowerBound) : nil
        }
        let body = String(text[start.upperBound..<end.lowerBound]).trimmingCharacters(in: .whitespacesAndNewlines)
        return .block(range: start.lowerBound..<end.upperBound, body: stripCodeFence(body))
    }

    /// Agents often wrap JSON in a ```json fence even when asked not to.
    private static func stripCodeFence(_ body: String) -> String {
        guard body.hasPrefix("```") else { return body }
        var rest = body.split(separator: "\n", omittingEmptySubsequences: false).dropFirst().joined(separator: "\n")
        if let range = rest.range(of: #"```\s*$"#, options: .regularExpression) { rest.removeSubrange(range) }
        return rest.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// The prose with the findings taken out.
    private static func takeTagBlocks(_ text: String, streaming: Bool) -> String {
        switch findTagBlock(text, name: findingsTag, streaming: streaming) {
        case nil:
            return text
        case .unfinished(let start):
            return String(text[..<start]).trimmingTrailingWhitespace()
        case .block(let range, _):
            return (String(text[..<range.lowerBound]) + String(text[range.upperBound...])).trimmingTrailingWhitespace()
        }
    }

    /// Only plain paragraphs are cut around their media. Cutting a fence, table, list or quote
    /// would leave the markdown on either side unparseable, so media there stays in the prose.
    /// A top-level fence or `$$…$$` paragraph that a block can show becomes that block, except
    /// the last one while the reply is still being written, which may not be finished.
    static func parse(_ text: String, streaming: Bool) -> [ReplySegment] {
        parseUncached(text, streaming: streaming)
    }

    private final class Parsed {
        let segments: [ReplySegment]
        init(_ segments: [ReplySegment]) { self.segments = segments }
    }

    /// Recent parses by text. A view's body runs again for reasons that leave its reply as it
    /// was, and a parse runs regexes over the whole reply, so a reply is parsed once.
    private static let cache: NSCache<NSString, Parsed> = {
        let cache = NSCache<NSString, Parsed>()
        cache.countLimit = 300
        // Charged by the reply's length, so a few long replies can't hold much memory.
        cache.totalCostLimit = 8 << 20
        return cache
    }()

    /// `parse`, kept for the next time the same text is asked for. A reply still being written
    /// is different text each time, so it isn't kept.
    static func parseCached(_ text: String, streaming: Bool) -> [ReplySegment] {
        if streaming { return parseUncached(text, streaming: true) }
        let key = text as NSString
        if let hit = cache.object(forKey: key) { return hit.segments }
        let segments = parseUncached(text, streaming: false)
        cache.setObject(Parsed(segments), forKey: key, cost: text.utf8.count)
        return segments
    }

    private static func parseUncached(_ text: String, streaming: Bool) -> [ReplySegment] {
        let prose = takeTagBlocks(text, streaming: streaming)

        var segments: [ReplySegment] = []
        func add(_ segment: ReplySegment) {
            if case .markdown(let more) = segment, case .markdown(let before)? = segments.last {
                segments[segments.count - 1] = .markdown(before + more)
            } else {
                segments.append(segment)
            }
        }
        let all = blocks(prose)
        let growing = all.lastIndex { !$0.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        for (index, block) in all.enumerated() {
            if !(streaming && index == growing), let rendered = replyBlock(block) {
                add(.block(rendered))
            } else if block.splittable {
                splitMedia(block.text).forEach(add)
            } else {
                add(.markdown(block.text))
            }
        }
        return segments.filter {
            if case .markdown(let text) = $0 { return !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
            return true
        }
    }

    private static func replyBlock(_ block: Block) -> ReplyBlock? {
        if let fence = block.fence { return ReplyBlock.fenced(language: fence.language, body: fence.body) }
        if block.splittable { return ReplyBlock.displayMath(paragraph: block.text).map(ReplyBlock.math) }
        return nil
    }

    private struct Fence {
        /// The info string's first word, lowercased; empty for a bare fence.
        var language: String
        var body: String
    }

    private struct Block {
        var text: String
        var splittable: Bool
        /// A closed fence at the start of a line. One inside a list or quote is indented or
        /// marked, so it stays code in the prose, as on the desktop.
        var fence: Fence?
    }

    /// Top-level blocks, split on blank lines, with a fenced block kept whole.
    private static func blocks(_ text: String) -> [Block] {
        var blocks: [Block] = []
        var current: [Substring] = []
        var fence: String?

        func flush(closedFence: Bool = false) {
            guard !current.isEmpty else { return }
            let body = current.joined(separator: "\n") + "\n"
            var block = Block(text: body, splittable: !closedFence && isParagraph(current))
            if closedFence, let first = current.first, first.hasPrefix("```") || first.hasPrefix("~~~") {
                let info = first.drop(while: { $0 == first.first }).trimmingCharacters(in: .whitespaces)
                block.fence = Fence(
                    language: info.split(whereSeparator: \.isWhitespace).first.map { $0.lowercased() } ?? "",
                    body: current.dropFirst().dropLast().joined(separator: "\n")
                )
            }
            blocks.append(block)
            current.removeAll()
        }

        for line in text.split(separator: "\n", omittingEmptySubsequences: false) {
            let trimmed = line.drop(while: { $0 == " " })
            if let open = fence {
                current.append(line)
                if trimmed.hasPrefix(open), trimmed.allSatisfy({ $0 == open.first || $0 == " " }) {
                    fence = nil
                    flush(closedFence: true)
                }
                continue
            }
            if trimmed.hasPrefix("```") || trimmed.hasPrefix("~~~") {
                flush()
                let mark = trimmed.first!
                fence = String(trimmed.prefix(while: { $0 == mark }))
                current.append(line)
                continue
            }
            if trimmed.isEmpty {
                flush()
                blocks.append(Block(text: "\n", splittable: false))
                continue
            }
            current.append(line)
        }
        if fence != nil {
            // An unclosed fence is code to its end.
            let body = current.joined(separator: "\n") + "\n"
            blocks.append(Block(text: body, splittable: false))
        } else {
            flush()
        }
        return blocks
    }

    private static let blockStart = try! NSRegularExpression(
        pattern: #"^\s{0,3}(?:[-*+]\s|\d+[.)]\s|>|\||#{1,6}\s)|^(?: {4}|\t)"#
    )

    /// A run of lines that is a paragraph: not a list, quote, table, heading, fence or indented code.
    private static func isParagraph(_ lines: [Substring]) -> Bool {
        guard let first = lines.first else { return false }
        if first.drop(while: { $0 == " " }).hasPrefix("```") || first.drop(while: { $0 == " " }).hasPrefix("~~~") {
            return false
        }
        if blockStart.firstMatch(in: String(first)) != nil { return false }
        // A table's second line is its delimiter row.
        if lines.count > 1, lines[1].contains("-"), lines[1].allSatisfy({ "|:- ".contains($0) }) {
            return false
        }
        return true
    }
}

extension NSRegularExpression {
    /// The first match anywhere in the whole of `text`.
    func firstMatch(in text: String) -> NSTextCheckingResult? {
        firstMatch(in: text, range: NSRange(location: 0, length: (text as NSString).length))
    }

    /// What the first capture group holds in the first match, when there is one.
    func firstCapture(in text: String) -> String? {
        guard let match = firstMatch(in: text), match.numberOfRanges > 1,
              match.range(at: 1).location != NSNotFound
        else { return nil }
        return (text as NSString).substring(with: match.range(at: 1))
    }
}

extension URL {
    /// An http or https link: the only kind in agent output that is ever opened.
    var isWebLink: Bool {
        guard let scheme = scheme?.lowercased() else { return false }
        return scheme == "http" || scheme == "https"
    }
}

private extension String {
    func trimmingTrailingWhitespace() -> String {
        var copy = self
        while let last = copy.last, last.isWhitespace { copy.removeLast() }
        return copy
    }
}
