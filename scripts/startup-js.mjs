#!/usr/bin/env node
// What the first screen downloads and parses: the entry chunk, the `main.ts` chunk that boot.ts
// imports, and everything those import statically. Lazy views and dialogs aren't counted.
//
//   pnpm build --manifest && node scripts/startup-js.mjs [--list]
import { readFileSync } from 'node:fs'
import { gzipSync } from 'node:zlib'
import { join } from 'node:path'

const dist =
  process.argv.find((arg, i) => i > 1 && !arg.startsWith('--')) ?? 'dist'
const list = process.argv.includes('--list')
const manifest = JSON.parse(
  readFileSync(join(dist, '.vite', 'manifest.json'), 'utf8'),
)

const seen = new Set()
function walk(key) {
  if (seen.has(key)) return
  seen.add(key)
  for (const next of manifest[key].imports ?? []) walk(next)
}
const entry = manifest['index.html']
walk('index.html')
// boot.ts awaits main.ts before anything draws; its dev-only harness import is gone in a build.
for (const key of entry.dynamicImports ?? []) {
  if (key.endsWith('src/main.ts')) walk(key)
}

const rows = []
for (const key of seen) {
  const chunk = manifest[key]
  for (const file of [chunk.file, ...(chunk.css ?? [])]) {
    const bytes = readFileSync(join(dist, file))
    rows.push({ file, raw: bytes.length, gzip: gzipSync(bytes).length })
  }
}
const js = rows.filter((row) => row.file.endsWith('.js'))
const css = rows.filter((row) => row.file.endsWith('.css'))
const sum = (items, field) =>
  items.reduce((total, row) => total + row[field], 0)
const kb = (bytes) => `${(bytes / 1024).toFixed(1)} kB`

if (list) {
  for (const row of rows.sort((a, b) => b.raw - a.raw)) {
    console.log(
      `${kb(row.raw).padStart(10)} ${kb(row.gzip).padStart(10)}  ${row.file}`,
    )
  }
}
console.log(
  `startup JS: ${js.length} files, ${kb(sum(js, 'raw'))} (${kb(sum(js, 'gzip'))} gzip)`,
)
console.log(
  `startup CSS: ${css.length} files, ${kb(sum(css, 'raw'))} (${kb(sum(css, 'gzip'))} gzip)`,
)
