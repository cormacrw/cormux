// Indexes built inside $derived are replaced whole, never mutated, so plain Map and Set are right.
/* eslint-disable svelte/prefer-svelte-reactivity */
import type { Snapshot, ThreadRole, ThreadStatus } from '$lib/ipc/bindings'
import type { ThreadUsage } from '$lib/usage/usage'
import { onSnapshot } from '$lib/core/sync'
import { threadActivity } from './activity'
import { reuseRows } from './reuse-rows'

export type Thread = {
  id: string
  workspaceId: string
  /** Display text: `Lead`, `Reviewer`, or what an agent named it. */
  role: string
  /** Set on the workspace's own Lead or Reviewer. */
  ownRole?: ThreadRole | null
  /** The workspace's own thread, as the core picks it: the one it still talks to. */
  own: boolean
  engine: string
  status: ThreadStatus
  activity: string
  /** The engine has a session the thread would resume, so New session has something to forget. */
  hasSession: boolean
  usage: ThreadUsage
  /** Readable but can't be continued: a workspace's older thread. */
  retired: boolean
  /** The thread this one reports to, when an agent started it as a sub-thread. */
  parentThreadId: string | null
  /** The thread that started this one, when an agent did, sub-thread or not. */
  startedByThreadId: string | null
}

/** The snapshot's workspace threads, grouped in workspace order and created order within one. */
export function threadsFromSnapshot(snapshot: Snapshot): Thread[] {
  const { persisted } = snapshot
  const records = new Map(
    snapshot.workspaces.map((ws, index) => [ws.id, { ws, index }]),
  )
  const own = new Set(snapshot.workspaceOwnThreads.map((row) => row.threadId))
  const items = persisted.threads.map((thread): Thread => {
    const ws = records.get(thread.workspaceId)?.ws
    return {
      id: thread.id,
      workspaceId: thread.workspaceId,
      role: thread.title,
      ownRole: thread.role,
      own: own.has(thread.id),
      engine: thread.engine,
      status: thread.status,
      activity: threadActivity(thread.status, ws?.activity),
      hasSession: thread.sessionId != null,
      retired: thread.retired,
      parentThreadId: thread.parentThreadId,
      startedByThreadId: thread.startedByThreadId,
      usage: {
        usedTokens: thread.usedTokens,
        contextSize: thread.contextSize,
        costUsd: thread.costUsd,
      },
    }
  })
  // The first tab is the workspace's own thread; ids are random, so sorting by id would shuffle.
  const order = (thread: Thread) => records.get(thread.workspaceId)?.index ?? 0
  return items.sort((a, b) => order(a) - order(b))
}

const NO_THREADS: Thread[] = []

export class ThreadsStore {
  items = $state.raw<Thread[]>([])

  // Lookups are indexed once per list, not scanned per caller: the sidebar, header, palette
  // and composer all ask by id or workspace on every snapshot.
  private readonly byId = $derived(
    new Map(this.items.map((thread) => [thread.id, thread])),
  )

  private readonly byWorkspace = $derived.by(() => {
    const map = new Map<string, Thread[]>()
    for (const thread of this.items) {
      const list = map.get(thread.workspaceId)
      if (list) list.push(thread)
      else map.set(thread.workspaceId, [thread])
    }
    return map
  })

  private readonly byParent = $derived.by(() => {
    const map = new Map<string, Thread[]>()
    for (const thread of this.items) {
      if (!thread.parentThreadId) continue
      const list = map.get(thread.parentThreadId)
      if (list) list.push(thread)
      else map.set(thread.parentThreadId, [thread])
    }
    return map
  })

  private readonly byStarter = $derived.by(() => {
    const map = new Map<string, Thread[]>()
    for (const thread of this.items) {
      if (!thread.startedByThreadId) continue
      const list = map.get(thread.startedByThreadId)
      if (list) list.push(thread)
      else map.set(thread.startedByThreadId, [thread])
    }
    return map
  })

  hydrate(items: Thread[]) {
    this.items = reuseRows(this.items, items)
  }

  /** The workspace's threads in creation order; the same array until the list changes. */
  forWorkspace(workspaceId: string): Thread[] {
    return this.byWorkspace.get(workspaceId) ?? NO_THREADS
  }

  /** The workspace's own thread. */
  liveFor(workspaceId: string) {
    return this.forWorkspace(workspaceId).find((thread) => thread.own)
  }

  /** The thread a workspace shows: the one asked for, else its own, else its first. */
  shownIn(workspaceId: string, threadId?: string | null): Thread | undefined {
    const list = this.forWorkspace(workspaceId)
    return (
      list.find((thread) => thread.id === threadId) ??
      this.liveFor(workspaceId) ??
      list[0]
    )
  }

  childrenOf(threadId: string): Thread[] {
    return this.byParent.get(threadId) ?? NO_THREADS
  }

  /** The threads this one's agent started, sub-threads or not; the same array until it changes. */
  startedBy(threadId: string): Thread[] {
    return this.byStarter.get(threadId) ?? NO_THREADS
  }

  retiredFor(workspaceId: string) {
    return this.forWorkspace(workspaceId).filter((thread) => thread.retired)
  }

  getById(id: string) {
    return this.byId.get(id)
  }
}

export const threads = new ThreadsStore()

onSnapshot((snapshot) => threads.hydrate(threadsFromSnapshot(snapshot)))
