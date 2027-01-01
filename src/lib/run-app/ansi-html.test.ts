import { describe, expect, it } from 'vitest'
import Anser from 'anser'
import { ansiLineToHtml } from './ansi-html'

describe('ansiLineToHtml', () => {
  it('escapes markup in app output', () => {
    const html = ansiLineToHtml('GET /<img src=x onerror=alert(1)>')
    expect(html).not.toContain('<img')
    expect(html).toContain('&lt;img')
  })

  it('still colors ANSI sequences', () => {
    expect(ansiLineToHtml('\u001b[31mfail\u001b[0m')).toContain('<span')
  })
})

describe('ansiLineToHtml matches Anser on its own', () => {
  const anser = (line: string) => Anser.ansiToHtml(Anser.escapeForHtml(line))
  const lines = [
    '',
    'plain text',
    '  GET /api 200 <b>&"quoted"</b>',
    '[31m no escape byte, just the letters',
    '\u001b[31mred\u001b[0m then plain',
    '\u001b[1;32mbold green',
    'after an unclosed colour',
    '\u001b[38;5;208m256 colour\u001b[0m & <tag>',
    '\u001b[2K\rcleared line',
    'carriage\rreturn only',
    'unicode ✓ ─── 日本語',
  ]

  it.each(lines)('%j', (line) => {
    expect(ansiLineToHtml(line)).toBe(anser(line))
  })

  it("doesn't carry a colour from one line to the next", () => {
    ansiLineToHtml('\u001b[31mred, never reset')
    expect(ansiLineToHtml('\u001b[1mbold')).toBe(anser('\u001b[1mbold'))
  })
})
