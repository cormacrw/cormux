import { flushSync } from 'svelte'
import { describe, expect, it, vi } from 'vitest'
import type { Snapshot } from '$lib/ipc/bindings'
import { createFixtures } from '$lib/dev/harness/fixtures'
import { coreHandlers } from '$lib/dev/harness/handlers/core'
import type { HarnessRuntime } from '$lib/dev/harness/runtime'

// Hoisted with the mock below, which runs before this file's imports; filled in once they have.
const core = vi.hoisted(() => ({ snapshot: (): unknown => null }))

// The harness's own snapshot, so the stores see what the app does.
const db = createFixtures()
const { get_snapshot } = coreHandlers({
  db,
  emitStateChanged: () => {},
} as unknown as HarnessRuntime)
core.snapshot = () => get_snapshot() as Snapshot

vi.mock('$lib/ipc/bindings', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  commands: {
    getSnapshot: async () => ({ status: 'ok', data: core.snapshot() }),
    getRepoGit: async () => ({ status: 'ok', data: [] }),
    importSnoozes: async () => ({ status: 'ok', data: null }),
  },
  events: {},
}))
vi.mock('@tauri-apps/api/core', () => ({
  convertFileSrc: (path: string) => `asset://${path}`,
  invoke: async () => null,
}))

const { refreshSnapshot } = await import('$lib/core/sync')
const { sidebarWorkspaces } = await import('./thread-list-store.svelte')
const { repos } = await import('$lib/state/repos.svelte')

/** How many times each reader re-runs across `during`, after the first run. */
async function reruns(
  readers: Record<string, () => unknown>,
  during: () => Promise<void>,
) {
  const counts: Record<string, number> = {}
  const stop = $effect.root(() => {
    for (const [name, read] of Object.entries(readers)) {
      counts[name] = -1
      $effect(() => {
        void read()
        counts[name]! += 1
      })
    }
  })
  flushSync()
  await during()
  flushSync()
  stop()
  return counts
}

const sidebarReaders = {
  items: () => sidebarWorkspaces.items,
  sections: () => sidebarWorkspaces.sections,
  thumbnails: () => repos.thumbnailUrlById,
  runCommands: () => repos.runCommandById,
  committedSetups: () => repos.committedSetupById,
  removalBlocks: () => repos.removalBlockById,
}

const unchanged = async () => {
  await refreshSnapshot()
  await refreshSnapshot()
}

describe('the sidebar list', () => {
  it('does no work for a snapshot that changed nothing', async () => {
    await refreshSnapshot()
    expect(sidebarWorkspaces.sections.threads.length).toBeGreaterThan(0)
    const counts = await reruns(sidebarReaders, unchanged)
    expect(counts).toEqual({
      items: 0,
      sections: 0,
      thumbnails: 0,
      runCommands: 0,
      committedSetups: 0,
      removalBlocks: 0,
    })
  })

  it('does no work for an unchanged snapshot with a thread snoozed', async () => {
    const id = db.snapshot.workspaces[0]!.id
    db.snapshot.persisted.snoozes = [{ id, untilMs: Date.now() + 3_600_000 }]
    await refreshSnapshot()
    expect(sidebarWorkspaces.sections.snoozed.map((item) => item.id)).toEqual([
      id,
    ])
    const counts = await reruns(sidebarReaders, unchanged)
    expect(counts.sections).toBe(0)
    db.snapshot.persisted.snoozes = []
    await refreshSnapshot()
    expect(sidebarWorkspaces.sections.snoozed).toEqual([])
  })

  it('still moves a thread when the snapshot does change', async () => {
    await refreshSnapshot()
    const first = sidebarWorkspaces.items[0]!
    const renamed = `${first.title} (renamed)`
    db.snapshot.workspaces = db.snapshot.workspaces.map((ws) =>
      ws.id === first.id ? { ...ws, name: renamed } : ws,
    )
    await refreshSnapshot()
    expect(
      sidebarWorkspaces.items.find((item) => item.id === first.id)?.title,
    ).toBe(renamed)
  })
})
