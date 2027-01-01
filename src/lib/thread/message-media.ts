import { ATTACHED_LINE_PREFIX, type MessageMedia } from '$lib/ipc/bindings'

/**
 * A sent message's text as its bubble shows it beside the thumbnails: the core names every
 * attachment on its last line, and the ones drawn as thumbnails come off it. Files that aren't
 * media stay named; a line left naming nothing goes.
 */
export function textBesideMedia(text: string, media: MessageMedia[]): string {
  if (!media.length) return text
  const at = text.lastIndexOf(ATTACHED_LINE_PREFIX)
  if (at < 0 || (at > 0 && text[at - 1] !== '\n')) return text
  const line = text.slice(at + ATTACHED_LINE_PREFIX.length)
  if (line.includes('\n')) return text
  const shown = new Set(media.map((item) => item.name))
  // The core joins names with ", ", so a name holding one can't be told apart: leave the line.
  const names = line.split(', ')
  const left = names.filter((name) => !shown.has(name))
  if (left.length === names.length) return text
  const before = text.slice(0, at).trimEnd()
  if (!left.length) return before
  const rest = `${ATTACHED_LINE_PREFIX}${left.join(', ')}`
  return before ? `${before}\n\n${rest}` : rest
}
