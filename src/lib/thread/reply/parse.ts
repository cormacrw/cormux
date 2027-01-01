import { Lexer, Marked, type Links, type Token, type Tokens } from 'marked'
import { memoByText } from '$lib/memo'
import { isBeforeAfter, splitMedia, type MediaReference } from './media'
import { BLOCKS, type ReplyBlock } from './registry'
import { findTagBlock } from './tag-block'

/** A reply as it renders, in order. `raw` is each part's markdown source. */
export type ReplySegment =
  /**
   * Markdown, with its top-level blocks (`blocks`) so each renders, and is cached, on its own.
   * `renderWhole` marks markdown whose blocks don't render the same apart: a reference link
   * resolves against a definition in another block, and raw HTML can wrap the blocks after it.
   */
  | { kind: 'text'; raw: string; blocks: string[]; renderWhole?: true }
  | ({ kind: 'media' } & MediaReference)
  | { kind: 'compare'; raw: string; before: string; after: string }
  | { kind: 'block'; raw: string; block: ReplyBlock }
  /** Data the agent appended in tags; it shows after the prose. */
  | { kind: 'tagBlock'; raw: string; block: ReplyBlock }

type ParseOptions = {
  /**
   * The reply is still being written, so a block that isn't finished is held back: the last
   * top-level block stays markdown, and an unclosed tag block isn't shown at all.
   */
  streaming: boolean
}

const marked = new Marked({ gfm: true, breaks: true })

/**
 * The top-level tokens, as `marked.lexer` reads them, without their inline tokens: a reply is
 * split by its blocks' type and source alone. `links` are definitions read earlier in the same
 * text, for text lexed from partway through.
 */
function blockTokens(text: string, links?: Links): Token[] {
  const lexer = new Lexer({ ...marked.defaults })
  if (links) Object.assign(lexer.tokens.links, links)
  return lexer.blockTokens(text, lexer.tokens)
}

const normalise = (text: string) =>
  text.includes('\r') ? text.replace(/\r\n|\r/g, '\n') : text

// Only these top-level tokens are cut around their media. Cutting a table, list or quote would
// leave the markdown on either side unparseable, so media in those stays in the prose and is
// mounted in place once rendered.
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

function addText(
  segments: ReplySegment[],
  raw: string,
  isBlock: boolean,
  renderWhole: boolean,
) {
  if (!raw) return
  const blocks = isBlock && raw.trim() ? [raw] : []
  const previous = segments.at(-1)
  if (previous?.kind === 'text') {
    previous.raw += raw
    previous.blocks.push(...blocks)
    if (renderWhole) previous.renderWhole = true
  } else {
    segments.push({
      kind: 'text',
      raw,
      blocks,
      ...(renderWhole && { renderWhole }),
    })
  }
}

function pairBeforeAfter(segments: ReplySegment[]): ReplySegment[] {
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
    } else {
      paired.push(first)
    }
  }
  return paired
}

/** What one top-level token renders as, before neighbouring text is joined up. */
type Piece =
  | { kind: 'block'; raw: string; block: ReplyBlock }
  | ({ kind: 'media' } & MediaReference)
  | { kind: 'text'; raw: string; isBlock: boolean }

// A finished token's pieces don't change, and a growing reply keeps its earlier tokens, so each
// is split once rather than on every frame.
const finishedPieces = new WeakMap<Token, Piece[]>()

function tokenPieces(token: Token, growing: boolean): Piece[] {
  const known = growing ? undefined : finishedPieces.get(token)
  if (known) return known
  const block = growing ? null : tokenBlock(token)
  let pieces: Piece[]
  if (block) {
    pieces = [{ kind: 'block', raw: token.raw, block }]
  } else if (SPLITTABLE.has(token.type)) {
    pieces = splitMedia(token.raw).map((part) =>
      typeof part === 'string'
        ? { kind: 'text', raw: part, isBlock: token.type !== 'space' }
        : { kind: 'media', ...part },
    )
  } else {
    pieces = [{ kind: 'text', raw: token.raw, isBlock: true }]
  }
  if (!growing) finishedPieces.set(token, pieces)
  return pieces
}

// Tokens whose blocks render differently apart than together; see `renderWhole`. A definition
// can also hide in another token (marked folds one into the paragraph before it) and come out
// as one once media cuts that paragraph, so a line that looks like one counts too.
const BINDS_OTHER_BLOCKS = new Set(['def', 'html'])
const DEFINITION_LINE = /^ {0,3}\[[^\]\n]+\]:/m

/**
 * Markdown split at what renders as components: fenced and math blocks, local media and
 * before/after pairs. Only top-level blocks count, so a fence inside a list stays in the list.
 * Tag blocks aren't looked for; see `parseReply`.
 */
function segmentsOf(tokens: Token[], streaming: boolean): ReplySegment[] {
  const growing = streaming
    ? tokens.findLastIndex((token) => token.type !== 'space')
    : -1
  const segments: ReplySegment[] = []
  tokens.forEach((token, index) => {
    // Only a finished text renders whole, so a growing one needn't look for definitions.
    const whole =
      BINDS_OTHER_BLOCKS.has(token.type) ||
      (!streaming && DEFINITION_LINE.test(token.raw))
    for (const piece of tokenPieces(token, index === growing)) {
      if (piece.kind === 'text') {
        addText(segments, piece.raw, piece.isBlock, whole)
      } else {
        segments.push(piece)
      }
    }
  })
  return pairBeforeAfter(segments)
}

function parseMarkdown(text: string, streaming: boolean): ReplySegment[] {
  return segmentsOf(blockTokens(normalise(text)), streaming)
}

/** Whether the line before `at` (which starts a line) is blank. */
function afterBlankLine(text: string, at: number): boolean {
  if (at < 1 || text[at - 1] !== '\n') return false
  let back = at - 2
  while (back >= 0 && (text[back] === ' ' || text[back] === '\t')) back--
  return back < 0 || text[back] === '\n'
}

/**
 * A reply's prose as it's written, lexed again each time only from the last blank line before
 * its last block. Lexing it all from the start on every frame made a long reply's typing cost
 * grow with the square of its length.
 */
export class GrowingProse {
  private text = ''
  private tokens: Token[] = []
  /** Where each token starts in `text`. */
  private starts: number[] = []

  segments(text: string): ReplySegment[] {
    return segmentsOf(this.lex(normalise(text)), true)
  }

  private lex(text: string): Token[] {
    const keep = this.reusable(text)
    const from = keep > 0 ? this.starts[keep]! : 0
    const kept = this.tokens.slice(0, keep)
    const links: Links = Object.create(null) as Links
    for (const token of kept) {
      // The first definition of a label wins, as in one pass over the whole text.
      if (token.type === 'def') {
        const def = token as Tokens.Def
        links[def.tag] ??= def
      }
    }
    const tail = blockTokens(text.slice(from), links)
    const starts = this.starts.slice(0, keep)
    let at = from
    for (const token of tail) {
      starts.push(at)
      at += token.raw.length
    }
    const tokens = [...kept, ...tail]
    // A repeated definition leaves no token, so the tokens no longer cover the text and the
    // offsets can't be trusted: start over next time.
    const covers = at === text.length
    this.text = covers ? text : ''
    this.tokens = covers ? tokens : []
    this.starts = covers ? starts : []
    return tokens
  }

  /**
   * How many leading tokens of the last lex still hold, given the text still starts with
   * everything before its last block: those before a block that follows a blank line. Nothing
   * reaches back over a blank line but a list, a fence, a comment or indented code, and those
   * only while the line after the blank continues them, which that block's first line decides.
   * Without the blank, a paragraph's end can turn on the line after the next one (`===` under
   * it makes a heading), so a block that only follows another could still be pulled into it.
   */
  private reusable(text: string): number {
    const last = this.tokens.findLastIndex((token) => token.type !== 'space')
    if (last < 1) return 0
    const held = this.starts[last]!
    if (text.length < held || !text.startsWith(this.text.slice(0, held))) {
      return 0
    }
    for (let at = last - 1; at > 0; at--) {
      if (
        this.tokens[at]!.type !== 'space' &&
        afterBlankLine(this.text, this.starts[at]!)
      ) {
        return at
      }
    }
    return 0
  }
}

// Sized for a long thread, whose rows re-parse as they scroll back on screen once they fall out.
const finishedMarkdown = memoByText((text) => parseMarkdown(text, false), 3000)

/** `parseReply` for text already without its tag blocks, such as a reply's prose as it types. */
export function parseProse(
  text: string,
  { streaming }: ParseOptions,
): ReplySegment[] {
  return streaming ? parseMarkdown(text, true) : finishedMarkdown(text)
}

/** A reply's prose, and the tag blocks taken out of it, in the order they were found. */
function split(
  text: string,
  streaming: boolean,
): { prose: string; tagged: ReplySegment[] } {
  let prose = text
  const tagged: ReplySegment[] = []
  for (const def of BLOCKS) {
    if (!('tag' in def.match)) continue
    const found = findTagBlock(prose, def.match.tag, streaming)
    if (!found) continue
    if (found.kind === 'unfinished') {
      prose = prose.slice(0, found.start).trimEnd()
      continue
    }
    if (!('hidden' in def)) {
      const data = def.parse(found.body)
      if (data === null) continue
      tagged.push({
        kind: 'tagBlock',
        raw: prose.slice(found.start, found.end),
        block: { kind: def.kind, data } as ReplyBlock,
      })
    }
    prose = (prose.slice(0, found.start) + prose.slice(found.end)).trimEnd()
  }
  return { prose, tagged }
}

function parse(text: string, streaming: boolean): ReplySegment[] {
  const { prose, tagged } = split(text, streaming)
  return [...parseMarkdown(prose, streaming), ...tagged]
}

const finishedReplies = memoByText((text) => parse(text, false), 3000)
const streamingReplies = memoByText((text) => parse(text, true), 20)

/**
 * A reply split into what it renders as: prose, block components, local media, and the tag
 * blocks the agent appended (hidden ones, like an older Reviewer's findings, left out).
 */
export function parseReply(
  text: string,
  { streaming }: ParseOptions,
): ReplySegment[] {
  return streaming ? streamingReplies(text) : finishedReplies(text)
}

/**
 * What a reply row needs without lexing the markdown, which its prose does as it renders:
 * `prose` is `replyProse` of the parsed reply, and `shows` whether it parses to anything.
 */
export function splitReply(
  text: string,
  { streaming }: ParseOptions,
): { prose: string; tagged: ReplySegment[]; shows: boolean } {
  const { prose, tagged } = split(text, streaming)
  return {
    prose: normalise(prose).trim(),
    tagged,
    shows: prose !== '' || tagged.length > 0,
  }
}

/** The reply's markdown without its tag blocks: what types out, and what Copy copies. */
export function replyProse(segments: ReplySegment[]): string {
  return segments
    .filter((segment) => segment.kind !== 'tagBlock')
    .map((segment) => segment.raw)
    .join('')
    .trim()
}

/** What a reader can see of a reply, for ⌘F: its prose and the text of its tag blocks. */
export function replySearchText(segments: ReplySegment[]): string {
  return segments
    .map((segment) => {
      if (segment.kind !== 'tagBlock') return segment.raw
      const def = BLOCKS.find((entry) => entry.kind === segment.block.kind)
      return def && 'text' in def && def.text
        ? (def.text as (data: unknown) => string)(segment.block.data)
        : ''
    })
    .join('\n')
}
