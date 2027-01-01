/**
 * Per-machine look and feel. Kept in localStorage (like the light/dark mode, which
 * mode-watcher owns) so index.html can apply it before first paint; the values and keys
 * both read are in appearance-tokens.ts.
 */
import { readPref, writePref } from '$lib/primitives/local-pref'
import {
  ACCENTS,
  APPEARANCE_KEYS,
  CODE_FONT_SIZES,
  LEGACY_THEMES,
  accentVars,
  codeFontStack,
  DEFAULT_CODE_FONT,
  DEFAULT_CODE_FONT_SIZE,
  DEFAULT_ACCENT,
  DEFAULT_UI_FONT_SIZE,
  UI_FONT_SIZES,
  type AccentId,
  type CodeFontId,
} from './appearance-tokens'

const {
  accent: ACCENT_KEY,
  legacyTheme: LEGACY_THEME_KEY,
  uiFontSize: UI_FONT_KEY,
  codeFontSize: CODE_FONT_KEY,
  codeFont: CODE_FONT_FAMILY_KEY,
} = APPEARANCE_KEYS

function readSize(key: string, allowed: readonly number[], fallback: number) {
  const value = Number(readPref(key))
  return allowed.includes(value) ? value : fallback
}

function isAccent(id: string | null | undefined): id is AccentId {
  return ACCENTS.some((row) => row.id === id)
}

class AppearanceState {
  accent = $state<AccentId>(DEFAULT_ACCENT)
  uiFontSize = $state(DEFAULT_UI_FONT_SIZE)
  codeFontSize = $state(DEFAULT_CODE_FONT_SIZE)
  codeFont = $state<CodeFontId>(DEFAULT_CODE_FONT)

  constructor() {
    // Before accents there were colour themes: carry a saved one over, once.
    const accent =
      readPref(ACCENT_KEY) ?? LEGACY_THEMES[readPref(LEGACY_THEME_KEY) ?? '']
    if (isAccent(accent)) this.accent = accent
    this.uiFontSize = readSize(UI_FONT_KEY, UI_FONT_SIZES, DEFAULT_UI_FONT_SIZE)
    this.codeFontSize = readSize(
      CODE_FONT_KEY,
      CODE_FONT_SIZES,
      DEFAULT_CODE_FONT_SIZE,
    )
    const codeFont = readPref(CODE_FONT_FAMILY_KEY)
    if (codeFontStack(codeFont)) this.codeFont = codeFont as CodeFontId
    this.apply()
  }

  setAccent(next: AccentId) {
    if (!isAccent(next)) return
    this.accent = next
    writePref(ACCENT_KEY, next)
    writePref(LEGACY_THEME_KEY, null)
    this.apply()
  }

  setUiFontSize(next: number) {
    if (!UI_FONT_SIZES.includes(next as never)) return
    this.uiFontSize = next
    writePref(UI_FONT_KEY, String(next))
    this.apply()
  }

  setCodeFontSize(next: number) {
    if (!CODE_FONT_SIZES.includes(next as never)) return
    this.codeFontSize = next
    writePref(CODE_FONT_KEY, String(next))
    this.apply()
  }

  setCodeFont(next: CodeFontId) {
    if (!codeFontStack(next)) return
    this.codeFont = next
    writePref(CODE_FONT_FAMILY_KEY, next)
    this.apply()
  }

  private apply() {
    if (typeof document === 'undefined') return
    const root = document.documentElement
    for (const [name, value] of Object.entries(accentVars(this.accent))) {
      root.style.setProperty(name, value)
    }
    // Tailwind sizes are rem, so the root size scales text across the UI.
    root.style.fontSize =
      this.uiFontSize === DEFAULT_UI_FONT_SIZE ? '' : `${this.uiFontSize}px`
    root.style.setProperty('--code-font-size', `${this.codeFontSize}px`)
    const stack = codeFontStack(this.codeFont)
    if (stack) root.style.setProperty('--code-font-family', stack)
  }
}

export const appearance = new AppearanceState()
