import { splitMedia } from './reply/media'
import type { TimelineItem, TimelineRow } from './timeline-types'

// Roughly what the thread column fits: text-sm across 42rem.
const CHARS_PER_LINE = 90
const LINE_PX = 22
const BLOCK_GAP_PX = 12
/** A screenshot or recording: as tall as the media box gets (max-h-96), its margins and caption. */
const MEDIA_PX = 420
/** The gaps every row has around it: its own padding and the list's spacing. */
const ROW_CHROME_PX = 16
const COLLAPSED_PX = 36

function textHeight(text: string): number {
  let lines = 0
  let blocks = 0
  for (const block of text.split(/\n\s*\n/)) {
    if (!block.trim()) continue
    blocks += 1
    for (const line of block.split('\n')) {
      lines += Math.max(1, Math.ceil(line.length / CHARS_PER_LINE))
    }
  }
  return lines * LINE_PX + Math.max(0, blocks - 1) * BLOCK_GAP_PX
}

/** The reply's prose and its media, measured apart: a screenshot's line of markdown isn't text. */
function replyHeight(text: string): number {
  let prose = ''
  let media = 0
  for (const part of splitMedia(text)) {
    if (typeof part === 'string') prose += part
    else media += 1
  }
  return textHeight(prose) + media * MEDIA_PX
}

function itemHeight(item: TimelineItem): number {
  switch (item.kind) {
    case 'user': {
      // The thumbnails wrap six to a row above the bubble, each 80px with a 6px gap.
      const tiles = item.media?.length ?? 0
      const media = tiles ? Math.ceil(tiles / 6) * 86 : 0
      // The bubble's padding around its text.
      return 36 + textHeight(item.text) + media
    }
    case 'reply':
      // The copy button sits under every reply.
      return 24 + replyHeight(item.text)
    case 'thought':
      return COLLAPSED_PX
    case 'toolRun':
      return item.steps.length >= 6 ? COLLAPSED_PX : item.steps.length * 28
    default:
      return 64
  }
}

const estimates = new WeakMap<TimelineItem, number>()

/**
 * How tall a row will probably draw, before it has been. A long thread's virtual list places
 * rows it hasn't drawn by this, then corrects the scroll by the difference when each one
 * draws; guessing one size for every row made those corrections jump by hundreds of pixels
 * under a reader scrolling up through screenshots.
 */
export function estimateRowHeight(row: TimelineRow | undefined): number {
  if (!row) return 96
  if (row.kind === 'speaker') return 32
  let height = estimates.get(row.item)
  if (height === undefined) {
    height = ROW_CHROME_PX + itemHeight(row.item)
    estimates.set(row.item, height)
  }
  return height
}
