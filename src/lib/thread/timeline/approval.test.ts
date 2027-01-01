import { describe, expect, it } from 'vitest'
import type { ApprovalRow, TranscriptEvent } from '$lib/ipc/bindings'
import { ThreadViewBuilder } from '../thread-view'
import { approvalItem, groupApprovals } from './approval'

const request: Extract<TranscriptEvent, { type: 'permission' }> = {
  type: 'permission',
  id: 'p1',
  tool_call_id: null,
  card: {
    title: 'Use Bash',
    what: 'pnpm test',
    why: 'Bash',
    okLabel: 'Approve',
    noLabel: 'Deny',
    questions: [],
    answers: {},
  },
  tool: 'Bash',
  role: { kind: 'command', command: 'pnpm test', description: null },
  detail: 'pnpm test',
  auto_approved: false,
}

describe('approvalItem', () => {
  it('shows the request’s own card until its row arrives', () => {
    const item = approvalItem(request, 1, 0, [])
    expect([item.title, item.what, item.why, item.state]).toEqual([
      'Use Bash',
      'pnpm test',
      'Bash',
      'pending',
    ])
  })

  it('shows the card as the row has it once answered', () => {
    const row: ApprovalRow = {
      id: 'p1',
      threadId: 't1',
      status: 'denied',
      tool: 'execute',
      payload: { ...request.card, resolvedAtMs: 5, denyReason: 'not now' },
    }
    const item = approvalItem(request, 1, 0, [row])
    expect([item.state, item.doneAtMs]).toEqual(['denied', 5])
  })
})

describe('groupApprovals', () => {
  const row = (
    id: string,
    threadId: string,
    status: ApprovalRow['status'] = 'pending',
  ): ApprovalRow => ({
    id,
    threadId,
    status,
    tool: 'Bash',
    payload: { ...request.card },
  })
  // Each snapshot reads every row into new objects.
  const snapshot = (rows: ApprovalRow[]) => structuredClone(rows)

  it('keeps a thread’s list when only another thread’s approvals change', () => {
    const first = groupApprovals(
      snapshot([row('a1', 'A'), row('b1', 'B')]),
      new Map(),
    )
    const next = groupApprovals(
      snapshot([row('a1', 'A'), row('b1', 'B', 'approved'), row('b2', 'B')]),
      first,
    )
    expect(next.get('A')).toBe(first.get('A'))
    expect(next.get('B')).not.toBe(first.get('B'))
    expect(next.get('B')?.map((r) => r.status)).toEqual(['approved', 'pending'])
  })

  it('hands back the same map when nothing changed', () => {
    const first = groupApprovals(snapshot([row('a1', 'A')]), new Map())
    expect(groupApprovals(snapshot([row('a1', 'A')]), first)).toBe(first)
  })

  it('drops a thread whose approvals are gone', () => {
    const first = groupApprovals(
      snapshot([row('a1', 'A'), row('b1', 'B')]),
      new Map(),
    )
    const next = groupApprovals(snapshot([row('a1', 'A')]), first)
    expect(next.has('B')).toBe(false)
    expect(next.get('A')).toBe(first.get('A'))
  })

  it('leaves the open thread’s view alone when another thread gets an approval', () => {
    const events = [
      {
        seq: 1,
        atMs: 1,
        conversation: 'first',
        event: request as TranscriptEvent,
      },
    ]
    const view = (approvals: Map<string, ApprovalRow[]>) => ({
      events,
      approvals: approvals.get('A') ?? [],
      meta: undefined,
      currentTool: null,
      hasOlder: false,
      generation: 0,
    })
    const builder = new ThreadViewBuilder()
    const first = groupApprovals(
      snapshot([row('p1', 'A'), row('b1', 'B')]),
      new Map(),
    )
    const before = builder.view(view(first))
    const next = groupApprovals(
      snapshot([row('p1', 'A'), row('b1', 'B', 'approved')]),
      first,
    )
    // The same view object: nothing was folded again.
    expect(builder.view(view(next))).toBe(before)
  })
})
