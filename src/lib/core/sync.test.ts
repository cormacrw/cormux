import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Snapshot } from '$lib/ipc/bindings'
import { deferred } from './fixtures'

vi.mock('$lib/ipc/bindings', () => ({ commands: {}, events: {} }))

const { createSync } = await import('./sync')

const snapshot = (version: number) => ({ version }) as Snapshot

const NO_CHANGE = { repoGit: false }

describe('sync', () => {
  it('drops a snapshot older than the one already applied', async () => {
    const fetches = [snapshot(5), snapshot(3)]
    const sync = createSync(async () => fetches.shift()!)
    const seen: number[] = []
    sync.onSnapshot((s) => seen.push(s.version))

    await sync.refreshSnapshot()
    await sync.refreshSnapshot()

    expect(seen).toEqual([5])
  })

  it('applies a snapshot at the same version, since not every change bumps it', async () => {
    const sync = createSync(async () => snapshot(4))
    const seen: number[] = []
    sync.onSnapshot((s) => seen.push(s.version))

    await sync.refreshSnapshot()
    await sync.refreshSnapshot()

    expect(seen).toEqual([4, 4])
  })

  it('gives a store that registers late the last snapshot at once', async () => {
    const sync = createSync(async () => snapshot(2))
    await sync.refreshSnapshot()

    const seen: number[] = []
    sync.onSnapshot((s) => seen.push(s.version))

    expect(seen).toEqual([2])
  })

  it('re-reads after a caller asks during a fetch, so the caller sees what it did', async () => {
    const first = deferred<Snapshot>()
    const fetch = vi
      .fn<() => Promise<Snapshot>>()
      .mockReturnValueOnce(first.promise)
      .mockResolvedValueOnce(snapshot(2))
    const sync = createSync(fetch)
    const seen: number[] = []
    sync.onSnapshot((s) => seen.push(s.version))

    const running = sync.refreshSnapshot()
    const asked = sync.refreshSnapshot()
    first.resolve(snapshot(1))
    await asked
    await running

    expect(fetch).toHaveBeenCalledTimes(2)
    expect(seen).toEqual([1, 2])
  })

  it('reports a gap when an event skips a version, and the change otherwise', async () => {
    const sync = createSync(async () => snapshot(3))
    await sync.refreshSnapshot()
    const changes: unknown[] = []
    sync.onChange((change) => changes.push(change))

    sync.receive({ version: 4, change: { repoGit: true } })
    sync.receive({ version: 6, change: NO_CHANGE })

    expect(changes).toEqual([{ repoGit: true }, 'gap'])
  })

  describe('an event', () => {
    beforeEach(() => vi.useFakeTimers())
    afterEach(() => vi.useRealTimers())

    it('fetches when no snapshot holds its change yet', async () => {
      const fetch = vi.fn(async () => snapshot(2))
      const sync = createSync(fetch)
      sync.receive({ version: 1, change: NO_CHANGE })
      await vi.runAllTimersAsync()
      expect(fetch).toHaveBeenCalledTimes(1)
    })

    it('fetches nothing when the snapshot applied already holds it', async () => {
      const fetch = vi.fn(async () => snapshot(3))
      const sync = createSync(fetch)
      await sync.refreshSnapshot()
      sync.receive({ version: 3, change: NO_CHANGE })
      await vi.runAllTimersAsync()
      expect(fetch).toHaveBeenCalledTimes(1)
    })

    it('shares the read a change made in the window asks for after it', async () => {
      // The core sends the event before the command answers; the caller then re-reads.
      let version = 1
      const fetch = vi.fn(async () => snapshot(version))
      const sync = createSync(fetch)
      await sync.refreshSnapshot()
      version = 2
      sync.receive({ version: 2, change: NO_CHANGE })
      await sync.refreshSnapshot()
      await vi.runAllTimersAsync()
      expect(fetch).toHaveBeenCalledTimes(2)
    })

    it('waits for a read on its way, then fetches if that read missed it', async () => {
      const first = deferred<Snapshot>()
      const fetch = vi
        .fn<() => Promise<Snapshot>>()
        .mockReturnValueOnce(first.promise)
        .mockResolvedValueOnce(snapshot(5))
      const sync = createSync(fetch)
      const seen: number[] = []
      sync.onSnapshot((s) => seen.push(s.version))

      const running = sync.refreshSnapshot()
      sync.receive({ version: 5, change: NO_CHANGE })
      await vi.advanceTimersByTimeAsync(50)
      expect(fetch).toHaveBeenCalledTimes(1)
      // Read before the event went out, so it can't hold its change.
      first.resolve(snapshot(4))
      await running
      await vi.runAllTimersAsync()

      expect(fetch).toHaveBeenCalledTimes(2)
      expect(seen).toEqual([4, 5])
    })

    it('still fetches after a read on its way fails', async () => {
      const fetch = vi
        .fn<() => Promise<Snapshot>>()
        .mockRejectedValueOnce(new Error('down'))
        .mockResolvedValueOnce(snapshot(1))
      const sync = createSync(fetch)
      const running = sync.refreshSnapshot().catch(() => {})
      sync.receive({ version: 1, change: NO_CHANGE })
      await running
      await vi.runAllTimersAsync()
      expect(fetch).toHaveBeenCalledTimes(2)
    })
  })
})
