import { describe, expect, it } from 'vitest'
import { describeUsageLog, usageExportName } from './usage-log'

const summary = {
  events: 1204,
  turns: 312,
  threads: 1,
  sinceMs: Date.UTC(2026, 11, 3, 12),
  deviceId: '1a2b3c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d',
}

describe('describeUsageLog', () => {
  it('counts what the log holds since its oldest event', () => {
    expect(describeUsageLog(summary)).toBe(
      '1,204 events since 3 Dec 2026: 312 turns, 1 thread.',
    )
  })

  it('says so when nothing is recorded', () => {
    expect(describeUsageLog({ ...summary, events: 0, sinceMs: null })).toBe(
      'Nothing recorded yet.',
    )
  })
})

describe('usageExportName', () => {
  it('names the day and the install', () => {
    expect(usageExportName(summary.deviceId, new Date(2026, 0, 5))).toBe(
      'cormux-usage-2026-01-05-1a2b3c4d.jsonl',
    )
  })

  it('leaves the install out when it has no id', () => {
    expect(usageExportName('', new Date(2026, 11, 31))).toBe(
      'cormux-usage-2026-12-31.jsonl',
    )
  })
})
