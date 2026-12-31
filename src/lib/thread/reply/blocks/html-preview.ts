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

export type PreviewDocument = {
  html: string
  /** A fragment: it sits on the thread's card, in the app's theme. */
  fragment: boolean
}

/**
 * The document a preview's frame loads. A fragment gets a page around it that follows the
 * app's theme; a whole document is the author's, and is shown as a browser would, on white.
 */
export function previewDocument(code: string, dark: boolean): PreviewDocument {
  if (/<!doctype|<html[\s>]/i.test(code)) {
    return { html: code + REPORTER, fragment: false }
  }
  return {
    html: `<!doctype html><html><head><meta charset="utf-8"><meta name="color-scheme" content="${dark ? 'dark' : 'light'}"><style>body{margin:16px;font-family:system-ui,sans-serif}</style></head><body>${code}${REPORTER}</body></html>`,
    fragment: true,
  }
}
