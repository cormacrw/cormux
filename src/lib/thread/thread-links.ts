import { isAgentWorking, workspaceStatusLine } from '$lib/state/activity'
import type { Thread } from '$lib/state/threads.svelte'
import type { Workspace } from '$lib/state/workspaces.svelte'

/** Another thread tied to the open one by `create_thread`, as the Related threads card lists it. */
export type ThreadLink = {
  threadId: string
  workspaceId: string
  title: string
  /** `starter` started the open thread; `started` was started from it. */
  direction: 'starter' | 'started'
  /** How the two are tied, in words. */
  relation: string
  /** Started with `sub_thread`, so it reports back here. The card doesn't spell it out. */
  subThread: boolean
  status: string
  /** `attention` is stuck on an approval; `failed` never got set up. */
  tone: 'quiet' | 'working' | 'attention' | 'failed'
}

type Lookup = {
  thread: (id: string) => Thread | undefined
  startedBy: (id: string) => Thread[]
  workspace: (id: string) => Workspace | undefined
}

/**
 * The thread that started `thread`, then the threads it started, oldest first. One whose
 * workspace is closed or being deleted has nothing to open, so it is left out.
 */
export function threadLinks(thread: Thread, lookup: Lookup): ThreadLink[] {
  const link = (
    other: Thread | undefined,
    direction: ThreadLink['direction'],
    relation: string,
    subThread = false,
  ): ThreadLink[] => {
    const workspace = other && lookup.workspace(other.workspaceId)
    if (!other || !workspace || workspace.lifecycle === 'tearingDown') return []
    const line = workspaceStatusLine(workspace)
    const waiting = !line.failed && workspace.pendingApprovals > 0
    return [
      {
        threadId: other.id,
        workspaceId: workspace.id,
        title: workspace.name,
        direction,
        relation,
        subThread,
        // Otherwise the thread's own word for it, which the dot's tone is read from too.
        status: line.failed || waiting ? line.text : other.activity,
        tone: line.failed
          ? 'failed'
          : waiting
            ? 'attention'
            : isAgentWorking(other.status)
              ? 'working'
              : 'quiet',
      },
    ]
  }
  const starter = thread.startedByThreadId
    ? lookup.thread(thread.startedByThreadId)
    : undefined
  return [
    ...link(starter, 'starter', 'Started this thread'),
    ...lookup.startedBy(thread.id).flatMap((started) => {
      const sub = started.parentThreadId === thread.id
      return link(
        started,
        'started',
        sub ? 'Sub-thread' : 'Started from here',
        sub,
      )
    }),
  ]
}
