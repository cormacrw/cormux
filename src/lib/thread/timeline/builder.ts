import type { ApprovalRow } from '$lib/ipc/bindings'
import { deepEqual } from '$lib/deep-equal'
import type { RunningAgent, TimelineItem } from '../timeline-types'
import { sameApprovals } from './approval'
import {
  finishFold,
  foldEvents,
  foldState,
  type FoldInput,
  type FoldState,
  type TimelineFold,
} from './fold'

type Entry = FoldInput['events'][number]

/**
 * The fold after the input's first `count` events, as it stood before `finishFold`. Never changed
 * once taken: a fold resumes from a copy of it.
 */
type Checkpoint = {
  count: number
  first: Entry | undefined
  last: Entry | undefined
  approvals: ApprovalRow[]
  state: FoldState
}

// Enough to find one from before the call an engine is still updating, and, spaced further apart
// the older they are, one from before a call that finishes minutes later.
const CHECKPOINTS = 12

/**
 * For every event, the earliest event whose tool call or step it refers back to: an update, a
 * child's parent, or the same id again. Resuming the fold after that earlier event would leave the
 * call it changes already drawn, so no checkpoint after it can be used while this event follows.
 */
class ReachIndex {
  private first: Entry | undefined
  private last: Entry | undefined
  private seenAt = new Map<string, number>()
  reach: number[] = []

  update(events: Entry[]) {
    if (
      events.length < this.reach.length ||
      events[0] !== this.first ||
      (this.reach.length > 0 && events[this.reach.length - 1] !== this.last)
    ) {
      this.seenAt.clear()
      this.reach = []
    }
    for (let index = this.reach.length; index < events.length; index += 1) {
      this.reach.push(this.add(events[index]!.event, index))
    }
    this.first = events[0]
    this.last = events.at(-1)
  }

  private add(event: Entry['event'], index: number): number {
    let reach = Infinity
    const refer = (id: string | null | undefined) => {
      const at = id == null ? undefined : this.seenAt.get(id)
      if (at !== undefined && at < reach) reach = at
    }
    if (event.type === 'toolCallUpdate') refer(event.id)
    if (event.type === 'toolCall' || event.type === 'step') {
      refer(event.id)
      if (event.type === 'toolCall') refer(event.parent_id)
      if (!this.seenAt.has(event.id)) this.seenAt.set(event.id, index)
    }
    return reach
  }
}

/** A copy of a checkpoint's fold to go on from, leaving the checkpoint as it was. */
function resume(state: FoldState): FoldState {
  return {
    ...state,
    items: [...state.items],
    run: [...state.run],
    // Only ever asked for a parent, and a parent from before the checkpoint rules it out.
    stepsById: new Map(),
    agents: [...state.agents],
    pending: new Map(state.pending),
  }
}

/**
 * The same timeline as `foldTimeline`, without refolding what came before the last batch, and
 * handing back the previous object for anything unchanged so its row isn't invalidated. The fold
 * is checkpointed after each batch; the next one resumes from the newest checkpoint that nothing
 * since reaches back before (see `ReachIndex`). Changed approvals, or events laid in before a
 * checkpoint, start from an earlier one, or from the beginning.
 */
export class TimelineBuilder {
  private checkpoints: Checkpoint[] = []
  private reach = new ReachIndex()
  private previous: TimelineItem[] = []
  private agents: RunningAgent[] = []

  /** The newest usable checkpoint; every newer one is dropped, as none can be used again. */
  private resumeFrom(input: FoldInput): Checkpoint | null {
    const { events } = input
    this.reach.update(events)
    const reach = this.reach.reach
    let earliest = Infinity
    let scanned = events.length
    for (let at = this.checkpoints.length - 1; at >= 0; at -= 1) {
      const checkpoint = this.checkpoints[at]!
      const { count } = checkpoint
      if (count > events.length) continue
      while (scanned > count) {
        scanned -= 1
        earliest = Math.min(earliest, reach[scanned]!)
      }
      if (
        earliest >= count &&
        events[0] === checkpoint.first &&
        (count === 0 || events[count - 1] === checkpoint.last) &&
        sameApprovals(checkpoint.approvals, input.approvals)
      ) {
        this.checkpoints.length = at + 1
        return checkpoint
      }
    }
    this.checkpoints = []
    return null
  }

  private remember(checkpoint: Checkpoint) {
    const list = this.checkpoints
    if (list.at(-1)?.count === checkpoint.count) list.pop()
    list.push(checkpoint)
    // Thin out the ones whose neighbours are closest, relative to how far back they are, so the
    // spacing grows with age.
    while (list.length > CHECKPOINTS) {
      const newest = checkpoint.count
      let drop = 1
      let lowest = Infinity
      for (let at = 1; at < list.length - 1; at += 1) {
        const gap = list[at + 1]!.count - list[at - 1]!.count
        const score = gap / (newest - list[at]!.count + 1)
        if (score < lowest) {
          lowest = score
          drop = at
        }
      }
      list.splice(drop, 1)
    }
  }

  private fold(input: FoldInput): { fold: TimelineFold; state: FoldState } {
    const from = this.resumeFrom(input)
    const state = from ? resume(from.state) : foldState()
    foldEvents(state, input.events.slice(from?.count ?? 0), input.approvals)
    this.remember({
      count: input.events.length,
      first: input.events[0],
      last: input.events.at(-1),
      approvals: input.approvals,
      state,
    })
    // `finishFold` adds the open run to the items, which the checkpoint mustn't keep.
    const fold = finishFold(
      { ...state, items: [...state.items], run: [...state.run] },
      input.running,
    )
    return { fold, state }
  }

  build(input: FoldInput): TimelineFold {
    const before = new Map(this.previous.map((item) => [item.id, item]))
    const reused = new Map<TimelineItem, TimelineItem>()
    const { fold, state } = this.fold(input)
    const items = fold.items.map((item) => {
      const old = before.get(item.id)
      if (!old || old === item) return item
      if (!deepEqual(old, item)) return item
      reused.set(item, old)
      return old
    })
    // The next fold resumes with the objects already handed out, so they compare by identity.
    if (reused.size) {
      state.items = state.items.map((item) => reused.get(item) ?? item)
    }
    const unchanged =
      items.length === this.previous.length &&
      items.every((item, index) => item === this.previous[index])
    if (!unchanged) this.previous = items
    if (!deepEqual(this.agents, fold.agents)) this.agents = fold.agents
    return { items: this.previous, agents: this.agents }
  }
}
