import PhotosUI
import SwiftUI

/// Starts a thread: a repo from the snapshot, optionally an agent and a model, and the first message.
struct NewThreadView: View {
    @Environment(RunnerClient.self) private var client
    @Environment(Router.self) private var router
    @Environment(\.theme) private var theme
    @State private var repoId: String?
    @State private var engine: String?
    @State private var model: String?
    @State private var engines: [EngineStatus] = []
    @State private var models: [ModelOption] = []
    @State private var first = ""
    @State private var picks: [PhotosPickerItem] = []
    @State private var photos: [ComposerPhoto] = []
    @State private var skills: [Skill]?
    @State private var starting = false
    @State private var failure: String?
    @FocusState private var focused: Bool

    private var repos: [RepoRecord] { client.home?.repos ?? [] }
    private var chosenRepo: RepoRecord? { repos.first { $0.id == (repoId ?? client.home?.defaultRepoId) } }
    private var chosenEngine: String { engine ?? client.home?.defaultEngine ?? "claude" }
    private var goal: String { first.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var canStart: Bool { !goal.isEmpty && chosenRepo != nil && !starting && client.link == .connected }

    var body: some View {
        VStack(spacing: 0) {
            Spacer(minLength: 0)
            if repos.isEmpty {
                ContentUnavailableView(
                    "No repos yet",
                    systemImage: "folder.badge.plus",
                    description: Text("Add a repo in Cormux on your Mac, then start a thread from here.")
                )
            } else if starting {
                ProgressView("Starting the thread…")
            } else if let failure {
                Label(failure, systemImage: "exclamationmark.triangle")
                    .font(.subheadline)
                    .foregroundStyle(.red)
                    .padding()
            }
            Spacer(minLength: 0)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(theme.page.ignoresSafeArea())
        .navigationTitle("New thread")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .bottomBar)
        .safeAreaInset(edge: .bottom, spacing: 0) {
            VStack(alignment: .leading, spacing: 0) {
                ConnectionNotice()
                // The thread's own composer, so the field looks the same before and after.
                PromptField(
                    placeholder: "What should the agent do?",
                    text: $first,
                    picks: $picks,
                    photos: $photos,
                    focused: $focused,
                    skills: skills
                ) {
                    SendButton(label: "Start thread", enabled: canStart, action: start)
                } pills: {
                    repoMenu
                    engineMenu
                    modelMenu
                }
                .padding(.top, 6)
                .padding(.bottom, 4)
            }
        }
        .task {
            focused = true
            await loadEngines()
        }
        .task(id: chosenEngine) { await loadModels() }
        .task(id: SkillSource(repoId: chosenRepo?.id, engine: chosenEngine)) { await loadSkills() }
        .loadsPhotos(from: $picks, into: $photos)
    }

    /// The mark on each chip that says it opens a menu.
    private var menuChevron: some View {
        Image(systemName: "chevron.down").font(.caption2.weight(.bold)).foregroundStyle(.secondary)
    }

    private var repoMenu: some View {
        Menu {
            Picker("Repo", selection: Binding(
                get: { chosenRepo?.id ?? "" },
                set: { repoId = $0 }
            )) {
                ForEach(repos) { repo in
                    Text(repo.name).tag(repo.id)
                }
            }
        } label: {
            HStack(spacing: 6) {
                if let repo = chosenRepo { RepoBadge(name: repo.name, thumbnail: repo.thumbnail, size: 18) }
                Text(chosenRepo?.name ?? "Repo")
                menuChevron
            }
        }
        .accessibilityLabel("Repo: \(chosenRepo?.name ?? "none")")
    }

    private var engineMenu: some View {
        Menu {
            Picker("Agent", selection: Binding(
                get: { chosenEngine },
                set: {
                    engine = $0
                    model = nil
                }
            )) {
                ForEach(engines.isEmpty ? [EngineStatus(kind: chosenEngine, installed: true, signedIn: nil)] : engines) { status in
                    Text(status.installed ? EngineName.display(status.kind) : "\(EngineName.display(status.kind)) (not installed)")
                        .tag(status.kind)
                }
            }
        } label: {
            HStack(spacing: 6) {
                EngineMark(engine: chosenEngine, size: 18)
                Text(EngineName.display(chosenEngine))
                menuChevron
            }
        }
        .accessibilityLabel("Agent: \(EngineName.display(chosenEngine))")
    }

    private var modelLabel: String {
        models.first { $0.id == model }?.label ?? "Model"
    }

    private var modelMenu: some View {
        Menu {
            Picker("Model", selection: Binding(
                get: { model ?? "" },
                set: { model = $0 }
            )) {
                ForEach(models) { option in
                    Text(option.label).tag(option.id)
                }
            }
        } label: {
            HStack(spacing: 6) {
                Text(modelLabel)
                menuChevron
            }
        }
        .disabled(models.isEmpty)
        .accessibilityLabel("Model: \(modelLabel)")
    }

    private func loadEngines() async {
        guard let api = client.api, let found = try? await api.engines() else { return }
        engines = found
    }

    private func loadModels() async {
        models = []
        guard let api = client.api, let found = try? await api.models(engine: chosenEngine) else { return }
        models = found.options
        if model == nil || !found.options.contains(where: { $0.id == model }) {
            model = found.current ?? found.options.first?.id
        }
    }

    /// The repo and engine a new thread's skills depend on.
    private struct SkillSource: Equatable {
        var repoId: String?
        var engine: String
    }

    private func loadSkills() async {
        skills = nil
        guard let repoId = chosenRepo?.id, let api = client.api else {
            skills = []
            return
        }
        // A Mac that can't list them (one from before the route) offers none.
        skills = (try? await api.repoSkills(repoId: repoId, engine: chosenEngine)) ?? []
    }

    private func start() {
        guard canStart, let repo = chosenRepo else { return }
        starting = true
        failure = nil
        let input = CreateWorkspaceInput(
            repoId: repo.id,
            goal: goal,
            model: model,
            engine: chosenEngine,
            attachments: photos.map(\.attachment)
        )
        Task {
            do {
                let created = try await client.createThread(input)
                router.replaceTop(with: .thread(created.threadId))
            } catch {
                failure = error.localizedDescription
                starting = false
            }
        }
    }
}
