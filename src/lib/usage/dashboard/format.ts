import type { UsageRange, UsageSlice } from '$lib/ipc/bindings'

export const RANGES: { value: UsageRange; label: string; long: string }[] = [
  { value: 'week', label: '7 days', long: 'the last 7 days' },
  { value: 'month', label: '30 days', long: 'the last 30 days' },
  { value: 'quarter', label: '90 days', long: 'the last 90 days' },
  { value: 'all', label: 'All', long: 'all time' },
]

const whole = new Intl.NumberFormat('en-US')
const compact = new Intl.NumberFormat('en-US', {
  notation: 'compact',
  maximumFractionDigits: 1,
})

/** `1,284` in full under 10,000, then `12.9K`, `4.2M`. */
export function formatCount(n: number): string {
  return Math.abs(n) < 10_000 ? whole.format(Math.round(n)) : compact.format(n)
}

/** `$0.42`, `$12.40`, `$1.2K`. */
export function formatCost(usd: number): string {
  if (usd >= 10_000) return `$${compact.format(usd)}`
  return `$${usd.toLocaleString('en-US', {
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  })}`
}

/** `42s`, `12m`, `3h 05m`, `2d 4h`: the two biggest units. */
export function formatDuration(ms: number): string {
  const secs = Math.round(ms / 1000)
  if (secs < 60) return `${secs}s`
  const mins = Math.floor(secs / 60)
  if (mins < 60) return `${mins}m`
  const hours = Math.floor(mins / 60)
  if (hours < 24) return `${hours}h ${String(mins % 60).padStart(2, '0')}m`
  return `${Math.floor(hours / 24)}d ${hours % 24}h`
}

/** `46%`, or `<1%` for a sliver that isn't nothing. */
export function formatShare(part: number, whole: number): string {
  if (whole <= 0 || part <= 0) return '0%'
  const pct = (part / whole) * 100
  return pct < 1 ? '<1%' : `${Math.round(pct)}%`
}

const TOOL_LABELS: Record<string, string> = {
  read: 'Read',
  search: 'Search',
  edit: 'Edit',
  command: 'Command',
  fetch: 'Fetch',
  web_search: 'Web search',
  skill: 'Skill',
  mcp: 'MCP',
  subagent: 'Subagent',
  tool_lookup: 'Tool lookup',
  plan_mode: 'Plan mode',
  other: 'Other',
}

const OUTCOME_LABELS: Record<string, string> = {
  completed: 'Completed',
  interrupted: 'Interrupted',
  failed: 'Failed',
  engine_exited: 'Engine exited',
}

const ENGINE_LABELS: Record<string, string> = {
  claude: 'Claude',
  codex: 'Codex',
}

export const toolLabel = (kind: string) => TOOL_LABELS[kind] ?? kind
export const outcomeLabel = (kind: string) => OUTCOME_LABELS[kind] ?? kind
export const engineLabel = (kind: string) =>
  ENGINE_LABELS[kind] ?? kind.charAt(0).toUpperCase() + kind.slice(1)

/** Efforts from least to most, the way the picker lists them; unknown ones go last. */
const EFFORT_ORDER = [
  'default',
  'minimal',
  'low',
  'medium',
  'high',
  'xhigh',
  'max',
]

export function effortLabel(effort: string): string {
  if (effort === 'default') return 'Default'
  if (effort === 'xhigh') return 'Extra high'
  return effort.charAt(0).toUpperCase() + effort.slice(1)
}

export function byEffort(slices: UsageSlice[]): UsageSlice[] {
  const rank = (name: string) => {
    const i = EFFORT_ORDER.indexOf(name)
    return i === -1 ? EFFORT_ORDER.length : i
  }
  return [...slices].sort(
    (a, b) => rank(a.name) - rank(b.name) || a.name.localeCompare(b.name),
  )
}

/** The first `keep` slices, the rest added up as one `Other`. */
export function foldTail(slices: UsageSlice[], keep: number): UsageSlice[] {
  if (slices.length <= keep) return slices
  const rest = slices.slice(keep)
  return [
    ...slices.slice(0, keep),
    {
      name: 'Other',
      count: rest.reduce((sum, s) => sum + s.count, 0),
      tokens: rest.reduce((sum, s) => sum + s.tokens, 0),
    },
  ]
}

/** Up to five round ticks from 0 that reach `max`: 0 / 250 / 500 / 750 / 1,000. */
export function niceTicks(max: number, target = 4): number[] {
  if (!(max > 0)) return [0, 1]
  const raw = max / target
  const mag = 10 ** Math.floor(Math.log10(raw))
  const step =
    [1, 2, 2.5, 5, 10].map((m) => m * mag).find((s) => s >= raw) ?? 10 * mag
  const ticks: number[] = []
  for (let t = 0; t < max + step * 0.999; t += step) ticks.push(t)
  return ticks
}

/** `Mon 14 Dec`, or `14 Dec 2025` outside this year. */
export function formatDay(dayMs: number, now = new Date()): string {
  const day = new Date(dayMs)
  return day.toLocaleDateString('en-GB', {
    weekday: day.getFullYear() === now.getFullYear() ? 'short' : undefined,
    day: 'numeric',
    month: 'short',
    year: day.getFullYear() === now.getFullYear() ? undefined : 'numeric',
  })
}

/** `14 Dec`, for the axis. */
export function formatAxisDay(dayMs: number): string {
  return new Date(dayMs).toLocaleDateString('en-GB', {
    day: 'numeric',
    month: 'short',
  })
}
