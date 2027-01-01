import PhotosUI
import SwiftUI

/// The message field both a thread and a new thread use, so they look and behave alike: the
/// full-width glass field with picked photos above the words and whatever sends on its right,
/// a row of pills under it that starts with attaching photos, and the `/` skill picker above.
struct PromptField<Trailing: View, Pills: View>: View {
    let placeholder: String
    @Binding var text: String
    @Binding var picks: [PhotosPickerItem]
    @Binding var photos: [ComposerPhoto]
    var focused: FocusState<Bool>.Binding
    /// What the `/` picker offers; nil while they're still being read.
    let skills: [Skill]?
    @ViewBuilder var trailing: () -> Trailing
    /// Pills after the photo pill, such as a new thread's repo, agent and model.
    @ViewBuilder var pills: () -> Pills

    private var trigger: SkillTrigger? { SkillTrigger.at(end: text) }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            field
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    PhotosPicker(selection: $picks, maxSelectionCount: 6, matching: .images) {
                        Image(systemName: "photo.on.rectangle.angled")
                            .frame(height: 20)
                    }
                    .accessibilityLabel("Attach photos")
                    pills()
                }
                // The row scrolls, so a pill's name is never cut short; the glass style
                // otherwise squeezes them to the screen.
                .fixedSize()
                .padding(.horizontal, 12)
                // Room for the glass's rim and shadow, which the scroll view would clip.
                .padding(.vertical, 4)
                .glassPills()
                .tint(.primary)
                .font(.subheadline)
            }
        }
    }

    private var field: some View {
        VStack(alignment: .leading, spacing: 0) {
            PhotoStrip(photos: $photos)
            HStack(alignment: .bottom, spacing: 8) {
                TextField(placeholder, text: $text, axis: .vertical)
                    .lineLimit(1...7)
                    .focused(focused)
                    .padding(.vertical, 7)
                trailing()
            }
        }
        .padding(.leading, 16)
        .padding(.trailing, 6)
        .padding(.vertical, 4)
        .glass(in: RoundedRectangle(cornerRadius: 24, style: .continuous))
        .padding(.horizontal, 12)
        // Drawn over what's above rather than pushing the field up, so the conversation behind
        // doesn't move as the picker opens and closes. It stands on a line with no height along
        // the field's top and grows up from it.
        .overlay(alignment: .top) {
            Color.clear
                .frame(height: 0)
                .overlay(alignment: .bottom) {
                    if let trigger, focused.wrappedValue, let shown = SkillPicker.shown(skills, for: trigger) {
                        SkillPicker(trigger: trigger, matches: shown) { skill in
                            text = trigger.replacing(in: text, with: skill)
                        }
                        .padding(.bottom, 8)
                        .padding(.horizontal, 12)
                    }
                }
        }
    }
}

extension PromptField where Pills == EmptyView {
    /// A field whose only pill is the photo one, as in a thread.
    init(
        placeholder: String,
        text: Binding<String>,
        picks: Binding<[PhotosPickerItem]>,
        photos: Binding<[ComposerPhoto]>,
        focused: FocusState<Bool>.Binding,
        skills: [Skill]?,
        @ViewBuilder trailing: @escaping () -> Trailing
    ) {
        self.init(
            placeholder: placeholder, text: text, picks: picks, photos: photos,
            focused: focused, skills: skills, trailing: trailing, pills: { EmptyView() }
        )
    }
}

/// A `/word` being typed at the end of the draft, at its start or after a space. Not a path:
/// `src/app` and `/usr/bin` aren't skills.
struct SkillTrigger: Equatable {
    /// Where the `/` is.
    var start: String.Index
    /// What's typed after it.
    var query: String

    static func at(end draft: String) -> SkillTrigger? {
        guard let slash = draft.lastIndex(of: "/") else { return nil }
        let query = draft[draft.index(after: slash)...]
        if query.contains(where: \.isWhitespace) { return nil }
        if slash != draft.startIndex, !draft[draft.index(before: slash)].isWhitespace { return nil }
        return SkillTrigger(start: slash, query: String(query))
    }

    /// The draft with the word swapped for the skill, and a space to type on after.
    func replacing(in draft: String, with skill: Skill) -> String {
        String(draft[..<start]) + "/\(skill.name) "
    }

    /// Skills whose name starts with the query first (a plugin skill's own name counts), then
    /// those that mention it in their name or description.
    func filter(_ skills: [Skill]) -> [Skill] {
        let needle = query.lowercased()
        guard !needle.isEmpty else { return skills }
        let starts = skills.filter { skill in
            let name = skill.name.lowercased()
            let own = name.split(separator: ":", maxSplits: 1).last.map(String.init) ?? name
            return name.hasPrefix(needle) || own.hasPrefix(needle)
        }
        let names = Set(starts.map(\.name))
        let mentions = skills.filter { skill in
            !names.contains(skill.name)
                && (skill.name.lowercased().contains(needle) || skill.description.lowercased().contains(needle))
        }
        return starts + mentions
    }
}

/// The list a `/` opens above the field; tapping a skill puts it in the draft.
struct SkillPicker: View {
    enum Shown: Equatable {
        case loading
        case none
        case skills([Skill])
    }

    let trigger: SkillTrigger
    let matches: Shown
    let pick: (Skill) -> Void
    @Environment(\.theme) private var theme

    /// What to show for the draft's trigger, or nil for no picker: an agent with no skills
    /// (anything but Claude) has nothing for `/` to open.
    static func shown(_ skills: [Skill]?, for trigger: SkillTrigger) -> Shown? {
        guard let skills else { return .loading }
        if skills.isEmpty { return nil }
        let found = trigger.filter(skills)
        return found.isEmpty ? Shown.none : .skills(found)
    }

    var body: some View {
        Group {
            switch matches {
            case .loading:
                note("Loading skills…")
            case .none:
                note("No skills match /\(trigger.query)")
            case let .skills(skills):
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(skills) { skill in
                            Button { pick(skill) } label: { row(skill) }
                                .buttonStyle(.plain)
                                .accessibilityLabel("/\(skill.name)")
                                .accessibilityHint(skill.description)
                        }
                    }
                    .padding(.vertical, 6)
                }
                .scrollBounceBehavior(.basedOnSize)
                // Six rows, about: enough to pick from, and the conversation still shows above.
                .frame(maxHeight: 6 * 52)
                .fixedSize(horizontal: false, vertical: true)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .glass(in: RoundedRectangle(cornerRadius: 20, style: .continuous))
    }

    private func row(_ skill: Skill) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text("/\(skill.name)")
                .font(.subheadline.weight(.semibold).monospaced())
                .foregroundStyle(.primary)
                .lineLimit(1)
            if !skill.description.isEmpty {
                Text(skill.description)
                    .font(.caption)
                    .foregroundStyle(theme.secondary)
                    .lineLimit(1)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
        .contentShape(Rectangle())
    }

    private func note(_ text: String) -> some View {
        Text(text)
            .font(.subheadline)
            .foregroundStyle(theme.secondary)
            .padding(.horizontal, 16)
            .padding(.vertical, 14)
    }
}
