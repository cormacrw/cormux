import { describe, expect, it } from 'vitest'
import { reportHeading, reportStanding } from './thread-report'

const report = (status: string) => ({
  thread_id: 'c1',
  title: 'Fix login',
  status,
  body: 'Done.',
})

describe('a sub-thread report', () => {
  it('is headed by the thread it came from', () => {
    expect(reportHeading(report('idle'))).toBe('Report from Fix login')
  })

  it('says where the thread stood in words, and which ones need the user', () => {
    expect(reportStanding(report('idle'))).toEqual({
      label: 'Finished its turn',
      tone: 'quiet',
    })
    expect(reportStanding(report('blocked')).tone).toBe('attention')
    expect(reportStanding(report('provisioningFailed')).tone).toBe('failed')
    expect(reportStanding(report('paused')).label).toBe('paused')
  })
})
