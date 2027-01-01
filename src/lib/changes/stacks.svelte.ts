import { commands, type CoreError } from '$lib/ipc'
import type {
  StackBranch,
  StackBranchPr,
  StackPullRequest,
  WorkspaceStack,
  WorkspaceStackPrs,
} from '$lib/ipc/bindings'
import { latestRequests } from '$lib/core/owner-scoped'

class StacksStore {
  byWorkspace = $state<Record<string, WorkspaceStack>>({})
  loading = $state<Record<string, boolean>>({})
  /** PR states from the background refresh, newer than `byWorkspace` until it's read again. */
  prsByWorkspace = $state<Record<string, WorkspaceStackPrs>>({})

  get(workspaceId: string): WorkspaceStack | undefined {
    return this.byWorkspace[workspaceId]
  }

  branchFor(workspaceId: string, branch: string): StackBranch | undefined {
    return this.byWorkspace[workspaceId]?.branches.find(
      (level) => level.name === branch,
    )
  }

  /** The PR on one of a workspace's stacked branches, from whichever read is newest. */
  prFor(
    workspaceId: string,
    branch: string,
  ): StackPullRequest | null | undefined {
    const fresh = this.prsByWorkspace[workspaceId]
    if (fresh) return fresh.branches.find((level) => level.name === branch)?.pr
    return this.branchFor(workspaceId, branch)?.pr
  }

  /** Whether the last read found the workspace's branch in a stack. */
  isStacked(workspaceId: string): boolean {
    const fresh = this.prsByWorkspace[workspaceId]
    if (fresh) return fresh.stacked
    return this.get(workspaceId)?.status === 'stacked'
  }

  private readonly loads = latestRequests()
  private readonly prLoads = latestRequests()

  /**
   * Reads only the stack's PR states (`gh stack view`, no git), for the background refresh, and
   * patches them into a stack already read, leaving its counts and checks as they were.
   */
  async loadPrs(workspaceId: string): Promise<CoreError | null> {
    const isLatest = this.prLoads(workspaceId)
    const result = await commands.getWorkspaceStackPrs(workspaceId)
    if (!isLatest()) return null
    if (result.status === 'error') return result.error
    this.prsByWorkspace[workspaceId] = result.data
    const stack = this.byWorkspace[workspaceId]
    if (stack && result.data.stacked) {
      const byName = new Map<string, StackBranchPr>(
        result.data.branches.map((level) => [level.name, level]),
      )
      for (const level of stack.branches) {
        const fresh = byName.get(level.name)
        if (!fresh) continue
        level.merged = fresh.merged
        level.queued = fresh.queued
        level.pr = fresh.pr
      }
    }
    return null
  }

  /** Reads the stack again; a reply that a newer read overtook is dropped. */
  async load(workspaceId: string): Promise<CoreError | null> {
    const isLatest = this.loads(workspaceId)
    // This read answers for the PRs too, so a PR read already on its way is older than it.
    this.prLoads(workspaceId)
    this.loading[workspaceId] = true
    const result = await commands.getWorkspaceStack(workspaceId)
    if (!isLatest()) return null
    this.loading[workspaceId] = false
    if (result.status === 'error') return result.error
    this.byWorkspace[workspaceId] = result.data
    delete this.prsByWorkspace[workspaceId]
    return null
  }
}

export const stacks = new StacksStore()
