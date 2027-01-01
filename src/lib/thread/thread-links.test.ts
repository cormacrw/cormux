import { describe, expect, it } from 'vitest'
import type { Thread } from '$lib/state/threads.svelte'
import type { Workspace } from '$lib/state/workspaces.svelte'
import { threadLinks } from './thread-links'

const thread = (id: string, patch: Partial<Thread> = {}) =>
  ({
    id,
    workspaceId: `ws-${id}`,
    status: 'idle',
    activity: 'Idle',
    parentThreadId: null,
    startedByThreadId: null,
    ...patch,
  }) as Thread

const workspace = (id: string, patch: Partial<Workspace> = {}) =>
  ({
    id,
    name: `Work on ${id}`,
    lifecycle: 'ready',
    pendingApprovals: 0,
    activityText: 'Idle',
    ...patch,
  }) as Workspace

function links(
  open: Thread,
  threads: Thread[],
  workspaces: Workspace[] = threads.map((row) => workspace(row.workspaceId)),
) {
  return threadLinks(open, {
    thread: (id) => threads.find((row) => row.id === id),
    startedBy: (id) => threads.filter((row) => row.startedByThreadId === id),
    workspace: (id) => workspaces.find((row) => row.id === id),
  })
}

describe('threadLinks', () => {
  it('lists what a thread started, telling a sub-thread from one left to the user', () => {
    const lead = thread('lead')
    const sub = thread('sub', {
      startedByThreadId: 'lead',
      parentThreadId: 'lead',
      status: 'running',
      activity: 'Working',
    })
    const own = thread('own', { startedByThreadId: 'lead' })
    expect(links(lead, [lead, sub, own])).toMatchObject([
      {
        threadId: 'sub',
        workspaceId: 'ws-sub',
        title: 'Work on ws-sub',
        direction: 'started',
        relation: 'Sub-thread',
        subThread: true,
        status: 'Working',
        tone: 'working',
      },
      {
        threadId: 'own',
        direction: 'started',
        relation: 'Started from here',
        subThread: false,
        tone: 'quiet',
      },
    ])
  })

  it('points a started thread back at its starter', () => {
    const lead = thread('lead')
    const sub = thread('sub', { startedByThreadId: 'lead' })
    expect(links(sub, [lead, sub])).toMatchObject([
      {
        threadId: 'lead',
        direction: 'starter',
        relation: 'Started this thread',
      },
    ])
  })

  it('says when one is waiting on an approval or failed to set up', () => {
    const lead = thread('lead')
    const stuck = thread('stuck', { startedByThreadId: 'lead' })
    const broken = thread('broken', { startedByThreadId: 'lead' })
    const found = links(
      lead,
      [lead, stuck, broken],
      [
        workspace('ws-stuck', { pendingApprovals: 1 }),
        workspace('ws-broken', {
          lifecycle: 'provisioningFailed',
          activityText: 'Setup failed',
        }),
      ],
    )
    expect(found.map((row) => [row.status, row.tone])).toEqual([
      ['1 approval waiting', 'attention'],
      ['Setup failed', 'failed'],
    ])
  })

  it('leaves out a thread whose workspace is gone', () => {
    const lead = thread('lead')
    const closed = thread('closed', { startedByThreadId: 'lead' })
    expect(links(lead, [lead, closed], [])).toEqual([])
    expect(links(closed, [closed])).toEqual([])
  })
})
