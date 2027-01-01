import { describe, expect, it } from 'vitest'
import type { TimelineStep, ToolRole, TranscriptEvent } from '$lib/ipc/bindings'
import { TimelineBuilder } from '$lib/thread/timeline/builder'
import type { RunStep, TimelineItem } from '$lib/thread/timeline-types'
import { stepIcon } from './step-icons'
import {
  iconTone,
  newChips,
  runCollapses,
  stepChips,
  stepStatus,
  toolIcon,
} from './tool-run'

function build(...events: TranscriptEvent[]): TimelineItem[] {
  return new TimelineBuilder().build({
    events: events.map((event, index) => ({ seq: index + 1, event })),
    approvals: [],
  }).items
}

function stepsOf(...events: TranscriptEvent[]): RunStep[] {
  const run = build(...events)[0]
  if (run?.kind !== 'toolRun') throw new Error(`not a run: ${run?.kind}`)
  return run.steps
}

const call = (
  id: string,
  role: ToolRole,
  status: 'inProgress' | 'completed' | 'failed' = 'completed',
  parent?: string,
): TranscriptEvent => ({
  type: 'toolCall',
  id,
  title: 'Tool',
  role,
  status,
  locations: [],
  detail: null,
  parent_id: parent ?? null,
})

const command = (text: string): ToolRole => ({
  kind: 'command',
  command: text,
  description: null,
})

const autoApproved: TranscriptEvent = {
  type: 'permission',
  id: 'perm',
  tool_call_id: null,
  card: {
    title: 'Use Read',
    what: 'Read',
    why: 'Read',
    okLabel: 'Approve',
    noLabel: 'Deny',
  },
  tool: 'Read',
  role: { kind: 'read' },
  detail: null,
  auto_approved: true,
}

const step = (kind: TimelineStep, id = 'step'): TranscriptEvent => ({
  type: 'step',
  id,
  title: 'Something the core did',
  detail: null,
  step: kind,
})

/** A step an older build ran among the agent's, drawn with a check. */
const legacyFixed: TimelineStep = {
  kind: 'legacy',
  title: 'Fixed 2 findings',
  icon: 'check',
  run: true,
}

describe('core step icons', () => {
  it('draws a step saved by an older build with the icon it carries', () => {
    expect(
      stepIcon({
        kind: 'legacy',
        title: 'Read 3 files',
        icon: 'file',
        run: false,
      }),
    ).toBe('file')
  })

  it('draws a kind this build does not know plainly', () => {
    expect(stepIcon({ kind: 'somethingNew' } as unknown as TimelineStep)).toBe(
      'tool',
    )
  })

  it('draws a step among tool steps with its icon, like the tools around it', () => {
    const steps = stepsOf(call('r', { kind: 'read' }), step(legacyFixed))
    expect(toolIcon(steps[1]!)).toBe('check')
    expect(iconTone(steps[1]!, false)).toBe(iconTone(steps[0]!, false))
    expect(stepStatus(steps[1]!, false)).toBe('')
  })
})

describe('tool step looks', () => {
  const iconOf = (role: ToolRole) => toolIcon(stepsOf(call('t', role))[0]!)

  it('picks a command icon from the role, not from words in the command', () => {
    expect(iconOf(command('npm run preview'))).toBe('terminal')
    expect(iconOf(command('git pull --rebase'))).toBe('terminal')
    expect(iconOf(command('pnpm test'))).toBe('check')
  })

  it('tells a deleted file from an edited one', () => {
    expect(iconOf({ kind: 'edit', verb: 'Deleted' })).toBe('trash')
    expect(iconOf({ kind: 'edit', verb: 'Edited' })).toBe('pencil')
  })

  it('gives MCP and other tools their own icons, not a terminal', () => {
    expect(iconOf({ kind: 'mcp', server: 'Linear', action: 'create' })).toBe(
      'plug',
    )
    expect(iconOf({ kind: 'other', name: 'Todo' })).toBe('wrench')
  })
})

describe('step status', () => {
  it('marks any step that failed, not just agents', () => {
    const [read] = stepsOf(call('r', { kind: 'read' }, 'failed'))
    expect(stepStatus(read!, false)).toBe('failed')
    expect(iconTone(read!, false)).toBe('text-destructive')
  })

  it('shows a tool running only while its run is live', () => {
    const [ran] = stepsOf(call('c', command('pnpm build'), 'inProgress'))
    expect(stepStatus(ran!, true)).toBe('running')
    expect(iconTone(ran!, true)).toBe('animate-pulse text-primary')
    // A call the engine never closed out, in a turn long over.
    expect(stepStatus(ran!, false)).toBe('')
  })

  it('draws an edit in the accent', () => {
    const [edit] = stepsOf(call('e', { kind: 'edit', verb: 'Edited' }))
    expect(iconTone(edit!, false)).toBe('text-primary')
  })
})

describe('chips', () => {
  it('marks a step that ran without asking', () => {
    const [read] = stepsOf(autoApproved, call('r', { kind: 'read' }))
    expect(stepChips(read!, false)).toEqual([
      { label: 'Read-only, auto-approved', tone: 'muted' },
    ])
  })

  it('marks scratch reads read-only with no worktree, but not its commands', () => {
    const [read, ran] = stepsOf(
      call('r', { kind: 'read' }),
      call('c', command('git log')),
    )
    expect(stepChips(read!, true)).toEqual([
      { label: 'Read-only, no worktree', tone: 'muted' },
    ])
    expect(stepChips(ran!, true)).toEqual([])
  })

  it('claims nothing about a step the core never checked', () => {
    const [fixed] = stepsOf(step(legacyFixed))
    expect(stepChips(fixed!, false)).toEqual([])
  })

  it('shows a run of reads its shared chip once', () => {
    const [first, second] = stepsOf(
      call('a', { kind: 'read' }),
      call('b', { kind: 'read' }),
    )
    expect(newChips(first!, undefined, true)).toHaveLength(1)
    expect(newChips(second!, first, true)).toEqual([])
  })
})

describe('agent steps', () => {
  const agent = { kind: 'subagent', description: 'Explore' } as const

  it('say how the agent is doing', () => {
    const [running] = stepsOf(
      call('a', agent, 'inProgress'),
      call('c1', { kind: 'read' }, 'completed', 'a'),
    )
    expect(stepStatus(running!, false)).toBe('running · 1 step')
    expect(iconTone(running!, false)).toBe('animate-pulse text-primary')
    const [failed] = stepsOf(call('a', agent, 'failed'))
    expect(stepStatus(failed!, false)).toBe('failed')
    expect(iconTone(failed!, false)).toBe('text-destructive')
  })

  it('keep a long run open while an agent in it works', () => {
    const reads = Array.from({ length: 6 }, (_, index) =>
      call(`r${index}`, { kind: 'read' }),
    )
    expect(runCollapses(stepsOf(...reads), false)).toBe(true)
    expect(runCollapses(stepsOf(...reads), true)).toBe(false)
    expect(
      runCollapses(stepsOf(...reads, call('a', agent, 'inProgress')), false),
    ).toBe(false)
  })
})
