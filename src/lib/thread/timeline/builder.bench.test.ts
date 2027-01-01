import { describe, it, vi } from 'vitest'
import type { TranscriptEvent } from '$lib/ipc/bindings'
import { TimelineBuilder } from './builder'
import type { FoldInput } from './fold'

// Counts the events each build folds, which, unlike a timing, a busy machine doesn't change.
const folded = vi.hoisted(() => ({ events: 0 }))
vi.mock('./fold', async (original) => {
  const fold = await original<typeof import('./fold')>()
  return {
    ...fold,
    foldEvents: (...args: Parameters<typeof fold.foldEvents>) => {
      folded.events += args[1].length
      return fold.foldEvents(...args)
    },
  }
})

// `BENCH=1 pnpm vitest run src/lib/thread/timeline/builder.bench`: what the open thread's timeline costs per
// streamed batch once the thread is long and the agent is deep into one long turn.

type Entry = FoldInput['events'][number]

let seq = 0
const entry = (event: TranscriptEvent): Entry => {
  seq += 1
  return { seq, atMs: seq * 10, event }
}

const call = (id: string): TranscriptEvent =>
  ({
    type: 'toolCall',
    id,
    title: 'Run',
    role: { kind: 'command', command: 'pnpm test', description: null },
    status: 'inProgress',
    locations: [],
    detail: null,
  }) as TranscriptEvent
const done = (id: string): TranscriptEvent =>
  ({
    type: 'toolCallUpdate',
    id,
    title: null,
    status: 'completed',
    locations: [],
    output: `Tests: ${id.length} passed`,
  }) as TranscriptEvent
const say = (text: string): TranscriptEvent =>
  ({ type: 'messageChunk', role: 'agent', text }) as TranscriptEvent

/** 40 finished turns of 50 events, then a turn the agent is still in. */
function history(): Entry[] {
  const events: Entry[] = []
  for (let turn = 0; turn < 40; turn += 1) {
    events.push(
      entry({ type: 'messageChunk', role: 'user', text: `turn ${turn}` }),
    )
    for (let index = 0; index < 16; index += 1) {
      const id = `t${turn}-${index}`
      events.push(entry(call(id)), entry(done(id)), entry(say('ok ')))
    }
    events.push(entry({ type: 'turnEnd', stop_reason: 'end', error: null }))
  }
  events.push(entry({ type: 'messageChunk', role: 'user', text: 'go' }))
  return events
}

/** The live turn arriving in batches: a call, then its result and some words, 3000 events in all. */
function batches(): Entry[][] {
  const out: Entry[][] = []
  for (let index = 0; index < 1000; index += 1) {
    const id = `live-${index}`
    out.push([entry(call(id))], [entry(done(id)), entry(say('and '))])
  }
  return out
}

const start = history()
const live = batches()

describe.skipIf(!import.meta.env.BENCH)(
  'a streamed batch in a long turn',
  () => {
    it.each([
      ['streaming', live],
      [
        'after a late update to the first turn',
        live.map((batch, index) =>
          index === 100 ? [...batch, entry(done('t0-0'))] : batch,
        ),
      ],
    ])(
      'TimelineBuilder.build per batch, over 2000 batches: %s',
      (label, live) => {
        const runs: number[] = []
        for (let run = 0; run < 6; run += 1) {
          const builder = new TimelineBuilder()
          let events = start
          builder.build({ events, approvals: [] })
          let lastStart = 0
          for (const [index, batch] of live.entries()) {
            if (index === live.length - 100) {
              lastStart = performance.now()
              folded.events = 0
            }
            events = [...events, ...batch]
            builder.build({ events, approvals: [], running: true })
          }
          runs.push((performance.now() - lastStart) / 100)
        }
        // The first run warms up.
        const sorted = runs.slice(1).sort((a, b) => a - b)
        console.log(
          `${label}: per batch, the last 100 of the turn: median ${sorted[2]!.toFixed(3)} ms, min ${sorted[0]!.toFixed(3)} ms, ${folded.events / 100} events folded`,
        )
      },
      600_000,
    )
  },
)
