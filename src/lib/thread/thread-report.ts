import type { ThreadReport } from '$lib/ipc/bindings'

type ReportStanding = {
  label: string
  /** `attention` is stuck on the user; `failed` never got going. */
  tone: 'quiet' | 'attention' | 'failed'
}

/** The statuses a report says something about; any other is a thread status, shown as it is. */
const STANDINGS: Record<string, ReportStanding> = {
  idle: { label: 'Finished its turn', tone: 'quiet' },
  blocked: { label: 'Needs your approval', tone: 'attention' },
  provisioningFailed: { label: 'Setup failed', tone: 'failed' },
}

/** Where the sub-thread stood when it reported, in the user's words. */
export function reportStanding(report: ThreadReport): ReportStanding {
  return STANDINGS[report.status] ?? { label: report.status, tone: 'quiet' }
}

export function reportHeading(report: ThreadReport): string {
  return `Report from ${report.title}`
}
