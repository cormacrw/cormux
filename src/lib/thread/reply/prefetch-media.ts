import type { TimelineItem } from '../timeline-types'
import { splitMedia } from './media'
import { resolveLocalMedia } from './resolve-media'

// Replies already asked for, per worktree; an item is replaced, never changed, so a finished
// reply is scanned once.
const scanned = new Map<string, WeakSet<TimelineItem>>()

/**
 * Resolves the media in a thread's finished replies before they're drawn. A long thread draws
 * only the rows near the screen, and a row whose screenshot was still resolving drew short,
 * then grew by the screenshot's height as the reader scrolled up to it: the list corrected the
 * scroll by that much, a visible jump. Resolved ahead, the row draws at its full height at once.
 * `liveId` is the reply still being written, whose references may be half-typed.
 */
export function prefetchThreadMedia(
  items: readonly TimelineItem[],
  workdir: string | undefined,
  liveId: string | null,
  resolve: typeof resolveLocalMedia = resolveLocalMedia,
): void {
  const key = workdir ?? ''
  let seen = scanned.get(key)
  if (!seen) {
    seen = new WeakSet()
    scanned.set(key, seen)
  }
  for (const item of items) {
    if (item.kind !== 'reply' || item.id === liveId || seen.has(item)) continue
    seen.add(item)
    for (const part of splitMedia(item.text)) {
      if (typeof part !== 'string')
        void resolve(part.source, workdir, item.atMs || undefined)
    }
  }
}
