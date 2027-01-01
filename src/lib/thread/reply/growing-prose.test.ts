import { Marked, type Token } from 'marked'
import { describe, expect, it } from 'vitest'
import { stableMarkdown } from '$lib/thread/typing'
import { isBeforeAfter, splitMedia } from './media'
import {
  GrowingProse,
  parseProse,
  parseReply,
  replyProse,
  splitReply,
  type ReplySegment,
} from './parse'
import { BLOCKS, type ReplyBlock } from './registry'

// How replies were split before they were lexed in pieces: the whole text through
// `marked.lexer`, every time. Both lexers must agree with it on every text.
const marked = new Marked({ gfm: true, breaks: true })
const SPLITTABLE = new Set(['paragraph', 'html', 'space', 'text'])

function tokenBlock(token: Token): ReplyBlock | null {
  for (const def of BLOCKS) {
    if ('hidden' in def || !('token' in def.match)) continue
    const body = def.match.token(token)
    if (body === null) continue
    const data = def.parse(body)
    if (data !== null) return { kind: def.kind, data } as ReplyBlock
  }
  return null
}

function reference(text: string, streaming: boolean): ReplySegment[] {
  const tokens = marked.lexer(text)
  const growing = tokens.findLastIndex((token) => token.type !== 'space')
  const segments: ReplySegment[] = []
  const addText = (raw: string, isBlock: boolean) => {
    if (!raw) return
    const blocks = isBlock && raw.trim() ? [raw] : []
    const previous = segments.at(-1)
    if (previous?.kind === 'text') {
      previous.raw += raw
      previous.blocks.push(...blocks)
    } else segments.push({ kind: 'text', raw, blocks })
  }
  tokens.forEach((token, index) => {
    const block = streaming && index === growing ? null : tokenBlock(token)
    if (block) segments.push({ kind: 'block', raw: token.raw, block })
    else if (SPLITTABLE.has(token.type)) {
      for (const part of splitMedia(token.raw)) {
        if (typeof part !== 'string') segments.push({ kind: 'media', ...part })
        else addText(part, token.type !== 'space')
      }
    } else addText(token.raw, true)
  })
  const paired: ReplySegment[] = []
  for (let at = 0; at < segments.length; at += 1) {
    const first = segments[at]!
    const gap = segments[at + 1]
    const nextAt = gap?.kind === 'text' && !gap.raw.trim() ? at + 2 : at + 1
    const second = segments[nextAt]
    if (
      first.kind === 'media' &&
      second?.kind === 'media' &&
      isBeforeAfter(first, second)
    ) {
      paired.push({
        kind: 'compare',
        raw: segments
          .slice(at, nextAt + 1)
          .map((segment) => segment.raw)
          .join(''),
        before: first.source,
        after: second.source,
      })
      at = nextAt
    } else paired.push(first)
  }
  return paired
}

/** The segments without `renderWhole`, which the reference doesn't know about. */
const plain = (segments: ReplySegment[]) =>
  segments.map((segment) => {
    if (segment.kind !== 'text') return segment
    const rest: Partial<typeof segment> = { ...segment }
    delete rest.renderWhole
    return rest
  })

// Lines agents write, and the ones that make markdown change its mind about earlier lines:
// setext underlines, lazy continuations, list continuations, tables, fences, definitions.
const LINES = [
  'Some text here',
  'more **bold text',
  'and `code` in a line',
  'a `half open',
  '# Heading',
  '## Sub heading',
  '#',
  '#nospace',
  '- item',
  '- ',
  '-',
  '  - nested item',
  '  continued in the item',
  '1. one',
  '2. two',
  '10) ten',
  '* star',
  '+ plus',
  '> quote',
  '> > deeper',
  '>',
  '```ts',
  '```',
  '~~~',
  '```mermaid',
  'graph TD;A-->B',
  '```json',
  '{"a": [1, 2, 3], "b": {"c": 1}}',
  'const a = 1',
  '    indented code',
  '\tindented with a tab',
  '',
  '',
  '',
  '| a | b |',
  '|---|---|',
  '| 1 | 2 |',
  'a | b',
  '---',
  '===',
  '***',
  '___',
  '[ref]: https://example.com',
  '[ref]: https://example.org "Title"',
  'See [ref] and [other][ref].',
  '<div>',
  '</div>',
  '<details><summary>More</summary>',
  '<!-- a comment',
  '-->',
  '<span>inline</span> html',
  '$$',
  'E = mc^2',
  '$$x^2$$',
  '![Shot](/tmp/shot.png)',
  '![Before the fix](/tmp/before.png)',
  '![After the fix](/tmp/after.png)',
  '[recording](/tmp/run.mp4)',
  '[a link](https://example.com/a',
  'Term\r',
  '   ',
  '<run>',
]

function random(seed: number) {
  let state = seed >>> 0
  return () => {
    state = (state * 1664525 + 1013904223) >>> 0
    return state / 2 ** 32
  }
}

function document(next: () => number, lines = LINES): string {
  const count = 1 + Math.floor(next() * 40)
  return Array.from(
    { length: count },
    () => lines[Math.floor(next() * lines.length)],
  ).join('\n')
}

/** Growing prefixes of `text`, cut anywhere, the way chunks arrive and typing reveals them. */
function prefixes(text: string, next: () => number): string[] {
  const cuts: string[] = []
  let at = 0
  while (at < text.length) {
    at = Math.min(text.length, at + 1 + Math.floor(next() * 12))
    cuts.push(text.slice(0, at))
  }
  return cuts
}

describe('GrowingProse', () => {
  it('splits every step of a growing text as lexing it whole does', () => {
    let steps = 0
    for (let seed = 1; seed <= 1500; seed++) {
      const next = random(seed)
      const text = document(next)
      // As it types (through stableMarkdown, which closes what's open) and as it streams raw.
      const typed = next() < 0.5
      const prose = new GrowingProse()
      for (const prefix of prefixes(text, next)) {
        const shown = typed ? stableMarkdown(prefix) : prefix
        const expected = reference(shown, true)
        const got = prose.segments(shown)
        if (JSON.stringify(plain(got)) !== JSON.stringify(expected)) {
          expect({ seed, shown, got: plain(got) }).toEqual({
            seed,
            shown,
            got: expected,
          })
        }
        steps++
      }
    }
    expect(steps).toBeGreaterThan(10_000)
  }, 60_000)

  it('copes with text that shrinks or changes before its end', () => {
    const prose = new GrowingProse()
    const texts = [
      'One\n\nTwo\n\nThree\n\nFour',
      'One\n\nTwo\n\nThree',
      'One\n\nTwo\n\nThree\n\n| a |',
      'One\n\nTwo\n\nThree\n===',
      'One\n\nSomething else entirely',
      '',
      'Fresh',
    ]
    for (const text of texts) {
      expect(plain(prose.segments(text))).toEqual(reference(text, true))
    }
  })
})

describe('parseProse', () => {
  it('splits a finished text as marked.lexer does', () => {
    for (let seed = 1; seed <= 1500; seed++) {
      const text = document(random(seed))
      expect(plain(parseProse(text, { streaming: false }))).toEqual(
        reference(text, false),
      )
    }
  })

  it('marks prose whose blocks only render together', () => {
    const [text] = parseProse('See [x].\n\n[x]: https://example.com', {
      streaming: false,
    })
    expect(text).toMatchObject({ kind: 'text', renderWhole: true })
    const [html] = parseProse('<div>\n\nInside\n\n</div>', {
      streaming: false,
    })
    expect(html).toMatchObject({ kind: 'text', renderWhole: true })
    // A definition marked folds into the paragraph before it, cut loose by the media there.
    const folded = parseProse(
      '![shot](/tmp/after.png)\n[a]: https://a.test\n* [a]',
      { streaming: false },
    ).find((segment) => segment.kind === 'text')
    expect(folded).toMatchObject({ renderWhole: true })
    const [prose] = parseProse('One\n\n- two', { streaming: false })
    expect(prose).not.toHaveProperty('renderWhole')
  })
})

describe('splitReply', () => {
  it('gives the prose and tag blocks parseReply does, without lexing', () => {
    const tags = [
      '',
      '\n\n<run>\n{"command":"pnpm test","exitCode":0}\n</run>',
      '\n<run>\n{"command"',
      '<ru',
    ]
    // A label defined twice leaves its second definition out of the lexed text; see below.
    const once = LINES.filter((line) => !line.startsWith('[ref]:'))
    for (let seed = 1; seed <= 500; seed++) {
      const next = random(seed)
      const text =
        document(next, once) + tags[Math.floor(next() * tags.length)]! + 'Tail'
      for (const streaming of [false, true]) {
        const segments = parseReply(text, { streaming })
        const split = splitReply(text, { streaming })
        expect(split.prose).toBe(replyProse(segments))
        expect(split.tagged).toEqual(
          segments.filter((segment) => segment.kind === 'tagBlock'),
        )
        expect(split.shows).toBe(segments.length > 0)
      }
    }
    expect(splitReply('', { streaming: true }).shows).toBe(false)
  })

  it('keeps a repeated link definition that the lexer drops', () => {
    const text = 'See [a].\n\n[a]: https://one.test\n[a]: https://two.test'
    expect(replyProse(parseReply(text, { streaming: false }))).toBe(
      'See [a].\n\n[a]: https://one.test',
    )
    expect(splitReply(text, { streaming: false }).prose).toBe(text)
  })
})
