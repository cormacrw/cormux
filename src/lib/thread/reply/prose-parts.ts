import type { GrowingBlock } from '$lib/markdown/render'
import { LruCache } from '$lib/memo'
import type { ReplySegment } from './parse'
import { replyMarkdown } from './render-markdown'

/** What a reply's prose draws: each markdown block's HTML, and the components between them. */
export type ProsePart =
  Exclude<ReplySegment, { kind: 'text' }> | { kind: 'html'; html: string }

// Sized for a long thread, whose rows draw again as they scroll back on screen.
const finishedHtml = new LruCache<string, string[]>(3000)

function blocksHtml(segment: Extract<ReplySegment, { kind: 'text' }>) {
  const known = finishedHtml.get(segment.raw)
  if (known) return known
  const html = segment.renderWhole
    ? [replyMarkdown.chat(segment.raw)]
    : segment.blocks.map((raw) => replyMarkdown.chat(raw))
  return finishedHtml.set(segment.raw, html)
}

/**
 * The parts, one `{@html}` per top-level block whether or not the text is still being written:
 * when a reply finishes, every part but the last is the same HTML at the same place, so its DOM
 * and the components after it stay as they are rather than drawing again. Only the newest
 * block of a reply being written renders on each frame, through `growing` if given; the ones
 * before it come from the cache.
 */
export function proseParts(
  segments: ReplySegment[],
  streaming: boolean,
  growing?: GrowingBlock,
): ProsePart[] {
  let grew = false
  const parts = segments.flatMap((segment, index): ProsePart[] => {
    if (segment.kind !== 'text') return [segment]
    if (!streaming) {
      return blocksHtml(segment).map((html) => ({ kind: 'html', html }))
    }
    const newest =
      index === segments.length - 1 ? segment.blocks.length - 1 : -1
    return segment.blocks.map((raw, at) => {
      if (at !== newest) return { kind: 'html', html: replyMarkdown.chat(raw) }
      if (!growing) return { kind: 'html', html: replyMarkdown.chat(raw, true) }
      grew = true
      return { kind: 'html', html: growing.render(raw) }
    })
  })
  // Finished, or overtaken by media: a fence it left unhighlighted won't draw again through
  // it, so it mustn't ask to be drawn again to settle.
  if (!grew) growing?.reset()
  return parts
}
