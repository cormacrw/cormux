// Indexes built inside $derived are replaced whole, never mutated, so plain Map and Set are right.
/* eslint-disable svelte/prefer-svelte-reactivity */
import { convertFileSrc } from '@tauri-apps/api/core'
import type {
  RepoCommittedSetup,
  RepoGitRuntime,
  RepoRecord,
  RepoRemovalBlock,
  RepoRunCommand,
  RepoThumbnail,
} from '$lib/ipc/bindings'
import { commands } from '$lib/ipc'
import { onChange, onSnapshot } from '$lib/core/sync'
import { deepEqual } from '$lib/deep-equal'
import { reuseRows } from './reuse-rows'

/** `next`, or `previous` when they hold the same, so an unchanged snapshot invalidates nothing. */
function unlessSame<T>(previous: T, next: T): T {
  return deepEqual(previous, next) ? previous : next
}

export class ReposStore {
  // Raw and reused: nearly every view reads the repo list, so an unchanged one must stay the same object.
  items = $state.raw<RepoRecord[]>([])
  /** Default branch vs `origin`, by repo id; missing until the first read. */
  gitById = $state.raw<Record<string, RepoGitRuntime>>({})

  private readonly byId = $derived(
    new Map(this.items.map((repo) => [repo.id, repo])),
  )

  /** Each repo's run command as the core resolves it (its own, else its committed config's). */
  runCommandById = $state.raw<Record<string, RepoRunCommand>>({})

  /** The setup each repo's `.cormux/config.json` commits, which runs where Settings' is blank. */
  committedSetupById = $state.raw<Record<string, string>>({})

  private gitRead = false

  /** Why Remove would be refused now, by repo id; the core's own words. */
  removalBlockById = $state.raw<Record<string, string>>({})

  /** A loadable URL for each repo's thumbnail, by repo id; repos without one are missing. */
  thumbnailUrlById = $state.raw<Record<string, string>>({})

  /** `snapshot` replaces the commands and removal blocks; without it they stay as they are. */
  hydrate(
    items: RepoRecord[],
    snapshot?: {
      runCommands: RepoRunCommand[]
      committedSetups: RepoCommittedSetup[]
      removalBlocks: RepoRemovalBlock[]
      thumbnails: RepoThumbnail[]
    },
  ) {
    this.items = reuseRows(this.items, items)
    if (snapshot) {
      this.runCommandById = unlessSame(
        this.runCommandById,
        Object.fromEntries(
          snapshot.runCommands.map((row) => [row.repoId, row]),
        ),
      )
      this.committedSetupById = unlessSame(
        this.committedSetupById,
        Object.fromEntries(
          snapshot.committedSetups.map((row) => [
            row.repoId,
            row.setupCommands,
          ]),
        ),
      )
      this.removalBlockById = unlessSame(
        this.removalBlockById,
        Object.fromEntries(
          snapshot.removalBlocks.map((row) => [row.repoId, row.reason]),
        ),
      )
      this.thumbnailUrlById = unlessSame(
        this.thumbnailUrlById,
        Object.fromEntries(
          snapshot.thumbnails.map((row) => [
            row.repoId,
            convertFileSrc(row.path),
          ]),
        ),
      )
    }
    // After the first, the core says when the counts move (`repoGit`).
    if (!this.gitRead) {
      this.gitRead = true
      void this.refreshGit()
    }
  }

  getById(id: string) {
    return this.byId.get(id)
  }

  /** Where the repo's thumbnail loads from; null for one shown as its letter badge. */
  thumbnailUrl(id: string | null | undefined): string | null {
    return (id && this.thumbnailUrlById[id]) || null
  }

  /** The repo's default branch, as the core resolved it; '' for a repo that isn't registered. */
  defaultBranch(id: string): string {
    return this.byId.get(id)?.defaultBranch ?? ''
  }

  /** What Run starts in the repo's workspaces unless one sets its own; '' for nothing. */
  runCommand(id: string | undefined): string {
    return (id && this.runCommandById[id]?.command) || ''
  }

  /** Re-reads the counts; call after a fetch or pull moves `origin` or the branch. */
  async refreshGit() {
    const result = await commands.getRepoGit()
    if (result.status !== 'ok') return
    this.gitById = Object.fromEntries(
      result.data.map((row) => [row.repoId, row]),
    )
  }
}

export const repos = new ReposStore()

onSnapshot((snapshot) =>
  repos.hydrate(snapshot.persisted.repos, {
    runCommands: snapshot.repoRunCommands,
    committedSetups: snapshot.repoCommittedSetups,
    removalBlocks: snapshot.repoRemovalBlocks,
    thumbnails: snapshot.repoThumbnails,
  }),
)
onChange((change) => {
  if (change === 'gap' || change.repoGit) void repos.refreshGit()
})
