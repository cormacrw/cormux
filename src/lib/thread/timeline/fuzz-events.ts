import type { ApprovalRow, TranscriptEvent } from '$lib/ipc/bindings'
import type { FoldInput } from './fold'

// Random transcripts for the builder's tests and benchmark: every kind of event the fold reads,
// with the awkward ones mixed in (updates to old calls, children of old agents, repeated ids).

type Entry = FoldInput['events'][number]

/** A small seeded PRNG (mulberry32), so a failing seed replays. */
export function random(seed: number) {
  let state = seed >>> 0
  const next = () => {
    state = (state + 0x6d2b79f5) >>> 0
    let t = state
    t = Math.imul(t ^ (t >>> 15), t | 1)
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61)
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296
  }
  return {
    next,
    int: (below: number) => Math.floor(next() * below),
    chance: (p: number) => next() < p,
    pick: <T>(items: readonly T[]): T =>
      items[Math.floor(next() * items.length)]!,
  }
}

type Random = ReturnType<typeof random>

const ROLES = [
  { kind: 'read' },
  { kind: 'command', command: 'pnpm test', description: null },
  { kind: 'subagent', description: 'Explore' },
  { kind: 'mcp', server: 'cormux', action: 'read thread' },
  { kind: 'mcp', server: 'github', action: 'get pr' },
]

const OUTPUTS = ['Tests: 2 passed', 'Tests: 1 failed, 3 passed', 'done', '']

/** Writes events the way an engine would, remembering ids so later ones can refer back. */
export class EventSource {
  private tools: string[] = []
  private permissions: string[] = []
  private queued: number[] = []
  private nextId = 0
  private seq = 0
  approvals: ApprovalRow[] = []

  constructor(private rng: Random) {}

  private id(prefix: string) {
    this.nextId += 1
    return `${prefix}${this.nextId}`
  }

  private toolId(): string | undefined {
    const { rng, tools } = this
    if (!tools.length) return undefined
    // Mostly the newest calls, as engines update what they just announced.
    return rng.chance(0.7)
      ? tools[Math.max(0, tools.length - 1 - rng.int(3))]
      : rng.pick(tools)
  }

  event(): TranscriptEvent {
    const { rng } = this
    const roll = rng.next()
    if (roll < 0.1) {
      const queued = rng.chance(0.15)
      return {
        type: 'messageChunk',
        role: 'user',
        text: `ask ${this.nextId}`,
        ...(queued && { queued: true }),
        ...(rng.chance(0.05) && {
          attachments: [{ kind: 'image', path: '/a.png' }],
        }),
      } as TranscriptEvent
    }
    if (roll < 0.3) {
      return {
        type: 'messageChunk',
        role: rng.chance(0.7) ? 'agent' : 'thought',
        text: `chunk ${rng.int(100)} `,
      } as TranscriptEvent
    }
    if (roll < 0.5) {
      const id =
        rng.chance(0.05) && this.tools.length
          ? rng.pick(this.tools)
          : this.id('call')
      const parent = rng.chance(0.2) ? this.toolId() : undefined
      this.tools.push(id)
      return {
        type: 'toolCall',
        id,
        title: 'Tool',
        role: rng.pick(ROLES),
        status: 'inProgress',
        locations: [],
        detail: rng.chance(0.5) ? 'detail' : null,
        ...(parent && { parent_id: parent }),
        ...(rng.chance(0.05) && { hidden: true }),
      } as TranscriptEvent
    }
    if (roll < 0.66) {
      const id = rng.chance(0.9) ? this.toolId() : 'nobody'
      return {
        type: 'toolCallUpdate',
        id: id ?? 'nobody',
        title: rng.chance(0.3) ? 'Renamed' : null,
        status: rng.pick([null, 'completed', 'failed']),
        locations: rng.chance(0.2) ? ['a.ts'] : [],
        output: rng.chance(0.5) ? rng.pick(OUTPUTS) : null,
      } as TranscriptEvent
    }
    if (roll < 0.7) {
      const id =
        rng.chance(0.1) && this.tools.length
          ? rng.pick(this.tools)
          : this.id('step')
      return {
        type: 'step',
        id,
        title: 'Step',
        detail: null,
        step: rng.chance(0.5)
          ? {
              kind: 'legacy',
              title: 'Step',
              icon: 'tool',
              run: rng.chance(0.5),
            }
          : { kind: 'agentStopped' },
      } as TranscriptEvent
    }
    if (roll < 0.74) {
      return {
        type: 'plan',
        entries: [
          { content: 'One', status: rng.pick(['pending', 'completed']) },
          { content: 'Two', status: 'pending' },
        ],
      } as TranscriptEvent
    }
    if (roll < 0.79) {
      const id = this.id('perm')
      this.permissions.push(id)
      return {
        type: 'permission',
        id,
        tool_call_id: null,
        card: { title: 'Use Bash', okLabel: 'Approve', noLabel: 'Deny' },
        tool: 'Bash',
        role: { kind: 'command', command: 'ls', description: null },
        detail: null,
        auto_approved: rng.chance(0.3),
      } as TranscriptEvent
    }
    if (roll < 0.82) {
      const seqs = this.queued.filter(() => rng.chance(0.6))
      return { type: 'promptsLanded', message_seqs: seqs } as TranscriptEvent
    }
    if (roll < 0.84) {
      return {
        type: 'threadReports',
        role: 'user',
        text: 'reports',
        reports: [],
      } as TranscriptEvent
    }
    if (roll < 0.86) {
      return {
        type: 'wakeups',
        role: 'user',
        text: 'wake',
        wakeups: [],
      } as TranscriptEvent
    }
    if (roll < 0.89) {
      return rng.pick([
        { type: 'usage', used_tokens: 1, context_size: 2 },
        { type: 'currentTool', title: 'x' },
        { type: 'sessionStarted', session_id: 's' },
      ]) as TranscriptEvent
    }
    if (roll < 0.985) {
      return { type: 'turnEnd', stop_reason: 'end', error: null }
    }
    return { type: 'engineExited' }
  }

  /** The next event as the store would hand it over, ten seqs apart so late ones fit between. */
  entry(): Entry {
    this.seq += 10
    const event = this.event()
    if (
      event.type === 'messageChunk' &&
      event.role === 'user' &&
      event.queued
    ) {
      this.queued.push(this.seq)
    }
    return { seq: this.seq, atMs: this.seq * 100, event }
  }

  /** An event a read of the store brings in late, among the ones already shown. */
  late(events: Entry[]): Entry[] {
    const { rng } = this
    if (events.length < 2) return events
    const at = 1 + rng.int(events.length - 1)
    const before = events[at - 1]!
    const entry = {
      seq: before.seq + 1 + rng.int(8),
      atMs: before.atMs! + 1,
      event: this.event(),
    }
    return [...events.slice(0, at), entry, ...events.slice(at)]
  }

  /** Someone answers (or re-saves) an approval. */
  answer(): ApprovalRow[] {
    const { rng } = this
    const id = this.permissions.length ? rng.pick(this.permissions) : 'none'
    const status = rng.pick(['pending', 'approved', 'denied'] as const)
    const payload = rng.chance(0.2)
      ? null
      : {
          title: 'Use Bash',
          okLabel: 'Approve',
          noLabel: 'Deny',
          resolvedAtMs: status === 'pending' ? null : 5,
        }
    const row: ApprovalRow = {
      id,
      threadId: 't',
      status,
      tool: 'Bash',
      payload,
    }
    this.approvals = [...this.approvals.filter((r) => r.id !== id), row]
    return this.approvals
  }
}
