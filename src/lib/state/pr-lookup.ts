import type { PullRequest } from './prs.svelte'

type PrIndex = {
  byRepoBranch: Map<string, PullRequest>
  byRepoNum: Map<string, PullRequest>
  byFullNameNum: Map<string, PullRequest>
}

// The store reuses its list until a sync changes it, so each list is indexed once, not once per
// sidebar row that asks.
const indexes = new WeakMap<PullRequest[], PrIndex>()

const key = (scope: string, part: string | number) => `${scope}\u0000${part}`

function indexFor(items: PullRequest[]): PrIndex {
  let index = indexes.get(items)
  if (index) return index
  index = {
    byRepoBranch: new Map(),
    byRepoNum: new Map(),
    byFullNameNum: new Map(),
  }
  // The first match wins, as a scan of the list would find it.
  const add = (map: Map<string, PullRequest>, at: string, pr: PullRequest) => {
    if (!map.has(at)) map.set(at, pr)
  }
  for (const pr of items) {
    // A PR in a repo Cormux doesn't have matches no repo id.
    if (pr.repoId !== null) {
      add(index.byRepoBranch, key(pr.repoId, pr.head), pr)
      add(index.byRepoNum, key(pr.repoId, pr.num), pr)
    }
    add(index.byFullNameNum, key(pr.repoFullName, pr.num), pr)
  }
  indexes.set(items, index)
  return index
}

/** The synced pull request whose head is `branch` in the repo; the one rule every view uses. */
export function prForBranch(
  items: PullRequest[],
  repoId: string,
  branch: string,
): PullRequest | undefined {
  return indexFor(items).byRepoBranch.get(key(repoId, branch))
}

export function prByNumber(
  items: PullRequest[],
  repoId: string,
  num: number,
): PullRequest | undefined {
  return indexFor(items).byRepoNum.get(key(repoId, num))
}

/** By GitHub's own name for the repo, for a PR link that may be in a repo Cormux doesn't have. */
export function prByFullName(
  items: PullRequest[],
  repoFullName: string,
  num: number,
): PullRequest | undefined {
  return indexFor(items).byFullNameNum.get(key(repoFullName, num))
}
