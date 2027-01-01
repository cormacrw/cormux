import { describe, expect, it } from 'vitest'
import { prByFullName, prByNumber, prForBranch } from './pr-lookup'
import type { PullRequest } from './prs.svelte'

const pr = (patch: Partial<PullRequest>): PullRequest => ({
  id: 'acme/app#1',
  num: 1,
  title: 'Test',
  author: 'you',
  head: 'feat/x',
  base: 'main',
  checks: 'running',
  review: 'required',
  files: 1,
  isDraft: false,
  htmlUrl: '',
  repoFullName: 'acme/app',
  repoId: 'app',
  ...patch,
})

describe('PR lookups', () => {
  const first = pr({ id: 'a' })
  const second = pr({ id: 'b' })
  const elsewhere = pr({ id: 'c', num: 2, head: 'feat/y', repoId: 'other' })
  const unknownRepo = pr({ id: 'd', num: 3, head: 'feat/z', repoId: null })
  const items = [first, second, elsewhere, unknownRepo]

  it('finds by repo and branch, and by repo and number', () => {
    expect(prForBranch(items, 'other', 'feat/y')).toBe(elsewhere)
    expect(prByNumber(items, 'other', 2)).toBe(elsewhere)
    expect(prForBranch(items, 'app', 'feat/y')).toBeUndefined()
    expect(prByNumber(items, 'app', 2)).toBeUndefined()
  })

  it('answers with the first match, as a scan of the list did', () => {
    expect(prForBranch(items, 'app', 'feat/x')).toBe(first)
    expect(prByNumber(items, 'app', 1)).toBe(first)
    expect(prByFullName(items, 'acme/app', 1)).toBe(first)
  })

  it("never matches a PR whose repo Cormux doesn't have by repo id", () => {
    expect(prForBranch(items, '', 'feat/z')).toBeUndefined()
    expect(prByNumber(items, '', 3)).toBeUndefined()
    expect(prByFullName(items, 'acme/app', 3)).toBe(unknownRepo)
  })

  it('sees a new list, not the one it indexed before', () => {
    const next = [pr({ id: 'e', head: 'feat/new' })]
    expect(prForBranch(items, 'app', 'feat/new')).toBeUndefined()
    expect(prForBranch(next, 'app', 'feat/new')?.id).toBe('e')
  })
})
