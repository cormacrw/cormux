import { describe, expect, it } from 'vitest'
import { parseReply } from '../parse'
import { PREVIEW_HEIGHT, previewDocument } from './html-preview'

const theme = {
  dark: true,
  font: 'Inter, sans-serif',
  size: '14px',
  color: 'rgb(1, 2, 3)',
}

const fenced = (lang: string, code: string) => `\`\`\`${lang}\n${code}\n\`\`\``

describe('html-preview block', () => {
  it('is its own fence: plain html stays code', () => {
    const kinds = (text: string) =>
      parseReply(text, { streaming: false }).map((segment) => segment.kind)
    expect(kinds(fenced('html-preview', '<b>hi</b>'))).toEqual(['block'])
    expect(kinds(fenced('html', '<b>hi</b>'))).toEqual(['text'])
    expect(kinds(fenced('html-preview', ' '))).toEqual(['text'])
  })

  it('waits for the fence to close while the reply is written', () => {
    const [segment] = parseReply('```html-preview\n<b>hi', { streaming: true })
    expect(segment?.kind).toBe('text')
  })

  it('wraps a fragment in a transparent page in the reply’s type', () => {
    const { html, fragment } = previewDocument('<button>Go</button>', theme)
    expect(fragment).toBe(true)
    expect(html).toMatch(/^<!doctype html>/)
    expect(html).toContain('content="dark"')
    expect(html).toContain('<button>Go</button>')
    expect(html).toContain('background:transparent')
    expect(html).toContain('font-family:Inter, sans-serif')
    expect(html).toContain('color:rgb(1, 2, 3)')
    expect(html).toContain(PREVIEW_HEIGHT)
  })

  it('leaves a whole document as written, on a light backdrop', () => {
    const page = '<!DOCTYPE html>\n<html><body>hi</body></html>'
    const { html, fragment } = previewDocument(page, theme)
    expect(fragment).toBe(false)
    expect(html.startsWith(page)).toBe(true)
    expect(html).toContain(PREVIEW_HEIGHT)
  })
})

it('keeps style values from closing the tag they sit in', () => {
  const { html } = previewDocument('x', {
    ...theme,
    font: '</style><script>alert(1)</script>',
  })
  expect(html).not.toContain('<script>alert')
})
