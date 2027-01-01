import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const setSnooze = vi.fn(async () => ({ status: 'ok' as const, data: null }))
const importSnoozes = vi.fn(async () => ({ status: 'ok' as const, data: null }))
vi.mock('$lib/ipc', () => ({ commands: { setSnooze, importSnoozes } }))
vi.mock('$lib/core/sync', () => ({
  onSnapshot: () => {},
  refreshSnapshot: async () => {},
}))
vi.mock('$lib/feedback/wire-feedback', () => ({ toastCoreError: () => {} }))

const HOUR_MS = 60 * 60 * 1000

// A laptop asleep: the clock moves on, but no timer fires.
function sleep(ms: number) {
  vi.setSystemTime(Date.now() + ms)
}

async function loadStore() {
  vi.resetModules()
  const { snoozes } = await import('./snooze-store.svelte')
  return snoozes
}

describe('snoozes', () => {
  let win: EventTarget
  let doc: EventTarget & { visibilityState: string }

  beforeEach(() => {
    setSnooze.mockClear()
    importSnoozes.mockClear()
    vi.useFakeTimers()
    win = new EventTarget()
    doc = Object.assign(new EventTarget(), { visibilityState: 'visible' })
    vi.stubGlobal('window', win)
    vi.stubGlobal('document', doc)
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    vi.useRealTimers()
  })

  it('ends on time while the machine stays awake', async () => {
    const snoozes = await loadStore()
    snoozes.snooze('t1', Date.now() + HOUR_MS)
    vi.advanceTimersByTime(HOUR_MS - 1000)
    expect(snoozes.until).toHaveProperty('t1')
    vi.advanceTimersByTime(2000)
    expect(snoozes.until).not.toHaveProperty('t1')
  })

  it('ends as soon as the window is focused after sleeping past it', async () => {
    const snoozes = await loadStore()
    snoozes.snooze('t1', Date.now() + HOUR_MS)
    sleep(2 * HOUR_MS)
    expect(snoozes.until).toHaveProperty('t1')
    win.dispatchEvent(new Event('focus'))
    expect(snoozes.until).not.toHaveProperty('t1')
    expect(snoozes.nowMs).toBe(Date.now())
  })

  it('ends when a hidden window becomes visible again', async () => {
    const snoozes = await loadStore()
    snoozes.snooze('t1', Date.now() + HOUR_MS)
    sleep(2 * HOUR_MS)
    doc.dispatchEvent(new Event('visibilitychange'))
    expect(snoozes.until).not.toHaveProperty('t1')
  })

  it('catches up within a minute even without a focus change', async () => {
    const snoozes = await loadStore()
    snoozes.snooze('t1', Date.now() + HOUR_MS)
    sleep(2 * HOUR_MS)
    vi.advanceTimersByTime(61 * 1000)
    expect(snoozes.until).not.toHaveProperty('t1')
  })

  it('keeps a snooze that has not run out', async () => {
    const snoozes = await loadStore()
    snoozes.snooze('t1', Date.now() + 3 * HOUR_MS)
    sleep(HOUR_MS)
    win.dispatchEvent(new Event('focus'))
    expect(snoozes.until).toHaveProperty('t1')
  })

  it('asks the core to keep each snooze and each unsnooze', async () => {
    const snoozes = await loadStore()
    const until = Date.now() + HOUR_MS
    snoozes.snooze('t1', until)
    snoozes.unsnooze('t1')
    expect(setSnooze.mock.calls).toEqual([
      ['t1', until],
      ['t1', null],
    ])
  })

  it("shows the core's snoozes, dropping any that ran out", async () => {
    const snoozes = await loadStore()
    snoozes.hydrate([
      { id: 't1', untilMs: Date.now() + HOUR_MS },
      { id: 't2', untilMs: Date.now() - 1 },
    ])
    expect(Object.keys(snoozes.until)).toEqual(['t1'])
  })

  it('brings over snoozes an older build kept in the window once', async () => {
    const stored = new Map<string, string>([
      ['cormux-sidebar-snoozed', JSON.stringify({ t1: 5, bad: 'x' })],
    ])
    vi.stubGlobal('localStorage', {
      getItem: (key: string) => stored.get(key) ?? null,
      setItem: (key: string, value: string) => stored.set(key, value),
      removeItem: (key: string) => stored.delete(key),
    })
    const snoozes = await loadStore()
    snoozes.hydrate([])
    snoozes.hydrate([])
    await vi.waitFor(() =>
      expect(stored.has('cormux-sidebar-snoozed')).toBe(false),
    )
    expect(importSnoozes.mock.calls).toEqual([[[{ id: 't1', untilMs: 5 }]]])
  })
})
