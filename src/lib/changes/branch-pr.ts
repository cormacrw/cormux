import type { StackPrState, StackPullRequest } from '$lib/ipc/bindings'
import type { PullRequest } from '$lib/state/prs.svelte'
import { prByNumber, prForBranch } from '$lib/state/pr-lookup'

export type BranchPr = {
  number: number
  url: string | null
  state: StackPrState
  /** The synced PR, when Cormux has it, for the status label. */
  synced: PullRequest | undefined
}

/**
 * The pull request for a branch, wherever it was opened: the one the workspace opened from it,
 * a synced open PR with this head branch, or the one gh-stack knows.
 */
export function branchPullRequest(input: {
  items: PullRequest[]
  repoId: string
  branch: string
  /** The PR the workspace opened, when `branch` is the one it opened it from. */
  opened: { number: number; url: string | null } | null
  stackPr: StackPullRequest | null | undefined
  /** The PR GitHub says merged from this branch, for a branch gh-stack doesn't know. */
  mergedNumber?: number
}): BranchPr | null {
  const { items, repoId, branch, opened, stackPr, mergedNumber } = input
  const stateOf = (number: number): StackPrState => {
    if (stackPr?.number === number) return stackPr.state
    return mergedNumber === number ? 'merged' : 'open'
  }
  if (opened) {
    const synced = prByNumber(items, repoId, opened.number)
    return {
      number: opened.number,
      url: synced?.htmlUrl ?? opened.url,
      state: stateOf(opened.number),
      synced,
    }
  }
  const synced = prForBranch(items, repoId, branch)
  if (synced) {
    return {
      number: synced.num,
      url: synced.htmlUrl,
      state: stateOf(synced.num),
      synced,
    }
  }
  if (stackPr) {
    const known = prByNumber(items, repoId, stackPr.number)
    return {
      number: stackPr.number,
      url: known?.htmlUrl ?? stackPr.url,
      state: stackPr.state,
      synced: known,
    }
  }
  // Opened outside Cormux: once merged it leaves the synced list, which holds open PRs only.
  if (mergedNumber != null) {
    const known = prByNumber(items, repoId, mergedNumber)
    return {
      number: mergedNumber,
      url: known?.htmlUrl ?? null,
      state: 'merged',
      synced: known,
    }
  }
  return null
}
