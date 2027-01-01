import { describe, expect, it } from 'vitest'
import type { ThreadStatus, WorkspaceLifecycle } from '$lib/ipc/bindings'
import attentionCases from '$lib/ipc/rule-cases/needs-attention.json?raw'
import { needsAttention } from './attention'
import { workingSubThreads } from '$lib/state/workspace-model'

/** The cases the core's `workspaces::needs_attention` is tested against. */
const cases = JSON.parse(attentionCases) as {
  lifecycle: WorkspaceLifecycle
  own: ThreadStatus | null
  pending: number
  scheduled?: boolean
  needsAttention: boolean
}[]

describe('the harness says a workspace needs you as the core does', () => {
  it.each(cases)(
    '$lifecycle, own $own, $pending pending, scheduled $scheduled',
    (row) => {
      expect(
        needsAttention(row.lifecycle, row.own, row.pending, row.scheduled),
      ).toBe(row.needsAttention)
    },
  )
})

describe('workingSubThreads', () => {
  const thread = (
    id: string,
    status: ThreadStatus,
    parentThreadId: string | null,
    retired = false,
  ) =>
    ({ id, status, parentThreadId, retired }) as Parameters<
      typeof workingSubThreads
    >[0][number]

  it('counts the sub-threads still at work, which the parent waits on', () => {
    const threads = [
      thread('a', 'running', 'lead'),
      thread('b', 'provisioning', 'lead'),
      thread('c', 'paused', 'lead'),
      thread('d', 'idle', 'lead'),
      thread('e', 'running', 'lead', true),
      thread('f', 'running', 'other'),
      thread('g', 'running', null),
    ]
    expect(workingSubThreads(threads, 'lead')).toBe(3)
  })
})
