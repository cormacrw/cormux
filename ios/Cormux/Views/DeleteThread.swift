import SwiftUI

/// A thread the user asked to delete, with what the Mac says that takes with it.
struct ThreadDeletion: Equatable {
    var thread: ThreadSummary
    var preview: TeardownPreview

    /// Whether to confirm first: the Mac says so when the worktree has uncommitted changes.
    var asksFirst: Bool { preview.dataLoss?.askFirst ?? true }

    var message: String {
        var parts = [
            preview.deleteBranchDefault
                ? "Its worktree and its branch \(preview.branch) are deleted from your Mac."
                : "Its worktree is deleted from your Mac. The branch \(preview.branch) is kept.",
        ]
        if let warning = preview.dataLoss?.warning, !warning.isEmpty { parts.append(warning) }
        return parts.joined(separator: " ")
    }
}

private struct ThreadDeleter: ViewModifier {
    @Binding var target: ThreadSummary?
    var onDeleted: (ThreadSummary) -> Void
    @Environment(RunnerClient.self) private var client
    @State private var asking: ThreadDeletion?
    @State private var failure: String?

    func body(content: Content) -> some View {
        content
            .onChange(of: target) { _, thread in
                guard let thread else { return }
                target = nil
                Task {
                    do {
                        let preview = try await client.deletePreview(threadId: thread.id)
                        let deletion = ThreadDeletion(thread: thread, preview: preview)
                        // Only uncommitted work is lost for good; anything else goes without asking.
                        if deletion.asksFirst {
                            asking = deletion
                        } else {
                            delete(deletion)
                        }
                    } catch {
                        failure = error.localizedDescription
                    }
                }
            }
            .alert(
                "Delete this thread?",
                isPresented: Binding(get: { asking != nil }, set: { if !$0 { asking = nil } }),
                presenting: asking
            ) { deletion in
                Button("Delete", role: .destructive) { delete(deletion) }
                Button("Cancel", role: .cancel) {}
            } message: { deletion in
                Text("“\(deletion.thread.title)” goes for good. \(deletion.message)")
            }
            .alert(
                "Couldn’t delete the thread",
                isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } }),
                presenting: failure
            ) { _ in
                Button("OK") {}
            } message: { text in
                Text(text)
            }
    }

    private func delete(_ deletion: ThreadDeletion) {
        Task {
            do {
                try await client.delete(
                    threadId: deletion.thread.id,
                    deleteBranch: deletion.preview.deleteBranchDefault
                )
                onDeleted(deletion.thread)
            } catch {
                Haptics.failed()
                failure = error.localizedDescription
            }
        }
    }
}

extension View {
    /// Deletes the thread put in `target`, asking first only when it has uncommitted work.
    func deletesThread(
        _ target: Binding<ThreadSummary?>,
        onDeleted: @escaping (ThreadSummary) -> Void = { _ in }
    ) -> some View {
        modifier(ThreadDeleter(target: target, onDeleted: onDeleted))
    }
}
