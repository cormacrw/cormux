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
            VStack(alignment: .leading, spacing: 8) {
                ConnectionNotice().padding(.horizontal, -16)
                BangSuggestions(text: $first, bangs: client.home?.bangs ?? [])
                VStack(alignment: .leading, spacing: 0) {
                    PhotoStrip(photos: $photos)
                    HStack(alignment: .bottom, spacing: 8) {
                        TextField("What should the agent do?", text: $first, axis: .vertical)
                            .lineLimit(3...8)
                            .focused($focused)
                            .padding(.vertical, 7)
                        Button {
                            start()
                        } label: {
                            Image(systemName: "arrow.up")
                                .font(.body.weight(.bold))
                                .foregroundStyle(canStart ? Color.white : theme.secondary)
                                .frame(width: 36, height: 36)
                                .background(canStart ? AnyShapeStyle(theme.fill) : AnyShapeStyle(.quaternary), in: Circle())
                        }
                        .disabled(!canStart)
                        .accessibilityLabel("Start thread")
                    }
                }
                .padding(.leading, 16)
                .padding(.trailing, 6)
                .padding(.vertical, 4)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 24, style: .continuous))

                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        PhotosPicker(selection: $picks, maxSelectionCount: 6, matching: .images) {
                            Image(systemName: "photo.on.rectangle.angled")
                                .frame(height: 20)
                        }
                        .accessibilityLabel("Attach photos")
                        repoMenu
                        engineMenu
                        modelMenu
                    }
                    .buttonStyle(.bordered)
                    .buttonBorderShape(.capsule)
                    .tint(.primary)
                    .font(.subheadline)
                }
            }
            .padding(.horizontal, 16)
            .padding(.top, 6)
            .padding(.bottom, 8)
        }
        .task {
            focused = true
            await loadEngines()
        }
        .task(id: chosenEngine) { await loadModels() }
        .onChange(of: picks) { _, items in
            guard !items.isEmpty else { return }
            Task {
                var loaded = photos
                for item in items {
                    if let photo = await ComposerPhoto.load(item, index: loaded.count) { loaded.append(photo) }
                }
                photos = loaded
                picks = []
            }
        }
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
                Image(systemName: "chevron.down").font(.caption2.weight(.bold)).foregroundStyle(.secondary)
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
                Image(systemName: "chevron.down").font(.caption2.weight(.bold)).foregroundStyle(.secondary)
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
                Image(systemName: "chevron.down").font(.caption2.weight(.bold)).foregroundStyle(.secondary)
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
