import bash from 'highlight.js/lib/languages/bash'
import css from 'highlight.js/lib/languages/css'
import go from 'highlight.js/lib/languages/go'
import graphql from 'highlight.js/lib/languages/graphql'
import ini from 'highlight.js/lib/languages/ini'
import javascript from 'highlight.js/lib/languages/javascript'
import json from 'highlight.js/lib/languages/json'
import markdown from 'highlight.js/lib/languages/markdown'
import plaintext from 'highlight.js/lib/languages/plaintext'
import python from 'highlight.js/lib/languages/python'
import ruby from 'highlight.js/lib/languages/ruby'
import rust from 'highlight.js/lib/languages/rust'
import sql from 'highlight.js/lib/languages/sql'
import typescript from 'highlight.js/lib/languages/typescript'
import xml from 'highlight.js/lib/languages/xml'
import yaml from 'highlight.js/lib/languages/yaml'

/**
 * The grammars the diff viewer registers, in place of lowlight's 37 `common` ones (see
 * `vite.config.ts`): each language `diff-view-data` gives a file, plus the two the others embed
 * (GraphQL in a JS template, Ruby in YAML's ERB). A diff is only ever highlighted as one of these,
 * so the rest were dead weight in the bundle.
 */
export const diffGrammars = {
  bash,
  css,
  go,
  graphql,
  ini,
  javascript,
  json,
  markdown,
  plaintext,
  python,
  ruby,
  rust,
  sql,
  typescript,
  xml,
  yaml,
}
