import SwiftUI

/// A reply's `<cormux-tasks>` block as its hierarchy, like the desktop's `TaskDraftCards.svelte`.
/// Display only: creating the tasks stays with the agent in chat.
struct TaskDraftsView: View {
    let drafts: [TaskDraft]
    @Environment(\.theme) private var theme

    private var summary: [String] {
        let rollup = DraftRollup(drafts)
        return [
            rollup.epics > 0 ? StepText.plural(rollup.epics, "epic") : nil,
            rollup.tasks > 0 ? StepText.plural(rollup.tasks, "task") : nil,
            rollup.subtasks > 0 ? StepText.plural(rollup.subtasks, "subtask") : nil,
            rollup.points > 0 ? "\(OrderedJSON.format(rollup.points)) pts" : nil,
        ].compactMap { $0 }
    }

    var body: some View {
        let unestimated = DraftRollup(drafts).unestimatedLeaves
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 6) {
                Label("Scoped work", systemImage: "square.3.layers.3d")
                    .font(.headline)
                if !summary.isEmpty || unestimated > 0 {
                    HStack(spacing: 6) {
                        if !summary.isEmpty {
                            Text(summary.joined(separator: " · "))
                        }
                        if unestimated > 0 {
                            Label("\(StepText.plural(unestimated, "task")) without points", systemImage: "circle.dashed")
                                .foregroundStyle(.orange)
                        }
                    }
                    .font(.caption)
                    .foregroundStyle(theme.secondary)
                }
            }
            .padding(.bottom, 12)

            Divider()

            ForEach(Array(drafts.enumerated()), id: \.offset) { index, draft in
                if index > 0 { Divider().padding(.vertical, 4) }
                if draft.kind == .epic {
                    EpicView(draft: draft)
                        .padding(.top, 14)
                } else {
                    WorkNode(draft: draft)
                        .padding(.top, 8)
                }
            }
        }
        .padding(.top, 8)
    }
}

private struct EpicView: View {
    let draft: TaskDraft
    @Environment(\.theme) private var theme

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text("EPIC")
                    .font(.system(size: 10, weight: .bold))
                    .tracking(0.5)
                    .foregroundStyle(Color(uiColor: .systemBackground))
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(Color.primary, in: RoundedRectangle(cornerRadius: 4))
                Text(draft.title)
                    .font(.subheadline.weight(.semibold))
            }
            if let outcome = draft.outcome {
                Text(outcome).font(.subheadline)
            }
            if let description = draft.description {
                Text(description).font(.footnote).foregroundStyle(theme.secondary)
            }
            if !draft.scopeIn.isEmpty {
                ScopeList(title: "In scope", items: draft.scopeIn, included: true)
            }
            if !draft.scopeOut.isEmpty {
                ScopeList(title: "Out of scope", items: draft.scopeOut, included: false)
            }
            if !draft.acceptance.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    DraftCaption(title: "Done when")
                    AcceptanceList(items: draft.acceptance)
                }
            }
            DraftMeta(draft: draft)
            if draft.children.isEmpty {
                Text("Not yet broken down into tasks.")
                    .font(.footnote)
                    .foregroundStyle(.orange)
            } else {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(Array(draft.children.enumerated()), id: \.offset) { index, child in
                        if index > 0 { Divider().opacity(0.7) }
                        WorkNode(draft: child)
                            .padding(.vertical, 12)
                    }
                }
            }
        }
    }
}

/// A task, or a subtask under one.
private struct WorkNode: View {
    let draft: TaskDraft
    @Environment(\.theme) private var theme

    var body: some View {
        if draft.kind == .subtask {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Image(systemName: "square")
                    .font(.caption2)
                    .foregroundStyle(theme.secondary)
                details(titleFont: .footnote)
            }
        } else {
            VStack(alignment: .leading, spacing: 8) {
                details(titleFont: .subheadline.weight(.medium))
                if !draft.children.isEmpty {
                    VStack(alignment: .leading, spacing: 10) {
                        ForEach(Array(draft.children.enumerated()), id: \.offset) { _, child in
                            WorkNode(draft: child)
                        }
                    }
                    .padding(.leading, 14)
                    .padding(.vertical, 4)
                    .overlay(alignment: .leading) {
                        Rectangle()
                            .fill(Color(uiColor: .separator))
                            .frame(width: 1)
                    }
                    .padding(.leading, 6)
                    .padding(.top, 4)
                }
            }
        }
    }

    private func details(titleFont: Font) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(draft.title).font(titleFont)
            if let description = draft.description {
                Text(description).font(.caption).foregroundStyle(theme.secondary)
            }
            AcceptanceList(items: draft.acceptance)
            DraftMeta(draft: draft)
        }
    }
}

private struct ScopeList: View {
    let title: String
    let items: [String]
    let included: Bool
    @Environment(\.theme) private var theme

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            DraftCaption(title: title)
            ForEach(items, id: \.self) { item in
                DraftBullet(
                    text: item,
                    symbol: included ? "checkmark" : "xmark",
                    tint: included ? Color.green : theme.secondary
                )
            }
        }
    }
}

/// The small heading over a list inside an epic.
private struct DraftCaption: View {
    let title: String
    @Environment(\.theme) private var theme

    var body: some View {
        Text(title)
            .font(.caption.weight(.semibold))
            .foregroundStyle(theme.secondary)
    }
}

/// One line of a scope or acceptance list, under its mark.
private struct DraftBullet: View {
    let text: String
    let symbol: String
    let tint: Color
    @Environment(\.theme) private var theme

    var body: some View {
        Label {
            Text(text)
        } icon: {
            Image(systemName: symbol)
                .foregroundStyle(tint)
        }
        .font(.caption)
        .foregroundStyle(theme.secondary)
    }
}

private struct AcceptanceList: View {
    let items: [String]

    var body: some View {
        if !items.isEmpty {
            VStack(alignment: .leading, spacing: 5) {
                ForEach(items, id: \.self) { item in
                    DraftBullet(text: item, symbol: "checkmark.circle", tint: .green)
                }
            }
        }
    }
}

/// The reference, status, priority, labels, points and link a draft carries, where it has them.
private struct DraftMeta: View {
    let draft: TaskDraft
    @Environment(\.theme) private var theme

    private var link: URL? {
        guard let text = draft.url, let url = URL(string: text), url.isWebLink else { return nil }
        return url
    }

    var body: some View {
        if draft.ref != nil || draft.status != nil || draft.priority != nil || draft.points != nil
            || !draft.labels.isEmpty || link != nil {
            FlowLayout(spacing: 8, lineSpacing: 6) {
                if let ref = draft.ref {
                    Text(ref).font(.caption2.monospaced()).foregroundStyle(theme.secondary)
                }
                if let status = draft.status {
                    pill(status, foreground: .primary)
                }
                if let priority = draft.priority {
                    Label(priority, systemImage: "flag")
                        .font(.caption2)
                        .foregroundStyle(theme.secondary)
                }
                ForEach(draft.labels, id: \.self) { label in
                    pill(label, foreground: theme.secondary)
                }
                if let points = draft.points {
                    pill("\(OrderedJSON.format(points)) pts", foreground: .primary, monospaced: true)
                        .accessibilityLabel("\(OrderedJSON.format(points)) points")
                }
                if let link {
                    Link("Open", destination: link)
                        .font(.caption2.weight(.medium))
                }
            }
        }
    }

    private func pill(_ text: String, foreground: Color, monospaced: Bool = false) -> some View {
        Text(text)
            .font(monospaced ? .caption2.monospaced().weight(.semibold) : .caption2.weight(.semibold))
            .foregroundStyle(foreground)
            .padding(.horizontal, 8)
            .padding(.vertical, 2)
            .background(theme.code, in: Capsule())
    }
}
