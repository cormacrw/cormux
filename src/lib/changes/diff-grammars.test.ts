import hljs from 'highlight.js/lib/core'
import type { LanguageFn } from 'highlight.js'
import { describe, expect, it } from 'vitest'
import { diffGrammars } from './diff-grammars'
import { langByExt, languageForPath } from './diff-view-data'

// lowlight 3's `common` set, which the diff viewer registered before. lowlight highlights with
// highlight.js, so the same HTML from highlight.js means the same tree from lowlight.
const COMMON =
  'arduino bash c cpp csharp css diff go graphql ini java javascript json kotlin less lua makefile markdown objectivec perl php php-template plaintext python python-repl r ruby rust scss shell sql swift typescript vbnet wasm xml yaml'

async function instance(names: string[]) {
  const languages = hljs.newInstance()
  for (const name of names) {
    const grammar = (await import(
      /* @vite-ignore */ `highlight.js/lib/languages/${name}`
    )) as { default: LanguageFn }
    languages.registerLanguage(name, grammar.default)
  }
  return languages
}

// A sample per language, and the ones that reach into another grammar.
const SAMPLES: Record<string, string> = {
  'a.ts': `import { x } from './x'\ntype A<T> = { a: T }\nconst q = gql\`query { user(id: 1) { name } }\`\nconst h = html\`<b>\${x}</b>\`\nexport async function f(a: number): Promise<A<number>> { return { a } }\n`,
  'a.jsx': `const css = css\`color: red;\`\nexport default () => <div className="a">{1 + 2}</div>\n// comment`,
  'a.svelte': `<script lang="ts">\n  let { a }: { a: number } = $props()\n</script>\n<style>\n  .a { color: red; }\n</style>\n<div class="a">{a}</div>\n<!-- c -->`,
  'a.html': `<!doctype html><html><head><script>var a = 1;</script><style>p{margin:0}</style></head><body onload="go()">&amp;</body></html>`,
  'a.rs': `#[derive(Debug)]\npub struct A<'a> { b: &'a str }\nfn main() { let x = r#"raw"#; println!("{x:?}"); }\n`,
  'a.py': `@dataclass\nclass A:\n    """doc"""\n    def f(self, x: int = 1) -> str:\n        return f"{x!r}"\n`,
  'a.go': `package main\nimport "fmt"\nfunc main() { ch := make(chan int); go func() { ch <- 1 }(); fmt.Println(<-ch) }\n`,
  'a.json': `{"a": [1, 2.5, true, null], "b": {"c": "d"}}`,
  'a.md': `# Title\n\nSome *em* and **strong** and \`code\`.\n\n<div align="center">html</div>\n\n\`\`\`ts\nconst a = 1\n\`\`\`\n\n- [link](http://x)\n`,
  'a.css': `@media (max-width: 600px) { .a > b:hover::after { content: "x"; color: #fff !important; } }`,
  'a.yml': `a: 1\nb: [x, y]\nc: <%= ENV['HOME'] %>\nd: |\n  text\n# comment\n`,
  'Cargo.toml': `[package]\nname = "cormux"\nversion = "0.1.0"\n\n[dependencies]\nserde = { version = "1", features = ["derive"] }\n`,
  'a.sh': `#!/bin/bash\nfor f in "$@"; do echo "\${f%.*}" | grep -q x && exit 1; done\n`,
  'a.sql': `SELECT a, COUNT(*) FROM t WHERE b = 'x' GROUP BY a HAVING COUNT(*) > 1;`,
  README: `plain text, no grammar: fn main() { return 1 }`,
  'a.unknownext': `def f(): pass  # unmapped, so plain`,
}

describe('diffGrammars', () => {
  it('covers every language a diff can be highlighted as', () => {
    for (const language of [...Object.values(langByExt), 'plaintext']) {
      expect(diffGrammars).toHaveProperty(language)
    }
  })

  it("highlights each file as lowlight's common set did", async () => {
    const before = await instance(COMMON.split(' '))
    const after = hljs.newInstance()
    for (const [name, grammar] of Object.entries(diffGrammars)) {
      after.registerLanguage(name, grammar)
    }
    for (const [path, code] of Object.entries(SAMPLES)) {
      const language = languageForPath(path)
      expect(after.getLanguage(language), path).toBeDefined()
      expect(after.highlight(code, { language }).value, path).toBe(
        before.highlight(code, { language }).value,
      )
    }
  })
})
