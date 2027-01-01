import type { Fired, ScheduledRow, Wakeup } from '$lib/ipc/bindings'
import { formatSnoozeUntil } from '$lib/sidebar/snooze'

const WHY: Record<Fired, string> = {
  due: 'Timer went off',
  met: 'Check passed',
  expired: 'Watch ran out of time',
}

/** What woke the thread, in the user's words. */
export function wakeupHeading(wakeup: Wakeup): string {
  return WHY[wakeup.fired]
}

/** Whether the wakeup is news the user should look at: a watch that gave up. */
export function wakeupTone(wakeup: Wakeup): 'quiet' | 'attention' {
  return wakeup.fired === 'expired' ? 'attention' : 'quiet'
}

/** A scheduled row as the thread's Waiting strip and the sidebar name it. */
export function scheduledLabel(row: ScheduledRow, nowMs: number): string {
  if (row.fired) return 'Wakes when this turn ends'
  if (row.kind === 'timer')
    return `Wakes ${formatSnoozeUntil(row.dueAtMs, nowMs)}`
  const every = Math.round((row.everySecs ?? 120) / 60)
  return `Watching every ${every} min`
}

/** The sidebar row's short word for a thread waiting on its timers and watches. */
export function waitingWord(
  rows: ScheduledRow[],
  nowMs: number,
): string | null {
  if (rows.length === 0) return null
  if (rows.some((row) => row.kind === 'watch')) return 'Watching'
  const soonest = Math.min(...rows.map((row) => row.dueAtMs))
  return formatSnoozeUntil(soonest, nowMs, { short: true })
}

/** The sidebar row's short word for a thread waiting on its sub-threads to report back. */
export function subThreadsWord(count: number): string {
  return count === 1 ? '1 thread' : `${count} threads`
}
