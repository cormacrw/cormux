import { nav } from '$lib/core/nav.svelte'
import {
  latestThread,
  nestThreadList,
  nextThreadAfterSend,
  recentThreads,
  sortThreadList,
  splitThreadList,
  type ThreadUrgency,
} from '$lib/sidebar/thread-list'
import { splitSnoozed } from '$lib/sidebar/snooze'
import { snoozes } from '$lib/sidebar/snooze-store.svelte'
import { seen } from '$lib/sidebar/seen-store.svelte'
import { settings } from '$lib/settings/store.svelte'
import { attention } from '$lib/state/attention.svelte'
import { repos } from '$lib/state/repos.svelte'
import { scratches } from '$lib/state/scratches.svelte'
import { threadActivity } from '$lib/state/thread-activity.svelte'
import { threads } from '$lib/state/threads.svelte'
import { workspaces, type Workspace } from '$lib/state/workspaces.svelte'

type ThreadListItem = {
  /** The workspace id, or the scratch id for a read-only scratch. */
  id: string
  title: string
  repoId: string | null
  repoName: string | null
  branch: string | null
  urgency: ThreadUrgency
  activityAtMs: number
  /** Null for a scratch, which is kept to read. */
  workspace: Workspace | null
  /** The workspace whose thread started this one, and what it's called. */
  parentId: string | null
  parentTitle: string | null
}

/** A row in the list, which `nested` draws under its parent. */
export type ThreadListRowItem = ThreadListItem & {
  nested: boolean
  /** When a snoozed thread comes back; null when it isn't snoozed. */
  snoozedUntilMs?: number | null
}

/**
 * The sidebar's list: every thread, what needs you first, with working threads and snoozed ones
 * in sections of their own. ⌘1–⌘9 and the Ctrl+Tab list follow the workspaces in it, collapsed or not.
 */
class ThreadList {
  readonly items = $derived.by((): ThreadListItem[] => {
    const activity = threadActivity.atMs
    const rows = workspaces.liveItems.map((workspace) => {
      const thread = threads.liveFor(workspace.id)
      const parentThread = thread?.parentThreadId
        ? threads.getById(thread.parentThreadId)
        : undefined
      const parent =
        parentThread && workspaces.getById(parentThread.workspaceId)
      return {
        id: workspace.id,
        title: workspace.name,
        repoId: workspace.repoId,
        repoName: repos.getById(workspace.repoId)?.name || null,
        branch: workspace.branch,
        urgency: attention.needsYou(workspace.id)
          ? ('attention' as const)
          : ('quiet' as const),
        activityAtMs:
          (thread && activity[thread.id]) || (workspace.createdAtMs ?? 0),
        workspace,
        parentId: parent?.id ?? null,
        parentTitle: parent?.name ?? null,
      }
    })
    const legacy = scratches.items.map((scratch) => ({
      id: scratch.id,
      title: scratch.title,
      repoId: scratch.repoId,
      repoName: repos.getById(scratch.repoId)?.name ?? scratch.repoId,
      branch: null,
      urgency: 'quiet' as const,
      activityAtMs: activity[scratch.threadId] || (scratch.createdAtMs ?? 0),
      workspace: null,
      parentId: null,
      parentTitle: null,
    }))
    return sortThreadList([...rows, ...legacy])
  })

  readonly sections = $derived.by(() => {
    // A snooze moves the thread at once, even the one you're on: you asked it to go.
    const { awake, snoozed } = splitSnoozed(
      this.items,
      snoozes.until,
      snoozes.nowMs,
    )
    const { threads, working } = splitThreadList(
      awake,
      nav.view === 'workspace' ? nav.workspaceId : null,
    )
    return {
      threads: nestThreadList(threads),
      working: nestThreadList(working),
      // Soonest back first.
      snoozed: nestThreadList(
        [...snoozed].sort(
          (a, b) => (snoozes.until[a.id] ?? 0) - (snoozes.until[b.id] ?? 0),
        ),
      ).map((item) => ({
        ...item,
        snoozedUntilMs: snoozes.until[item.id] ?? null,
      })),
    }
  })

  /** The workspace ⌘↵ moves on to from `currentId`, by the setting; null to stay. */
  nextAfterSend(currentId: string): Workspace | null {
    const next = nextThreadAfterSend(
      this.sections.threads,
      currentId,
      settings.values.sendAndNext,
      (item) => seen.isUnread(item.id, item.activityAtMs),
    )
    return next?.workspace ?? null
  }

  /** The workspace ⌘U opens from `currentId`: the latest one, snoozed ones aside. */
  latest(currentId: string | null): Workspace | null {
    const { awake } = splitSnoozed(this.items, snoozes.until, snoozes.nowMs)
    return latestThread(awake, currentId)?.workspace ?? null
  }

  /** The `count` workspaces with the latest activity, the one on `currentId` and snoozed ones aside. */
  recent(currentId: string | null, count: number): Workspace[] {
    const { awake } = splitSnoozed(this.items, snoozes.until, snoozes.nowMs)
    return recentThreads(awake, currentId, count).flatMap((item) =>
      item.workspace ? [item.workspace] : [],
    )
  }

  readonly ordered = $derived(
    [
      ...this.sections.threads,
      ...this.sections.working,
      ...this.sections.snoozed,
    ].flatMap((item) => (item.workspace ? [item.workspace] : [])),
  )
}

export const sidebarWorkspaces = new ThreadList()
