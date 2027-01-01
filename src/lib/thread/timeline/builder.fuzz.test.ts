import { describe, expect, it } from 'vitest'
import { TimelineBuilder } from './builder'
import { foldTimeline, type FoldInput } from './fold'
import { EventSource, random } from './fuzz-events'

// The builder reuses earlier work; whatever it keeps, it must hand back what a fold from scratch
// gives, and never change a timeline it already handed out.
describe('TimelineBuilder against a full fold', () => {
  // 25 by default, which takes a second or so; seed 25 is the one that caught the old builder
  // losing `reportsAt`. `BENCH=1` plays 100, and `FUZZ_SEEDS=n` any number.
  const SEEDS = Number(
    import.meta.env.FUZZ_SEEDS ?? (import.meta.env.BENCH ? 100 : 25),
  )

  it(`matches foldTimeline over ${SEEDS} random transcripts`, () => {
    for (let seed = 1; seed <= SEEDS; seed += 1) {
      const rng = random(seed)
      const source = new EventSource(rng)
      const builder = new TimelineBuilder()
      let events: FoldInput['events'] = []
      let approvals = source.approvals
      let handedOut: { copy: unknown; items: unknown }[] = []
      for (let step = 0; step < 80; step += 1) {
        const roll = rng.next()
        if (roll < 0.06) {
          events = source.late(events)
        } else if (roll < 0.08) {
          // A different conversation, or older rows evicted: the start moves.
          events = events.slice(1 + rng.int(Math.max(1, events.length / 2)))
        } else if (roll < 0.14) {
          approvals = source.answer()
        } else if (roll < 0.17) {
          // The same approvals, read again into new objects.
          approvals = structuredClone(approvals)
        } else if (roll < 0.2) {
          events = [...events]
        } else {
          const added = Array.from({ length: 1 + rng.int(8) }, () =>
            source.entry(),
          )
          events = [...events, ...added]
        }
        const input: FoldInput = {
          events,
          approvals,
          running: rng.chance(0.5),
        }
        const built = builder.build(input)
        try {
          expect(built).toEqual(foldTimeline(input))
          for (const earlier of handedOut) {
            expect(earlier.items).toEqual(earlier.copy)
          }
        } catch (error) {
          throw new Error(`seed ${seed}, step ${step}: ${String(error)}`, {
            cause: error,
          })
        }
        handedOut = [
          ...handedOut.slice(-1),
          { items: built, copy: structuredClone(built) },
        ]
      }
    }
  }, 60_000)
})
