import { describe, expect, it } from 'vitest'
import type { RemoteStatus } from '$lib/ipc/bindings'
import { powerDetail, qrPath, stateDetail, stateLabel } from './describe'

const status = (patch: Partial<RemoteStatus>): RemoteStatus => ({
  state: 'off',
  port: 47600,
  address: null,
  error: null,
  devices: [],
  power: { keepingAwake: false, onAc: true, batteryPercent: null },
  ...patch,
})

describe('the runner, described', () => {
  it('says where a phone reaches it once it is listening', () => {
    const listening = status({ state: 'listening', address: '100.65.0.2' })
    expect(stateLabel(listening)).toEqual({ label: 'Listening', tone: 'ok' })
    expect(stateDetail(listening)).toContain('100.65.0.2:47600')
  })

  it("says what's missing while it can't be reached", () => {
    expect(stateDetail(status({ state: 'waitingForTailscale' }))).toContain(
      "Tailscale isn't connected",
    )
    const failed = status({ state: 'failed', error: 'Port 47600 is in use.' })
    expect(stateLabel(failed).tone).toBe('bad')
    expect(stateDetail(failed)).toBe('Port 47600 is in use.')
  })

  it('says why a Mac on a low battery is no longer kept awake', () => {
    expect(
      powerDetail({ keepingAwake: true, onAc: true, batteryPercent: 80 }, 30),
    ).toBe('Plugged in, and kept awake.')
    expect(
      powerDetail({ keepingAwake: true, onAc: false, batteryPercent: 48 }, 30),
    ).toBe('On battery at 48%, and kept awake.')
    expect(
      powerDetail({ keepingAwake: false, onAc: false, batteryPercent: 22 }, 30),
    ).toBe('On battery at 22%, below 30%, so this Mac may sleep.')
  })

  it('draws one square per dark module', () => {
    expect(
      qrPath([
        [true, false],
        [false, true],
      ]),
    ).toBe('M0 0h1v1h-1zM1 1h1v1h-1z')
  })
})
