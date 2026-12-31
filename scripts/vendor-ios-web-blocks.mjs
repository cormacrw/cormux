#!/usr/bin/env node
// Copies mermaid and KaTeX from node_modules into the iPhone app, which draws a reply's
// diagrams and math with them (ios/Cormux/WebBlocks). The iOS release job doesn't install
// node_modules, so the copies are checked in. Run it after bumping either package:
//
//   node scripts/vendor-ios-web-blocks.mjs
//
// Xcode copies the folder's files flat into the app bundle, so KaTeX's stylesheet is rewritten
// to name its fonts without the `fonts/` folder, and to only the woff2 ones WebKit reads.

import {
  copyFileSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  writeFileSync,
} from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')
const modules = join(root, 'node_modules')
const out = join(root, 'ios', 'Cormux', 'WebBlocks', 'Vendor')
mkdirSync(out, { recursive: true })

function version(name) {
  return JSON.parse(readFileSync(join(modules, name, 'package.json'), 'utf8'))
    .version
}

copyFileSync(
  join(modules, 'mermaid/dist/mermaid.min.js'),
  join(out, 'mermaid.min.js'),
)
copyFileSync(
  join(modules, 'katex/dist/katex.min.js'),
  join(out, 'katex.min.js'),
)

const css = readFileSync(
  join(modules, 'katex/dist/katex.min.css'),
  'utf8',
).replace(
  /src:url\(fonts\/([^)]+\.woff2)\) format\("woff2"\)(?:,url\([^)]*\) format\("[^"]*"\))*/g,
  'src:url($1) format("woff2")',
)
if (css.includes('fonts/'))
  throw new Error('katex.min.css names a font this script did not rewrite')
writeFileSync(join(out, 'katex.min.css'), css)

const fonts = join(modules, 'katex/dist/fonts')
for (const font of readdirSync(fonts).filter((name) =>
  name.endsWith('.woff2'),
)) {
  copyFileSync(join(fonts, font), join(out, font))
}

// Both are MIT; the bundle is flat, so each keeps its own name.
copyFileSync(join(modules, 'mermaid/LICENSE'), join(out, 'mermaid-LICENSE.txt'))
copyFileSync(join(modules, 'katex/LICENSE'), join(out, 'katex-LICENSE.txt'))
writeFileSync(
  join(out, 'VERSIONS.txt'),
  `mermaid ${version('mermaid')}\nkatex ${version('katex')}\n`,
)
console.log(
  `Copied mermaid ${version('mermaid')} and katex ${version('katex')} to ${out}`,
)
