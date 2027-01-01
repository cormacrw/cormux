import type { UsageSummary } from '$lib/ipc/bindings'

const count = new Intl.NumberFormat('en-US')

function plural(n: number, one: string, many: string): string {
  return `${count.format(n)} ${n === 1 ? one : many}`
}

/** `1,204 events since 3 Dec 2026: 312 turns, 48 threads.`, or that nothing is recorded yet. */
export function describeUsageLog(summary: UsageSummary): string {
  if (summary.events === 0 || summary.sinceMs === null) {
    return 'Nothing recorded yet.'
  }
  const since = new Date(summary.sinceMs).toLocaleDateString('en-GB', {
    day: 'numeric',
    month: 'short',
    year: 'numeric',
  })
  return `${plural(summary.events, 'event', 'events')} since ${since}: ${plural(
    summary.turns,
    'turn',
    'turns',
  )}, ${plural(summary.threads, 'thread', 'threads')}.`
}

/** `cormux-usage-2026-12-31-1a2b3c4d.jsonl`: the day, and this install, so exports from several Macs don't overwrite each other. */
export function usageExportName(deviceId: string, now: Date): string {
  const day = [
    now.getFullYear(),
    String(now.getMonth() + 1).padStart(2, '0'),
    String(now.getDate()).padStart(2, '0'),
  ].join('-')
  const device = deviceId.replace(/[^a-z0-9]/gi, '').slice(0, 8)
  return `cormux-usage-${day}${device ? `-${device}` : ''}.jsonl`
}
