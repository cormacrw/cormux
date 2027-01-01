import { convertFileSrc } from '@tauri-apps/api/core'
import { commands, type ThreadMedia } from '$lib/ipc'
import type { MediaKind } from '$lib/ipc/bindings'

export type ResolvedMedia = {
  kind: MediaKind
  name: string
  /** A loadable URL, through the asset protocol. */
  url: string
  /** An image's size in pixels, when the core could read it. */
  width?: number
  height?: number
}

const resolvedCache = new Map<string, Promise<ResolvedMedia | null>>()
// What has already landed, read without waiting: a row the virtual list brings back on screen
// draws its media at full size in its first frame, instead of a placeholder that then grows.
const landed = new Map<string, ResolvedMedia>()

// The same path in two replies can be two versions of the file, so the reply's time is part
// of the key.
function keyOf(
  source: string,
  workdir: string | undefined,
  asOfMs: number | undefined,
) {
  return `${workdir ?? ''}\0${source}\0${asOfMs ?? ''}`
}

function toResolved(media: ThreadMedia): ResolvedMedia {
  return {
    kind: media.kind,
    name: media.name,
    url: convertFileSrc(media.path),
    ...(media.width && media.height
      ? { width: media.width, height: media.height }
      : {}),
  }
}

/** The media already resolved for this reference, or undefined until it has been. */
export function resolvedMediaNow(
  source: string,
  workdir: string | undefined,
  asOfMs?: number,
): ResolvedMedia | undefined {
  return landed.get(keyOf(source, workdir, asOfMs))
}

/**
 * Asks the core to copy the referenced file into its media folder and say how
 * to show it, as it was when the reply was written (`asOfMs`): an overwritten
 * screenshot still shows its old version in the reply that showed it. A file it
 * found is cached per source, workdir and reply time, so re-renders and
 * re-opens of a thread resolve it once. A null result means it isn't showable media
 * (yet: it's asked again next time), and a failure is logged rather than kept.
 */
export function resolveLocalMedia(
  source: string,
  workdir: string | undefined,
  asOfMs?: number,
): Promise<ResolvedMedia | null> {
  const key = keyOf(source, workdir, asOfMs)
  const cached = resolvedCache.get(key)
  if (cached) return cached
  const forget = () => {
    if (resolvedCache.get(key) === pending) resolvedCache.delete(key)
  }
  const pending = commands
    .resolveThreadMedia(source, workdir ?? null, asOfMs ?? null)
    .then((result) => {
      if (result.status === 'error') {
        console.warn(`could not resolve media ${source}`, result.error)
        return null
      }
      return result.data ? toResolved(result.data) : null
    })
    .catch((error: unknown) => {
      console.warn(`could not resolve media ${source}`, error)
      return null
    })
    .then((resolved) => {
      if (resolved) landed.set(key, resolved)
      else forget()
      return resolved
    })
  resolvedCache.set(key, pending)
  return pending
}
