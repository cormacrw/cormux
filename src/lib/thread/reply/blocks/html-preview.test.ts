import { describe, expect, it } from 'vitest'
import { parseReply } from '../parse'
import { PREVIEW_HEIGHT, previewDocument } from './html-preview'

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

  it('wraps a fragment in a page that follows the theme', () => {
    const { html, fragment } = previewDocument('<button>Go</button>', true)
    expect(fragment).toBe(true)
    expect(html).toMatch(/^<!doctype html>/)
    expect(html).toContain('content="dark"')
    expect(html).toContain('<button>Go</button>')
    expect(html).toContain(PREVIEW_HEIGHT)
  })

  it('leaves a whole document as written, on a light backdrop', () => {
    const page = '<!DOCTYPE html>\n<html><body>hi</body></html>'
    const { html, fragment } = previewDocument(page, true)
    expect(fragment).toBe(false)
    expect(html.startsWith(page)).toBe(true)
    expect(html).toContain(PREVIEW_HEIGHT)
  })
})
