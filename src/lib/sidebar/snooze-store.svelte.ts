import type { Snooze } from '$lib/ipc/bindings'
import { commands } from '$lib/ipc'
import { onSnapshot, refreshSnapshot } from '$lib/core/sync'
import { deepEqual } from '$lib/deep-equal'
import { toastCoreError } from '$lib/feedback/wire-feedback'
import { numberRecord, readPref, writePref } from '$lib/primitives/local-pref'

/** Where older builds kept snoozes, in the window's own storage; brought over to the core once. */
const LEGACY_SNOOZE_KEY = 'cormux-sidebar-snoozed'

function readLegacySnoozes(): Snooze[] {
  try {
    const parsed: unknown = JSON.parse(readPref(LEGACY_SNOOZE_KEY) ?? '{}')
    if (parsed == null || typeof parsed !== 'object') return []
    return Object.entries(numberRecord(parsed)).map(([id, untilMs]) => ({
      id,
      untilMs,
    }))
  } catch {
    return []
  }
}

/** Longest a timer waits before checking again. */
const MAX_TIMER_MS = 60 * 1000

/**
 * Threads you've put away until later, by id, with when each comes back. The core keeps them, so
 * the window, a paired phone and the thread's own agent see the same ones; this mirrors the
 * snapshot and changes it at once when you snooze, ahead of the core's answer. A snooze that has
 * run out is forgotten, and `nowMs` ticks at that moment so the thread comes back on time rather
 * than on the next minute.
 *
 * Timers don't count time while the machine sleeps, and a hidden window's are throttled, so one
 * set for the snooze's end can fire hours late. Coming back to the window checks again, and the
 * timer never waits more than a minute, so a snooze that ran out while you were away is over by
 * the time you look.
 */
class Snoozes {
  until = $state<Record<string, number>>({})
  nowMs = $state(Date.now())

  #timer: ReturnType<typeof setTimeout> | undefined
  #imported = false

  constructor() {
    this.#wake()
    if (typeof window !== 'undefined') {
      const recheck = () => this.#wake()
      window.addEventListener('focus', recheck)
      document.addEventListener('visibilitychange', () => {
        if (document.visibilityState === 'visible') recheck()
      })
    }
  }

  hydrate(rows: Snooze[]) {
    const now = Date.now()
    const next = Object.fromEntries(
      rows
        .filter((row) => row.untilMs > now)
        .map((row) => [row.id, row.untilMs]),
    )
    // Every snapshot carries the snoozes; the same ones again must not rebuild the sidebar.
    if (!deepEqual(next, $state.snapshot(this.until))) {
      this.until = next
      this.#wake()
    }
    if (!this.#imported) {
      this.#imported = true
      void this.#importLegacy()
    }
  }

  snooze(id: string, untilMs: number) {
    this.until = { ...this.until, [id]: untilMs }
    this.#wake()
    void this.#save(id, untilMs)
  }

  unsnooze(id: string) {
    if (!(id in this.until)) return
    const rest = { ...this.until }
    delete rest[id]
    this.until = rest
    this.#wake()
    void this.#save(id, null)
  }

  async #save(id: string, untilMs: number | null) {
    try {
      const result = await commands.setSnooze(id, untilMs)
      if (result.status === 'error') {
        toastCoreError(result.error, "Couldn't change the snooze")
        await refreshSnapshot()
      }
    } catch (error) {
      toastCoreError(error, "Couldn't change the snooze")
    }
  }

  async #importLegacy() {
    const legacy = readLegacySnoozes()
    if (legacy.length === 0) return
    try {
      const result = await commands.importSnoozes(legacy)
      if (result.status === 'ok') {
        writePref(LEGACY_SNOOZE_KEY, null)
        await refreshSnapshot()
      }
    } catch {
      // Kept for the next launch to try again.
    }
  }

  /** Drops what has run out and sets a timer for the next snooze to end. */
  #wake() {
    clearTimeout(this.#timer)
    this.nowMs = Date.now()
    const live = Object.entries(this.until).filter(
      ([, untilMs]) => untilMs > this.nowMs,
    )
    if (live.length !== Object.keys(this.until).length) {
      this.until = Object.fromEntries(live)
    }
    if (live.length === 0) return
    const next = Math.min(...live.map(([, untilMs]) => untilMs))
    const delay = Math.min(next - this.nowMs, MAX_TIMER_MS)
    this.#timer = setTimeout(() => this.#wake(), delay + 50)
  }
}

export const snoozes = new Snoozes()

onSnapshot((snapshot) => snoozes.hydrate(snapshot.persisted.snoozes))
