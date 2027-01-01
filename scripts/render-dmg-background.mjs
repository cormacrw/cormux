// Renders src-tauri/dmg/background.html to the DMG installer window background.
//
//   node scripts/render-dmg-background.mjs
//
// Renders it at 1x and 2x and combines both into background.tiff, the file
// tauri.conf.json points at: Finder picks the 2x image from a multi-resolution TIFF on
// Retina screens, so the arrow stays sharp there.
// Uses Playwright's Chromium (already a dev dependency) and macOS's tiffutil, and the
// handwriting font (Bradley Hand) ships with macOS.

import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { chromium } from '@playwright/test'

const dir = join(
  dirname(fileURLToPath(import.meta.url)),
  '..',
  'src-tauri',
  'dmg',
)
const source = pathToFileURL(join(dir, 'background.html')).href

const work = mkdtempSync(join(tmpdir(), 'cormux-dmg-'))
const browser = await chromium.launch()
try {
  for (const [scale, name] of [
    [1, 'background.png'],
    [2, 'background@2x.png'],
  ]) {
    const page = await browser.newPage({
      viewport: { width: 660, height: 400 },
      deviceScaleFactor: scale,
    })
    await page.goto(source)
    await page.evaluate(() => document.fonts.ready)
    await page.screenshot({ path: join(work, name) })
    await page.close()
  }
} finally {
  await browser.close()
}

execFileSync('tiffutil', [
  '-cathidpicheck',
  join(work, 'background.png'),
  join(work, 'background@2x.png'),
  '-out',
  join(dir, 'background.tiff'),
])
rmSync(work, { recursive: true })
console.log(`Rendered ${join(dir, 'background.tiff')}`)
