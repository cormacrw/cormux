// Appearance's values, in one place for the app (appearance.svelte.ts) and the pre-paint
// script in index.html, which gets `bootAppearance()` injected at build time (vite.config.ts).
// Plain data with no imports, so the Vite config can load it.

/** Where each choice is kept in localStorage. */
export const APPEARANCE_KEYS = {
  accent: 'cormux-accent',
  /** Where the colour theme was kept before accents; read once to carry it over. */
  legacyTheme: 'cormux-theme',
  uiFontSize: 'cormux-ui-font-size',
  codeFontSize: 'cormux-code-font-size',
  codeFont: 'cormux-code-font',
} as const

/**
 * Accent colours. The window, the glass and the text stay neutral grey whatever the accent;
 * it colours the primary buttons, selected states, links and the aurora behind the glass.
 * Focus rings, destructive red, warning amber and success green never take it (app.css),
 * which is also why there's no red or amber swatch to be mistaken for them.
 *
 * Each swatch is tuned by hand rather than derived from its hue: the primary for light and
 * dark, the text on it, the ink for accent-coloured text in dark mode, and the three hues
 * the aurora drifts through, with `vivid` scaling their chroma.
 *
 * Every pair must pass WCAG AA (4.5:1): the fill against the text on it, and the ink (in
 * light mode, the fill itself) against the window and a card. In dark mode one colour can't
 * do both, since white text needs a dark fill and accent text needs a light one, so the
 * fills are dark enough for white text and `inkDark` is the lighter tone for links, file
 * references and accent icons. Graphite keeps a light fill with dark text instead.
 * appearance-tokens.test.ts checks the ratios.
 */
export const ACCENTS = [
  {
    id: 'blue',
    label: 'Blue',
    light: ['oklch(0.54 0.19 257)', 'oklch(0.985 0 0)'],
    dark: ['oklch(0.52 0.17 257)', 'oklch(0.985 0 0)'],
    inkDark: 'oklch(0.7 0.15 257)',
    aurora: [257, 305, 205],
    vivid: 1,
  },
  {
    id: 'violet',
    label: 'Violet',
    light: ['oklch(0.52 0.2 292)', 'oklch(0.985 0 0)'],
    dark: ['oklch(0.53 0.18 292)', 'oklch(0.985 0 0)'],
    inkDark: 'oklch(0.72 0.15 292)',
    aurora: [292, 340, 250],
    vivid: 1,
  },
  {
    id: 'pink',
    label: 'Pink',
    light: ['oklch(0.56 0.2 345)', 'oklch(0.985 0 0)'],
    dark: ['oklch(0.54 0.18 350)', 'oklch(0.985 0 0)'],
    inkDark: 'oklch(0.74 0.15 350)',
    aurora: [345, 15, 295],
    vivid: 1,
  },
  {
    id: 'orange',
    label: 'Orange',
    light: ['oklch(0.54 0.14 50)', 'oklch(0.985 0 0)'],
    dark: ['oklch(0.53 0.13 50)', 'oklch(0.985 0 0)'],
    inkDark: 'oklch(0.76 0.15 60)',
    aurora: [55, 80, 330],
    vivid: 0.9,
  },
  {
    id: 'green',
    label: 'Green',
    light: ['oklch(0.52 0.13 160)', 'oklch(0.985 0 0)'],
    dark: ['oklch(0.5 0.11 160)', 'oklch(0.985 0 0)'],
    inkDark: 'oklch(0.74 0.15 160)',
    aurora: [160, 200, 255],
    vivid: 0.8,
  },
  {
    id: 'teal',
    label: 'Teal',
    light: ['oklch(0.53 0.1 205)', 'oklch(0.985 0 0)'],
    dark: ['oklch(0.51 0.085 200)', 'oklch(0.985 0 0)'],
    inkDark: 'oklch(0.74 0.12 200)',
    aurora: [200, 160, 250],
    vivid: 0.9,
  },
  {
    id: 'graphite',
    label: 'Graphite',
    light: ['oklch(0.32 0.01 265)', 'oklch(0.985 0 0)'],
    dark: ['oklch(0.9 0.005 265)', 'oklch(0.2 0.01 265)'],
    inkDark: 'oklch(0.9 0.005 265)',
    aurora: [255, 285, 215],
    vivid: 0.25,
  },
] as const

export type AccentId = (typeof ACCENTS)[number]['id']

export const DEFAULT_ACCENT: AccentId = 'blue'

/** The colour themes accents replaced, and the accent each one carries over to. */
export const LEGACY_THEMES: Record<string, AccentId> = {
  neutral: 'graphite',
  blue: 'blue',
  violet: 'violet',
  pink: 'pink',
  red: 'orange',
  orange: 'orange',
  green: 'green',
  teal: 'teal',
}

/** The CSS custom properties an accent sets on <html>; app.css and Backdrop.svelte read them. */
export function accentVars(id: string | null): Record<string, string> {
  const accent =
    ACCENTS.find((row) => row.id === id) ??
    ACCENTS.find((row) => row.id === DEFAULT_ACCENT)!
  return {
    '--brand-light': accent.light[0],
    '--brand-on-light': accent.light[1],
    '--brand-dark': accent.dark[0],
    '--brand-on-dark': accent.dark[1],
    '--brand-ink-dark': accent.inkDark,
    '--aurora-h1': String(accent.aurora[0]),
    '--aurora-h2': String(accent.aurora[1]),
    '--aurora-h3': String(accent.aurora[2]),
    '--aurora-vivid': String(accent.vivid),
  }
}

export const UI_FONT_SIZES = [14, 15, 16, 17, 18] as const
export const CODE_FONT_SIZES = [11, 12, 13, 14, 15, 16] as const

export const CODE_FONTS = [
  {
    id: 'jetbrains',
    label: 'JetBrains Mono',
    stack:
      "'JetBrains Mono Variable', ui-monospace, 'SF Mono', Menlo, monospace",
  },
  {
    id: 'system',
    label: 'System',
    stack: "ui-monospace, 'SF Mono', Menlo, monospace",
  },
  {
    id: 'geist',
    label: 'Geist Mono',
    stack: "'Geist Mono Variable', ui-monospace, 'SF Mono', Menlo, monospace",
  },
] as const

export type CodeFontId = (typeof CODE_FONTS)[number]['id']

export const DEFAULT_UI_FONT_SIZE = 16
export const DEFAULT_CODE_FONT_SIZE = 12
export const DEFAULT_CODE_FONT: CodeFontId = 'jetbrains'

export function codeFontStack(id: string | null) {
  return CODE_FONTS.find((font) => font.id === id)?.stack
}

/** What index.html's script needs to apply the saved choices before app.css loads. */
export function bootAppearance() {
  return {
    keys: APPEARANCE_KEYS,
    defaultAccent: DEFAULT_ACCENT,
    legacyThemes: LEGACY_THEMES,
    /** Each accent's custom properties, as `accentVars` gives them. */
    accents: Object.fromEntries(
      ACCENTS.map((accent) => [accent.id, accentVars(accent.id)]),
    ),
    uiFontSizes: UI_FONT_SIZES,
    codeFontSizes: CODE_FONT_SIZES,
    codeFonts: Object.fromEntries(
      CODE_FONTS.map((font) => [font.id, font.stack]),
    ),
  }
}
