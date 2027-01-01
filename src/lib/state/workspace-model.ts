import {
  WORKING_THREAD_STATUSES,
  type ScheduledRow,
  type Snapshot,
  type ThreadStatus,
  type WorkspaceAppStatus,
  type WorkspaceKind,
  type WorkspaceLifecycle,
  type WorkspaceRunCommand,
} from '$lib/ipc/bindings'
import { workspaceActivity } from './activity'

/** What only the running app knows about a workspace: its dev server and git state. */
export type WorkspaceRuntime = {
  appStatus: WorkspaceAppStatus
  port: number | null
  /** The app announced an `https://` URL. */
  https: boolean
  behind: number
  exitCode: number | null
}

export const IDLE_RUNTIME: WorkspaceRuntime = Object.freeze({
  appStatus: 'stopped',
  port: null,
  https: false,
  behind: 0,
  exitCode: null,
})

export type Workspace = {
  id: string
  repoId: string
  worktreePath: string
  name: string
  branch: string
  /** The branch it's compared with and pulls from. */
  base: string
  kind: WorkspaceKind
  lifecycle: WorkspaceLifecycle
  activityText: string
  pendingApprovals: number
  createdAtMs: number | null
  summary: string | null
  prNumber: number | null
  prHtmlUrl: string | null
  /** The PR GitHub merged from its branch, once the core has seen it merge. */
  mergedPrNumber: number | null
  /** The setup command that failed and its exit code, once setup failed at one. */
  setupFailure: { command: string; exitCode: number } | null
  /** Why its branch can't be switched now; null when it can. */
  branchLock: string | null
  /** Why Run can't start the app now; null when it can. */
  runBlock: string | null
  /** What Run starts here (the workspace's own command, else its repo's), as the core resolved it. */
  run: Omit<WorkspaceRunCommand, 'workspaceId'> | null
  /** Its own thread, if it has one. */
  ownThreadId: string | null
  /** Its own thread is deleted once its branch's pull request is merged. */
  deleteWhenMerged: boolean
  /** The timers and watches its own thread's agent is waiting on, soonest first. */
  scheduled: ScheduledRow[]
  /** Its own thread's sub-threads still at work, which it waits on to report back. */
  subThreadsWorking: number
  runtime: WorkspaceRuntime
}

/**
 * How many of a thread's sub-threads are still at work, by the core's `working_sub_threads`: it
 * waits on their reports, so it isn't the user's move.
 */
export function workingSubThreads(
  threads: Snapshot['persisted']['threads'],
  parentId: string,
): number {
  return threads.filter(
    (row) =>
      row.parentThreadId === parentId &&
      !row.retired &&
      (row.status === 'paused' ||
        (WORKING_THREAD_STATUSES as readonly ThreadStatus[]).includes(
          row.status,
        )),
  ).length
}

/** The snapshot's live workspaces, each with its row, pending approvals and runtime. */
export function workspacesFromSnapshot(snapshot: Snapshot): Workspace[] {
  const { persisted } = snapshot
  const rows = new Map(persisted.workspaces.map((row) => [row.id, row]))
  const git = new Map(
    snapshot.workspaceGit.map((row) => [row.workspaceId, row]),
  )
  const apps = new Map(
    snapshot.workspaceApps.map((row) => [row.workspaceId, row]),
  )
  const runs = new Map(
    snapshot.workspaceRunCommands.map(({ workspaceId, ...run }) => [
      workspaceId,
      run,
    ]),
  )
  const branchLocks = new Map(
    snapshot.workspaceBranchLocks.map((lock) => [
      lock.workspaceId,
      lock.reason,
    ]),
  )
  const runBlocks = new Map(
    snapshot.workspaceRunBlocks.map((block) => [
      block.workspaceId,
      block.reason,
    ]),
  )
  const ownThreads = new Map(
    snapshot.workspaceOwnThreads.map((row) => [row.workspaceId, row.threadId]),
  )
  const deletingWhenMerged = new Set(persisted.deleteWhenMerged)
  const scheduled = new Map<string, ScheduledRow[]>()
  for (const row of persisted.scheduled) {
    scheduled.set(row.threadId, [...(scheduled.get(row.threadId) ?? []), row])
  }
  const pending = new Map(
    snapshot.workspacePendingApprovals.map((row) => [
      row.workspaceId,
      row.count,
    ]),
  )

  return snapshot.workspaces.map((record) => {
    const row = rows.get(record.id)
    const gitRow = git.get(record.id)
    const app = apps.get(record.id)
    const ownThreadId = ownThreads.get(record.id) ?? null
    const runtime = { ...IDLE_RUNTIME }
    if (gitRow) {
      runtime.behind = gitRow.behind
    }
    if (app) {
      runtime.appStatus = app.status
      runtime.port = app.port
      runtime.https = app.https
      runtime.exitCode = app.exitCode
    }
    return {
      id: record.id,
      repoId: record.repoId,
      worktreePath: record.worktreePath,
      name: record.name,
      branch: record.branch,
      base: record.base,
      kind: record.kind,
      lifecycle: record.status,
      activityText: workspaceActivity(record),
      pendingApprovals: pending.get(record.id) ?? 0,
      createdAtMs: row?.createdAtMs ?? null,
      summary: row?.summary ?? null,
      prNumber: row?.prNumber ?? null,
      prHtmlUrl: row?.prHtmlUrl ?? null,
      mergedPrNumber: row?.mergedPrNumber ?? null,
      setupFailure:
        record.activity.kind === 'setupFailed' &&
        record.activity.command != null &&
        record.activity.exitCode != null
          ? {
              command: record.activity.command,
              exitCode: record.activity.exitCode,
            }
          : null,
      branchLock: branchLocks.get(record.id) ?? null,
      runBlock: runBlocks.get(record.id) ?? null,
      run: runs.get(record.id) ?? null,
      ownThreadId,
      deleteWhenMerged:
        ownThreadId != null && deletingWhenMerged.has(ownThreadId),
      scheduled: (ownThreadId && scheduled.get(ownThreadId)) || [],
      subThreadsWorking: ownThreadId
        ? workingSubThreads(persisted.threads, ownThreadId)
        : 0,
      runtime,
    }
  })
}
