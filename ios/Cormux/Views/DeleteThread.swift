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

/// Asks before a deletion that loses uncommitted work, and says when one didn't go through.
/// It sits at the root: the thread's own screen is gone by the time the Mac answers.
private struct DeletionAlerts: ViewModifier {
    @Environment(RunnerClient.self) private var client

    func body(content: Content) -> some View {
        @Bindable var client = client
        content
            .alert(
                "Delete this thread?",
                isPresented: Binding(
                    get: { client.confirmingDeletion != nil },
                    set: { if !$0 { client.confirmingDeletion = nil } }
                ),
                presenting: client.confirmingDeletion
            ) { deletion in
                Button("Delete", role: .destructive) { client.confirmDelete(deletion) }
                Button("Cancel", role: .cancel) {}
            } message: { deletion in
                Text("“\(deletion.thread.title)” goes for good. \(deletion.message)")
            }
            .alert(
                "Couldn’t delete the thread",
                isPresented: Binding(
                    get: { client.deletionFailure != nil },
                    set: { if !$0 { client.deletionFailure = nil } }
                ),
                presenting: client.deletionFailure
            ) { _ in
                Button("OK") {}
            } message: { text in
                Text(text)
            }
            .onChange(of: client.deletionFailure) { _, failure in
                if failure != nil { Haptics.failed() }
            }
    }
}

extension View {
    /// Hosts the questions and failures of deleting threads, wherever the user has gone since.
    func deletionAlerts() -> some View {
        modifier(DeletionAlerts())
    }
}
