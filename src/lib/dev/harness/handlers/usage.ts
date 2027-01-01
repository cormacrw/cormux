import type { UsageSummary } from '$lib/ipc/bindings'
import type { HandlerSlice } from '../types'

/** A log a few weeks old. The core writes and counts it; the harness only shows its numbers. */
const SUMMARY: UsageSummary = {
  events: 1204,
  turns: 312,
  threads: 48,
  sinceMs: Date.UTC(2026, 11, 3, 12),
  deviceId: '1a2b3c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d',
}

export function usageHandlers() {
  return {
    usage_summary: (): UsageSummary => SUMMARY,
    export_usage: (): number => SUMMARY.events,
  } satisfies HandlerSlice
}
