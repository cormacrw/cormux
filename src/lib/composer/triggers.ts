// The composer's trigger words: `/skill` and `@repo`. Typing one opens its
// picker; picking replaces the word.
import type { RepoRecord, Skill } from '$lib/ipc/bindings'
import { filterRepos, repoAlias } from './repo-aliases'
import { filterSkills } from './skill-picker'

/** A trigger word in the draft: where it starts and ends, and what's typed before the caret. */
export type TriggerWord = { start: number; end: number; query: string }

const TRIGGERS = {
  // Not a path: `src/app` and `/usr/bin` aren't skills.
  skill: { sigil: '/', chars: '[^\\s/]' },
  // Not an email (`me@example.com`) or a scoped package (`@tauri-apps/api`).
  repo: { sigil: '@', chars: '[\\w.-]' },
} as const

type TriggerKind = keyof typeof TRIGGERS

/** The `kind` word the caret is in, when it starts the draft or follows whitespace, or null. */
function wordAt(
  kind: TriggerKind,
  draft: string,
  caret: number,
): TriggerWord | null {
  const { sigil, chars } = TRIGGERS[kind]
  const match = new RegExp(`(^|\\s)\\${sigil}(${chars}*)$`).exec(
    draft.slice(0, caret),
  )
  if (!match) return null
  const rest = /^\S*/.exec(draft.slice(caret))?.[0] ?? ''
  if (!new RegExp(`^${chars}*$`).test(rest)) return null
  return {
    start: match.index + (match[1]?.length ?? 0),
    end: caret + rest.length,
    query: match[2] ?? '',
  }
}

/** The draft with `word` swapped for `text` and a space after it, and where the caret goes. */
export function replaceWord(
  draft: string,
  word: TriggerWord,
  text: string,
): { text: string; caret: number } {
  const rest = draft.slice(word.end)
  const space = /^\s/.test(rest) ? '' : ' '
  return {
    text: draft.slice(0, word.start) + text + space + rest,
    caret: word.start + text.length + 1,
  }
}

/** What the pickers choose from; skills are null until they've been read. */
type PickerSources = {
  skills: Skill[] | null
  repos: RepoRecord[]
}

type Option = {
  key: string
  label: string
  /** What replaces the trigger word. */
  insert: string
}

type Picker =
  | { kind: 'skill'; word: TriggerWord; options: (Option & { item: Skill })[] }
  | {
      kind: 'repo'
      word: TriggerWord
      options: (Option & { item: RepoRecord })[]
    }

/** The picker the caret's word opens, with what matches it, or null. */
export function pickerAt(
  draft: string,
  caret: number,
  sources: PickerSources,
): Picker | null {
  const at = Math.min(caret, draft.length)
  const skill = wordAt('skill', draft, at)
  if (skill) {
    const skills = sources.skills
      ? filterSkills(sources.skills, skill.query)
      : []
    return {
      kind: 'skill',
      word: skill,
      options: skills.map((item) => ({
        item,
        key: item.name,
        label: `/${item.name}`,
        insert: `/${item.name}`,
      })),
    }
  }
  const repo = wordAt('repo', draft, at)
  if (repo) {
    return {
      kind: 'repo',
      word: repo,
      options: filterRepos(sources.repos, repo.query).map((item) => ({
        item,
        key: item.id,
        label: `@${repoAlias(item)}`,
        insert: `@${repoAlias(item)}`,
      })),
    }
  }
  return null
}
