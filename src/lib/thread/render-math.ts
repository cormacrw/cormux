import { LruCache } from '$lib/memo'

type Katex = (typeof import('katex'))['default']

let katex: Katex | null = null
let loading: Promise<Katex> | null = null
// Sized for a long thread's math, which draws again each time its row scrolls back on screen.
const typeset = new LruCache<string, string>(2000)

/** KaTeX with its fonts and styles, loaded the first time a reply has math. */
function loadKatex(): Promise<Katex> {
  loading ??= Promise.all([
    import('katex'),
    import('katex/dist/katex.min.css'),
  ]).then(
    ([module]) => (katex = module.default),
    (error: unknown) => {
      // A load that failed (a chunk that didn't arrive) is tried again by the next math.
      loading = null
      throw error
    },
  )
  return loading
}

/**
 * The math typeset, straight away, once KaTeX has loaded; null before. A row drawn again, as a
 * long thread's do when they scroll back on screen, then draws typeset at its final height,
 * rather than as TeX that changes height a moment later.
 */
export function mathNow(tex: string, display: boolean): string | null {
  const key = `${display ? 'block' : 'inline'}:${tex}`
  const known = typeset.get(key)
  if (known !== undefined) return known
  if (!katex) return null
  // `trust` stays off, so agent TeX can't produce links or raw HTML.
  const html = katex.renderToString(tex, {
    displayMode: display,
    throwOnError: false,
    trust: false,
  })
  return typeset.set(key, html)
}

/** The math typeset, loading KaTeX first if it hasn't yet. */
export async function renderMath(
  tex: string,
  display: boolean,
): Promise<string> {
  const now = mathNow(tex, display)
  if (now !== null) return now
  await loadKatex()
  return mathNow(tex, display)!
}
