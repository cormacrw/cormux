import SwiftUI

/// An approval or question being answered in a sheet.
struct ApprovalTarget: Identifiable, Equatable {
    var item: ApprovalItem
    var id: String { item.id }

    init(item: ApprovalItem) { self.item = item }

    /// From the snapshot's row, for answering from the list.
    init(row: ApprovalRow) {
        let payload = row.payload
        item = ApprovalItem(
            id: row.id,
            title: payload?.title ?? "Approval",
            what: payload?.what ?? "",
            why: payload?.why ?? "",
            okLabel: payload?.okLabel ?? "Approve",
            noLabel: payload?.noLabel ?? "Deny",
            state: .pending,
            doneAtMs: nil,
            denyReason: nil,
            questions: payload?.questions ?? [],
            answers: [:]
        )
    }
}

extension RunnerClient {
    /// Approves once Face ID says so, with the haptic for how it went. Returns why it failed;
    /// nil when it went through or the user backed out.
    func approveAfterConfirming(_ id: String) async -> String? {
        guard await Biometrics.confirm("Approve what the agent wants to run") else { return nil }
        do {
            // One the Mac got first comes back settled, not failed.
            _ = try await approve(id)
            Haptics.approved()
            return nil
        } catch {
            Haptics.failed()
            return error.localizedDescription
        }
    }
}

/// The card a permission request or a question draws in the conversation.
struct ApprovalCard: View {
    let item: ApprovalItem
    @Environment(RunnerClient.self) private var client
    @Environment(\.theme) private var theme
    @State private var busy = false
    @State private var denying: ApprovalTarget?
    @State private var answering: ApprovalTarget?
    @State private var failure: String?

    private var settlement: Settlement? { client.settled[item.id] }

    private var pending: Bool { item.state == .pending && settlement == nil }

    var body: some View {
        Group {
            if pending {
                card
            } else {
                settledRow
            }
        }
        .sheet(item: $denying) { DenySheet(target: $0) }
        .sheet(item: $answering) { QuestionSheet(target: $0) }
        .failureAlert($failure)
    }

    private var card: some View {
        VStack(alignment: .leading, spacing: 12) {
            Label {
                Text(item.isQuestion ? "Question" : item.title)
                    .font(.headline)
            } icon: {
                Image(systemName: item.isQuestion ? "questionmark.bubble" : "hand.raised")
                    .foregroundStyle(theme.attentionText)
            }
            if item.isQuestion {
                ForEach(item.questions, id: \.question) { question in
                    Text(question.question)
                }
            } else {
                if !item.what.isEmpty {
                    Text(item.what)
                        .font(.subheadline.monospaced())
                        .textSelection(.enabled)
                        .lineLimit(12)
                }
                if !item.why.isEmpty, item.why != item.title {
                    Text(item.why)
                        .font(.subheadline)
                        .foregroundStyle(theme.secondary)
                }
            }
            HStack(spacing: 10) {
                if item.isQuestion {
                    Button {
                        answering = ApprovalTarget(item: item)
                    } label: {
                        Text("Answer").frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(theme.fill)
                    .foregroundStyle(theme.onFill)
                } else {
                    Button {
                        denying = ApprovalTarget(item: item)
                    } label: {
                        Text(item.noLabel).frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.bordered)
                    .tint(.primary)
                    Button {
                        approve()
                    } label: {
                        Text(item.okLabel).frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(theme.fill)
                    .foregroundStyle(theme.onFill)
                }
            }
            .font(.body.weight(.semibold))
            .buttonBorderShape(.capsule)
            .controlSize(.large)
            .disabled(busy || client.link != .connected)
        }
        .padding(16)
        .background(theme.attention, in: RoundedRectangle(cornerRadius: 24, style: .continuous))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(item.isQuestion ? "Question" : "Approval")
    }

    private var settledRow: some View {
        let approved = settlement == .approved || (settlement == nil && item.state == .approved)
        let elsewhere = settlement == .elsewhere && item.state == .pending
        return VStack(alignment: .leading, spacing: 4) {
            TimelineView(.periodic(from: .now, by: 60)) { context in
                Label {
                    Text(chip(approved: approved, elsewhere: elsewhere, now: context.date))
                } icon: {
                    Image(systemName: elsewhere ? "desktopcomputer" : approved ? "checkmark" : "xmark")
                        .foregroundStyle(approved && !elsewhere ? Color.green : theme.secondary)
                }
                .font(.subheadline)
                .foregroundStyle(theme.secondary)
            }
            if item.isQuestion {
                ForEach(item.questions, id: \.question) { question in
                    if let answer = item.answers[question.question], !answer.isEmpty {
                        Text("\(question.question) \(Text(answer).foregroundStyle(.primary))")
                            .font(.subheadline)
                            .foregroundStyle(theme.secondary)
                    }
                }
            } else if !item.what.isEmpty {
                Text(item.what)
                    .font(.footnote.monospaced())
                    .foregroundStyle(theme.secondary)
                    .lineLimit(2)
            }
            if let reason = item.denyReason, !reason.isEmpty {
                Text("“\(reason)”")
                    .font(.subheadline)
                    .foregroundStyle(theme.secondary)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }

    private func chip(approved: Bool, elsewhere: Bool, now: Date) -> String {
        if elsewhere { return "Answered on your Mac" }
        var shown = item
        if item.state == .pending { shown.state = approved ? .approved : .denied }
        return StepText.resolvedChip(shown, now: now)
    }

    private func approve() {
        busy = true
        Task {
            defer { busy = false }
            if let problem = await client.approveAfterConfirming(item.id) { failure = problem }
        }
    }
}

struct DenySheet: View {
    let target: ApprovalTarget
    @Environment(RunnerClient.self) private var client
    @Environment(\.dismiss) private var dismiss
    @Environment(\.theme) private var theme
    @State private var reason = ""
    @State private var busy = false
    @State private var failure: String?
    @FocusState private var focused: Bool

    var body: some View {
        NavigationStack {
            Form {
                if !target.item.what.isEmpty {
                    Section {
                        Text(target.item.what)
                            .font(.footnote.monospaced())
                            .foregroundStyle(.secondary)
                            .lineLimit(8)
                            .listRowBackground(Color.clear)
                    }
                }
                Section {
                    TextField("Reason (optional)", text: $reason, axis: .vertical)
                        .lineLimit(3...8)
                        .focused($focused)
                } footer: {
                    if let failure { Text(failure).foregroundStyle(.red) }
                }
            }
            .navigationTitle(target.item.noLabel)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel", systemImage: "xmark") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(target.item.noLabel, systemImage: "checkmark") { send() }
                        .disabled(busy)
                }
            }
        }
        .presentationDetents([.medium])
        .presentationBackground(theme.backgroundTop)
        .onAppear { focused = true }
    }

    private func send() {
        busy = true
        Task {
            do {
                _ = try await client.deny(target.id, reason: reason)
                Haptics.denied()
                dismiss()
            } catch {
                Haptics.failed()
                failure = error.localizedDescription
            }
            busy = false
        }
    }
}

struct QuestionSheet: View {
    let target: ApprovalTarget
    @Environment(RunnerClient.self) private var client
    @Environment(\.dismiss) private var dismiss
    @Environment(\.theme) private var theme
    // Both keyed by question text, the way the agent wants its answers back.
    @State private var selected: [String: [String]] = [:]
    @State private var typed: [String: String] = [:]
    @State private var busy = false
    @State private var failure: String?

    private var answers: [String: String] {
        Dictionary(uniqueKeysWithValues: target.item.questions.map { question in
            (question.question, StepText.composeAnswer(
                selected: selected[question.question] ?? [],
                typed: typed[question.question] ?? ""
            ))
        })
    }

    private var ready: Bool { !answers.isEmpty && answers.values.allSatisfy { !$0.isEmpty } }

    var body: some View {
        NavigationStack {
            Form {
                ForEach(target.item.questions, id: \.question) { question in
                    Section {
                        ForEach(question.options, id: \.label) { option in
                            Button {
                                toggle(question, option.label)
                            } label: {
                                HStack {
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(option.label).foregroundStyle(.primary)
                                        if let detail = option.description, !detail.isEmpty {
                                            Text(detail).font(.footnote).foregroundStyle(.secondary)
                                        }
                                    }
                                    Spacer()
                                    if (selected[question.question] ?? []).contains(option.label) {
                                        Image(systemName: "checkmark")
                                            .fontWeight(.semibold)
                                            .foregroundStyle(theme.tint)
                                    }
                                }
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityAddTraits(
                                (selected[question.question] ?? []).contains(option.label) ? .isSelected : []
                            )
                        }
                        TextField(question.options.isEmpty ? "Your answer" : "Other", text: Binding(
                            get: { typed[question.question] ?? "" },
                            set: { typed[question.question] = $0 }
                        ), axis: .vertical)
                    } header: {
                        Text(question.question)
                            .font(.body)
                            .foregroundStyle(.primary)
                            .textCase(nil)
                    } footer: {
                        if question.multiSelect { Text("Choose any that apply.") }
                    }
                }
                Section {
                    Button("Skip the question", role: .destructive) { skip() }
                        .disabled(busy)
                } footer: {
                    if let failure { Text(failure).foregroundStyle(.red) }
                }
            }
            .navigationTitle("Question")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel", systemImage: "xmark") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Send", systemImage: "checkmark") { send() }
                        .disabled(!ready || busy)
                }
            }
        }
        .presentationDetents([.medium, .large])
        .presentationBackground(theme.backgroundTop)
    }

    private func toggle(_ question: AgentQuestion, _ label: String) {
        var current = selected[question.question] ?? []
        if let index = current.firstIndex(of: label) {
            current.remove(at: index)
        } else if question.multiSelect {
            current.append(label)
        } else {
            current = [label]
        }
        selected[question.question] = current
    }

    private func send() {
        finish { try await client.answerQuestion(target.id, answers: answers) }
    }

    private func skip() {
        finish { try await client.deny(target.id, reason: nil) }
    }

    private func finish(_ action: @escaping () async throws -> RunnerClient.AnswerOutcome) {
        busy = true
        Task {
            do {
                _ = try await action()
                Haptics.approved()
                dismiss()
            } catch {
                Haptics.failed()
                failure = error.localizedDescription
            }
            busy = false
        }
    }
}
