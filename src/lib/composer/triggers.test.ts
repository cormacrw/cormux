import { describe, expect, it } from 'vitest'
import type { RepoRecord } from '$lib/ipc/bindings'
import { pickerAt, replaceWord } from './triggers'

const repo = {
  id: 'r1',
  name: 'web admin',
  path: '/dev/web-admin',
} as RepoRecord
const sources = { skills: null, repos: [repo] }

/** The trigger word a picker opens on with the caret at `caret`, if it's a `kind` picker. */
function wordAt(kind: 'skill' | 'repo', draft: string, caret: number) {
  const picker = pickerAt(draft, caret, sources)
  return picker?.kind === kind ? picker.word : null
}

describe('the word a picker opens on', () => {
  const at = (kind: Parameters<typeof wordAt>[0], draft: string) =>
    wordAt(kind, draft, draft.length)

  it('reads the slash word before the caret, anywhere in the draft', () => {
    expect(at('skill', '/')).toEqual({ start: 0, end: 1, query: '' })
    expect(at('skill', '/dep')?.query).toBe('dep')
    expect(at('skill', 'please run /dep')).toEqual({
      start: 11,
      end: 15,
      query: 'dep',
    })
    expect(at('skill', 'first line\n/rev')?.query).toBe('rev')
  })

  it('covers the rest of the word when the caret is inside it', () => {
    expect(wordAt('skill', '/deploy now', 4)).toEqual({
      start: 0,
      end: 7,
      query: 'dep',
    })
  })

  it('ignores paths and words that are not a slash word', () => {
    expect(at('skill', '')).toBeNull()
    expect(at('skill', 'hi')).toBeNull()
    expect(at('skill', 'src/app')).toBeNull()
    expect(at('skill', '/usr/bin')).toBeNull()
    expect(wordAt('skill', '/usr/bin', 2)).toBeNull()
    expect(at('skill', '/deploy now')).toBeNull()
  })

  it('finds the @ word the caret is in, but not emails or packages', () => {
    expect(at('repo', 'look at @cor')).toEqual({
      start: 8,
      end: 12,
      query: 'cor',
    })
    expect(at('repo', '@')).toEqual({ start: 0, end: 1, query: '' })
    expect(at('repo', 'mail me@example.com')).toBeNull()
    expect(at('repo', 'install @tauri-apps/api')).toBeNull()
    expect(at('repo', 'no at sign')).toBeNull()
  })
})

describe('replaceWord', () => {
  it('replaces just the word, with a space after it and the caret past that', () => {
    const draft = 'please /rev the diff'
    expect(
      replaceWord(draft, wordAt('skill', draft, 11)!, '/code-review'),
    ).toEqual({
      text: 'please /code-review the diff',
      caret: 20,
    })
    expect(replaceWord('/de', wordAt('skill', '/de', 3)!, '/deploy')).toEqual({
      text: '/deploy ',
      caret: 8,
    })
    expect(
      replaceWord(
        'compare @co with this',
        { start: 8, end: 11, query: 'co' },
        '@cormux',
      ),
    ).toEqual({ text: 'compare @cormux with this', caret: 16 })
  })
})

describe('pickerAt', () => {
  it('opens the picker for the word at the caret, with what each option puts in', () => {
    expect(pickerAt('@we', 3, sources)?.options[0]).toMatchObject({
      label: '@web-admin',
      insert: '@web-admin',
    })
    expect(pickerAt('plain words', 11, sources)).toBeNull()
  })

  it('opens skills before they are read, and nothing on # or !', () => {
    expect(pickerAt('/', 1, sources)).toMatchObject({
      kind: 'skill',
      options: [],
    })
    expect(pickerAt('#eng', 4, sources)).toBeNull()
    expect(pickerAt('!te', 3, sources)).toBeNull()
  })
})
