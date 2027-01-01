import type {
  UsageDashboard,
  UsageDay,
  UsageRange,
  UsageSlice,
  UsageSummary,
} from '$lib/ipc/bindings'
import type { HarnessRuntime } from '../runtime'
import type { HandlerSlice } from '../types'

/** A log a few weeks old. The core writes and counts it; the harness only shows its numbers. */
const SUMMARY: UsageSummary = {
  events: 1204,
  turns: 312,
  threads: 48,
  sinceMs: Date.UTC(2026, 11, 3, 12),
  deviceId: '1a2b3c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d',
}

const DAY_MS = 86_400_000
/** How far back the fixture log goes. */
const HISTORY_DAYS = 120

const RANGE_DAYS: Record<UsageRange, number> = {
  week: 7,
  month: 30,
  quarter: 90,
  all: HISTORY_DAYS,
}

/** The same numbers every run: a tiny seeded generator. */
function seeded(seed: number) {
  let state = seed
  return () => {
    state = (state * 1_664_525 + 1_013_904_223) % 2 ** 32
    return state / 2 ** 32
  }
}

/**
 * A few months of a busy user: quiet weekends, a slow start, then more turns as they come to
 * rely on it, with the odd big day.
 */
function fixtureDays(offsetMinutes: number): UsageDay[] {
  const offset = offsetMinutes * 60_000
  const today = Math.floor((Date.now() + offset) / DAY_MS)
  const random = seeded(7)
  return Array.from({ length: HISTORY_DAYS }, (_, i) => {
    const day = today - (HISTORY_DAYS - 1 - i)
    const weekday = new Date(day * DAY_MS).getUTCDay()
    const weekend = weekday === 0 || weekday === 6
    const growth = 0.35 + 0.65 * (i / HISTORY_DAYS)
    const burst = random() > 0.92 ? 1.8 : 1
    const turns = Math.round(
      (weekend ? 4 : 22) * growth * burst * (0.6 + random() * 0.8),
    )
    const tokensPerTurn = 38_000 + random() * 26_000
    return {
      dayMs: day * DAY_MS - offset,
      turns,
      tokens: Math.round(turns * tokensPerTurn),
      costUsd: Math.round(turns * tokensPerTurn * 0.000_009 * 100) / 100,
    }
  })
}

/** Splits `total` across names by weight, the way the core ranks them. */
function split(
  total: number,
  tokens: number,
  weights: [string, number][],
): UsageSlice[] {
  const sum = weights.reduce((acc, [, w]) => acc + w, 0)
  return weights
    .map(([name, w]) => ({
      name,
      count: Math.round((total * w) / sum),
      tokens: Math.round((tokens * w) / sum),
    }))
    .filter((slice) => slice.count > 0)
    .sort((a, b) => b.count - a.count)
}

function dashboard(range: UsageRange, offsetMinutes: number): UsageDashboard {
  const days = fixtureDays(offsetMinutes).slice(-RANGE_DAYS[range])
  const turns = days.reduce((sum, day) => sum + day.turns, 0)
  const tokens = days.reduce((sum, day) => sum + day.tokens, 0)
  const costUsd = days.reduce((sum, day) => sum + day.costUsd, 0)
  return {
    totals: {
      turns,
      threads: Math.round(turns / 6.5),
      tokens,
      cacheTokens: tokens * 11,
      costUsd,
      agentMs: turns * 94_000,
      focusedMs: days.length * 3.1 * 3_600_000,
      pullRequests: Math.round(turns / 24),
      approvals: Math.round(turns / 3),
      medianApprovalWaitMs: 7_400,
    },
    days,
    models: split(turns, tokens, [
      ['claude-opus-5-6', 46],
      ['gpt-5.5', 27],
      ['claude-sonnet-5-6', 15],
      ['gpt-5.5-codex', 8],
      ['claude-haiku-5-5', 3],
      ['o4-mini', 1],
    ]),
    engines: split(turns, tokens, [
      ['claude', 64],
      ['codex', 36],
    ]),
    efforts: split(turns, tokens, [
      ['default', 18],
      ['low', 9],
      ['medium', 31],
      ['high', 30],
      ['xhigh', 12],
    ]),
    tools: split(turns * 14, 0, [
      ['read', 38],
      ['command', 24],
      ['edit', 17],
      ['search', 12],
      ['mcp', 4],
      ['subagent', 2],
      ['web_search', 2],
      ['skill', 1],
    ]),
    outcomes: split(turns, tokens, [
      ['completed', 86],
      ['interrupted', 9],
      ['failed', 4],
      ['engine_exited', 1],
    ]),
    repos: split(turns, tokens, [
      ['cormux', 52],
      ['site', 17],
      ['infra', 12],
      ['design-tokens', 9],
      ['notes', 6],
      ['dotfiles', 4],
    ]),
  }
}

/** The dashboard of a log with nothing in it yet. */
function emptyDashboard(range: UsageRange, offsetMinutes: number) {
  const full = dashboard(range, offsetMinutes)
  const none = (slices: UsageSlice[]) => slices.slice(0, 0)
  return {
    totals: {
      turns: 0,
      threads: 0,
      tokens: 0,
      cacheTokens: 0,
      costUsd: 0,
      agentMs: 0,
      focusedMs: 0,
      pullRequests: 0,
      approvals: 0,
      medianApprovalWaitMs: null,
    },
    days:
      range === 'all'
        ? []
        : full.days.map((day) => ({ ...day, turns: 0, tokens: 0, costUsd: 0 })),
    models: none(full.models),
    engines: none(full.engines),
    efforts: none(full.efforts),
    tools: none(full.tools),
    outcomes: none(full.outcomes),
    repos: none(full.repos),
  } satisfies UsageDashboard
}

export function usageHandlers({ scenario }: HarnessRuntime) {
  return {
    usage_summary: (): UsageSummary => SUMMARY,
    export_usage: (): number => SUMMARY.events,
    usage_dashboard: (args: {
      range: UsageRange
      utcOffsetMinutes: number
    }): UsageDashboard =>
      scenario.emptyUsage
        ? emptyDashboard(args.range, args.utcOffsetMinutes)
        : dashboard(args.range, args.utcOffsetMinutes),
  } satisfies HandlerSlice
}
