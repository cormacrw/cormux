import { defineBlock, fence } from '../block'

/** HTML, CSS and JavaScript the agent wants run in the thread, not read as code. */
export const htmlPreviewBlock = defineBlock({
  kind: 'htmlPreview',
  match: fence('html-preview'),
  parse: (code) => (code.trim() ? code : null),
})

/** The key a preview posts its content height to the thread under. */
export const PREVIEW_HEIGHT = 'cormuxPreviewHeight'

// A sandboxed frame can't be measured from outside, so the document reports its own height.
// The root element's box, not scrollHeight, which never goes below the frame's height. A hidden
// frame has no layout and measures 0, which isn't its height.
const REPORTER = `<script>(()=>{const send=()=>{const h=Math.ceil(document.documentElement.getBoundingClientRect().height);if(h)parent.postMessage({${PREVIEW_HEIGHT}:h},'*')};new ResizeObserver(send).observe(document.documentElement);addEventListener('load',send);send()})()</script>`

/** The thread's text style, so a fragment reads as part of the reply. */
export type PreviewTheme = {
  dark: boolean
  font: string
  size: string
  color: string
}

export type PreviewDocument = {
  html: string
  /** A fragment: it sits on the thread itself, in the reply's type and colours. */
  fragment: boolean
}

/** How far a fragment's page reaches past the text column, so shadows and rings aren't cut. */
export const FRAGMENT_BLEED = 8

// Attribute-safe, for values read from computed styles.
const css = (value: string) => value.replace(/[<>"]/g, '')

/**
 * The document a preview's frame loads. A fragment gets a transparent page around it in the
 * reply's type; a whole document is the author's, and is shown as a browser would, on white.
 */
export function previewDocument(
  code: string,
  theme: PreviewTheme,
): PreviewDocument {
  if (/<!doctype|<html[\s>]/i.test(code)) {
    return { html: code + REPORTER, fragment: false }
  }
  const style = `html{background:transparent}body{margin:${FRAGMENT_BLEED}px;font-family:${css(theme.font)};font-size:${css(theme.size)};line-height:1.6;color:${css(theme.color)}}`
  return {
    html: `<!doctype html><html><head><meta charset="utf-8"><meta name="color-scheme" content="${theme.dark ? 'dark' : 'light'}"><style>${style}</style></head><body>${code}${REPORTER}</body></html>`,
    fragment: true,
  }
}
