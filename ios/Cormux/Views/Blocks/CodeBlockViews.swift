import SwiftUI

/// A fenced `diff` or `patch` block, as the desktop's `DiffBlock.svelte` draws it: the file and
/// its counts over the lines, coloured by what each one does.
struct DiffBlockView: View {
    let diff: DiffBlock
    @Environment(\.theme) private var theme
    @State private var width: CGFloat = 0
    @State private var showAll = false

    /// A phone shows the start of a long diff, and the rest on request.
    private static let previewLines = 200

    var body: some View {
        let lines = showAll ? diff.lines : Array(diff.lines.prefix(Self.previewLines))
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 10) {
                Text(diff.path ?? "Diff")
                    .font(.footnote.monospaced())
                    .lineLimit(1)
                    .truncationMode(.head)
                Spacer(minLength: 8)
                HStack(spacing: 6) {
                    Text("+\(diff.added)").foregroundStyle(.green)
                    Text("−\(diff.deleted)").foregroundStyle(.red)
                }
                .font(.footnote.monospaced().weight(.medium))
                .accessibilityElement(children: .ignore)
                .accessibilityLabel("\(diff.added) added, \(diff.deleted) removed")
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)

            Divider()

            ScrollView(.horizontal, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
                        Text(line.text.isEmpty ? " " : line.text)
                            .font(.caption.monospaced())
                            .foregroundStyle(line.kind == .hunk ? theme.secondary : Color.primary)
                            .lineLimit(1)
                            .fixedSize()
                            .padding(.horizontal, 14)
                            .padding(.vertical, 1)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(background(line.kind))
                    }
                }
                .padding(.vertical, 6)
                .frame(minWidth: width, alignment: .leading)
                .textSelection(.enabled)
            }
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }

            if diff.lines.count > Self.previewLines, !showAll {
                Divider()
                Button("Show all \(diff.lines.count) lines") { showAll = true }
                    .font(.footnote.weight(.medium))
                    .padding(.horizontal, 14)
                    .padding(.vertical, 10)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(theme.code, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
    }

    private func background(_ kind: DiffBlock.Line.Kind) -> Color {
        switch kind {
        case .add: return Color.green.opacity(0.16)
        case .del: return Color.red.opacity(0.16)
        case .hunk: return Color.blue.opacity(0.08)
        case .meta, .context: return .clear
        }
    }
}

/// Output from a test or build run, as the desktop's `RunSummaryCard.svelte` shows it: what it
/// came to, the output on request, and the names of what failed.
struct RunSummaryView: View {
    let run: RunOutput
    @Environment(\.theme) private var theme
    @State private var open = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            VStack(alignment: .leading, spacing: 0) {
                Button {
                    withAnimation(.snappy) { open.toggle() }
                } label: {
                    HStack(spacing: 8) {
                        Image(systemName: run.summary.succeeded ? "checkmark" : "xmark")
                            .font(.footnote.weight(.bold))
                            .foregroundStyle(run.summary.succeeded ? Color.green : Color.red)
                        Text(run.summary.label)
                            .font(.subheadline.weight(.medium))
                            .foregroundStyle(.primary)
                        Spacer(minLength: 8)
                        Text("Output")
                            .font(.footnote)
                            .foregroundStyle(theme.secondary)
                        Image(systemName: "chevron.right")
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(theme.secondary)
                            .rotationEffect(.degrees(open ? 90 : 0))
                    }
                    .padding(.horizontal, 14)
                    .padding(.vertical, 11)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("\(run.summary.succeeded ? "Passed" : "Failed"): \(run.summary.label)")
                .accessibilityHint(open ? "Hides the output" : "Shows the output")

                if open {
                    Divider()
                    ScrollView([.vertical, .horizontal]) {
                        Text(run.output)
                            .font(.caption.monospaced())
                            .fixedSize()
                            .padding(.horizontal, 14)
                            .padding(.vertical, 10)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .textSelection(.enabled)
                    }
                    .frame(maxHeight: 288)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(theme.code, in: RoundedRectangle(cornerRadius: 14, style: .continuous))

            if !run.summary.failures.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(run.summary.failures, id: \.self) { failure in
                        Label {
                            Text(failure)
                                .font(.caption.monospaced())
                                .lineLimit(1)
                                .truncationMode(.middle)
                        } icon: {
                            Image(systemName: "xmark.circle.fill")
                                .font(.caption)
                                .foregroundStyle(.red)
                        }
                    }
                }
                .padding(.horizontal, 4)
                .accessibilityElement(children: .combine)
                .accessibilityLabel("Failed: \(run.summary.failures.joined(separator: ", "))")
            }
        }
    }
}

/// Twelve or more lines of JSON, as a tree whose first two levels start open, like the
/// desktop's `JsonTree.svelte`.
struct JSONBlockView: View {
    let value: OrderedJSON

    var body: some View {
        BlockCard {
            ScrollView(.horizontal, showsIndicators: false) {
                JSONNode(name: nil, value: value, depth: 0)
                    .font(.caption.monospaced())
            }
        }
    }
}

private struct JSONNode: View {
    let name: String?
    let value: OrderedJSON
    let depth: Int
    @State private var open: Bool
    @Environment(\.theme) private var theme

    init(name: String?, value: OrderedJSON, depth: Int) {
        self.name = name
        self.value = value
        self.depth = depth
        _open = State(initialValue: depth < 2)
    }

    private var entries: [(key: String, value: OrderedJSON)] {
        switch value {
        case .object(let entries): return entries
        case .array(let items): return items.enumerated().map { ("\($0.offset)", $0.element) }
        default: return []
        }
    }

    private var brackets: String {
        if case .array = value { return "[ ]" }
        return "{ }"
    }

    private var isBranch: Bool {
        switch value {
        case .object, .array: return true
        default: return false
        }
    }

    var body: some View {
        if isBranch, !entries.isEmpty {
            VStack(alignment: .leading, spacing: 3) {
                Button {
                    withAnimation(.snappy) { open.toggle() }
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "chevron.right")
                            .font(.system(size: 9, weight: .bold))
                            .rotationEffect(.degrees(open ? 90 : 0))
                            .foregroundStyle(theme.secondary)
                            .frame(width: 10)
                        nameText
                        Text("\(brackets) \(entries.count)").foregroundStyle(theme.secondary)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("\(name ?? "Root"), \(entries.count) \(entries.count == 1 ? "entry" : "entries")")
                .accessibilityValue(open ? "Open" : "Closed")

                if open {
                    VStack(alignment: .leading, spacing: 3) {
                        ForEach(Array(entries.enumerated()), id: \.offset) { _, entry in
                            JSONNode(name: entry.key, value: entry.value, depth: depth + 1)
                        }
                    }
                    .padding(.leading, 12)
                    .overlay(alignment: .leading) {
                        Rectangle()
                            .fill(Color(uiColor: .separator))
                            .frame(width: 1)
                            .padding(.leading, 4)
                    }
                    .padding(.leading, 2)
                }
            }
        } else {
            HStack(alignment: .firstTextBaseline, spacing: 4) {
                nameText
                Text(isBranch ? brackets : value.jsonLiteral)
                    .foregroundStyle(tone)
                    .textSelection(.enabled)
            }
            .padding(.leading, 14)
        }
    }

    @ViewBuilder
    private var nameText: some View {
        if let name {
            Text("\(name):").foregroundStyle(Color.purple)
        }
    }

    private var tone: Color {
        switch value {
        case .string: return .green
        case .object, .array: return theme.secondary
        default: return .orange
        }
    }
}
