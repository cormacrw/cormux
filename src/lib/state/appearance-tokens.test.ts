import { describe, expect, it } from 'vitest'
import { ACCENTS } from './appearance-tokens'
import swift from '../../../ios/Cormux/Support/Theme.swift?raw'

// WCAG 2 contrast for the oklch() values ACCENTS uses.

function linearRgb(css: string): [number, number, number] {
  const match = css.match(/^oklch\(([\d.]+) ([\d.]+) ([\d.]+)\)$/)
  if (!match) throw new Error(`not an oklch() colour: ${css}`)
  const [L, C, h] = match.slice(1, 4).map(Number) as [number, number, number]
  const a = C * Math.cos((h * Math.PI) / 180)
  const b = C * Math.sin((h * Math.PI) / 180)
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3
  const clamp = (x: number) => Math.min(1, Math.max(0, x))
  return [
    clamp(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s),
    clamp(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s),
    clamp(-0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s),
  ]
}

function contrast(x: string, y: string) {
  const luminance = (css: string) => {
    const [r, g, b] = linearRgb(css)
    return 0.2126 * r + 0.7152 * g + 0.0722 * b
  }
  const [a, b] = [luminance(x), luminance(y)]
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05)
}

// The surfaces accent text sits on (app.css), taken solid: the window and, in dark mode,
// a card, which is lighter than the window and so the harder case for light ink.
const LIGHT_WINDOW = 'oklch(0.975 0.003 265)'
const DARK_WINDOW = 'oklch(0.17 0.01 265)'
const DARK_CARD = 'oklch(0.25 0.012 265)'

const AA = 4.5

describe('accent contrast', () => {
  for (const accent of ACCENTS) {
    it(`${accent.id} passes WCAG AA in light and dark`, () => {
      const [lightFill, onLight] = accent.light
      const [darkFill, onDark] = accent.dark
      expect(contrast(lightFill, onLight)).toBeGreaterThanOrEqual(AA)
      expect(contrast(lightFill, LIGHT_WINDOW)).toBeGreaterThanOrEqual(AA)
      expect(contrast(darkFill, onDark)).toBeGreaterThanOrEqual(AA)
      expect(contrast(accent.inkDark, DARK_WINDOW)).toBeGreaterThanOrEqual(AA)
      expect(contrast(accent.inkDark, DARK_CARD)).toBeGreaterThanOrEqual(AA)
    })
  }
})

// The iPhone app keeps the same accents as sRGB hex (ios/Cormux/Support/Theme.swift).
function hex(css: string) {
  return linearRgb(css)
    .map((x) => (x <= 0.0031308 ? 12.92 * x : 1.055 * x ** (1 / 2.4) - 0.055))
    .map((x) =>
      Math.round(x * 255)
        .toString(16)
        .padStart(2, '0'),
    )
    .join('')
}

describe('iPhone accents', () => {
  const rows = new Map(
    [...swift.matchAll(/case \.(\w+): return Swatch\(([^)]*)\)/g)].map((m) => [
      m[1],
      Object.fromEntries(
        [...m[2]!.matchAll(/(\w+): 0x([0-9a-f]{6})/g)].map((f) => [f[1], f[2]]),
      ),
    ]),
  )

  it('has the same accents as the Mac', () => {
    expect([...rows.keys()]).toEqual(ACCENTS.map((accent) => accent.id))
  })

  for (const accent of ACCENTS) {
    it(`${accent.id} matches the Mac's colours`, () => {
      expect(rows.get(accent.id)).toEqual({
        light: hex(accent.light[0]),
        onLight: hex(accent.light[1]),
        dark: hex(accent.dark[0]),
        onDark: hex(accent.dark[1]),
        inkDark: hex(accent.inkDark),
      })
    })
  }
})
