import { onSnapshot } from '$lib/core/sync'

/** The workspaces that need you, by the core's rule (`workspaces::needs_attention`). */
class Attention {
  private ids = $state.raw<ReadonlySet<string>>(new Set())

  hydrate(ids: string[]) {
    // The same set again leaves every reader (the whole sidebar) alone.
    if (ids.length === this.ids.size && ids.every((id) => this.ids.has(id)))
      return
    this.ids = new Set(ids)
  }

  needsYou(workspaceId: string): boolean {
    return this.ids.has(workspaceId)
  }
}

export const attention = new Attention()

onSnapshot((snapshot) => attention.hydrate(snapshot.workspacesNeedingAttention))
