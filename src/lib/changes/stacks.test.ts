import { describe, expect, it, vi } from 'vitest'
import { deferred } from '$lib/core/fixtures'
import type {
  StackBranch,
  WorkspaceStack,
  WorkspaceStackPrs,
} from '$lib/ipc/bindings'

type Reply<T> = { status: 'ok'; data: T }
const core = vi.hoisted(() => ({
  stacks: [] as Promise<Reply<WorkspaceStack>>[],
  prs: [] as Promise<Reply<WorkspaceStackPrs>>[],
  stackReads: 0,
}))

vi.mock(import('$lib/ipc/bindings'), async (importOriginal) => ({
  ...(await importOriginal()),
  commands: {} as never,
  events: {} as never,
}))
vi.mock('$lib/ipc', () => ({
  commands: {
    getWorkspaceStack: () => {
      core.stackReads += 1
      return core.stacks.shift()!
    },
    getWorkspaceStackPrs: () => core.prs.shift()!,
  },
}))

const { stacks } = await import('./stacks.svelte')

const level = (name: string, over: Partial<StackBranch> = {}): StackBranch => ({
  name,
  parent: 'main',
  files: 3,
  additions: 40,
  deletions: 2,
  commits: 1,
  current: name === 'feat/a',
  merged: false,
  queued: false,
  needsRebase: false,
  pr: { number: 7, url: null, state: 'open' },
  hold: null,
  ...over,
})
const stack = (id: string): WorkspaceStack =>
  ({ workspaceId: id, status: 'stacked', branches: [level('feat/a')] }) as never
const merged = (id: string): WorkspaceStackPrs => ({
  workspaceId: id,
  stacked: true,
  branches: [
    {
      name: 'feat/a',
      merged: true,
      queued: false,
      pr: { number: 7, url: null, state: 'merged' },
    },
  ],
})
const ok = <T>(data: T) => Promise.resolve({ status: 'ok' as const, data })

describe('stacks.loadPrs', () => {
  it('reads no stack, and answers for a workspace never opened', async () => {
    core.prs.push(ok(merged('w1')))
    await stacks.loadPrs('w1')
    expect(core.stackReads).toBe(0)
    expect(stacks.get('w1')).toBeUndefined()
    expect(stacks.prFor('w1', 'feat/a')?.state).toBe('merged')
    expect(stacks.isStacked('w1')).toBe(true)
  })

  it('patches PR states into a stack already read, keeping its counts', async () => {
    core.stacks.push(ok(stack('w2')))
    await stacks.load('w2')
    core.prs.push(ok(merged('w2')))
    await stacks.loadPrs('w2')
    const patched = stacks.branchFor('w2', 'feat/a')!
    expect(patched.merged).toBe(true)
    expect(patched.pr?.state).toBe('merged')
    expect(patched.additions).toBe(40)
    expect(stacks.prFor('w2', 'feat/a')?.state).toBe('merged')
  })

  it('is overtaken by a stack read started after it', async () => {
    const late = deferred<Reply<WorkspaceStackPrs>>()
    core.prs.push(late.promise)
    const prRead = stacks.loadPrs('w3')
    core.stacks.push(ok(stack('w3')))
    await stacks.load('w3')
    late.resolve({ status: 'ok', data: merged('w3') })
    await prRead
    expect(stacks.prFor('w3', 'feat/a')?.state).toBe('open')
    expect(stacks.branchFor('w3', 'feat/a')?.merged).toBe(false)
  })

  it('gives way to the next stack read', async () => {
    core.prs.push(ok(merged('w4')))
    await stacks.loadPrs('w4')
    core.stacks.push(ok(stack('w4')))
    await stacks.load('w4')
    expect(stacks.prFor('w4', 'feat/a')?.state).toBe('open')
  })
})
