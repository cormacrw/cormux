import { expect, test, type Page } from '@playwright/test'

// A reply or thought as it's written: see AGENTS.md on keeping the thread view still.

const say = (role: 'agent' | 'thought', text: string) => ({
  type: 'messageChunk',
  role,
  text,
})

async function openLead(page: Page) {
  await page.goto('/')
  await page.getByRole('button', { name: /^OAuth login,/ }).click()
  await expect(page.locator('#composer-input')).toBeVisible()
}

const agent = (page: Page, events: object[], status?: 'running' | 'idle') =>
  page.evaluate(
    ([events, status]) => {
      const harness = window.__HARNESS__!
      if (status === 'running') harness.setThreadStatus('th-lead', status)
      harness.agentEvents(events as object[])
      if (status === 'idle') harness.setThreadStatus('th-lead', status)
    },
    [events, status] as const,
  )

/** How many times each named function ran while `during` did. */
async function callCounts(
  page: Page,
  names: string[],
  during: () => Promise<void>,
): Promise<Record<string, number>> {
  const cdp = await page.context().newCDPSession(page)
  await cdp.send('Profiler.enable')
  await cdp.send('Profiler.startPreciseCoverage', {
    callCount: true,
    detailed: true,
  })
  await during()
  const { result } = await cdp.send('Profiler.takePreciseCoverage')
  await cdp.send('Profiler.stopPreciseCoverage')
  const counts = Object.fromEntries(names.map((name) => [name, 0]))
  for (const script of result) {
    for (const fn of script.functions) {
      if (fn.functionName in counts) {
        counts[fn.functionName]! += fn.ranges[0]?.count ?? 0
      }
    }
  }
  return counts
}

test('a reply that finishes keeps the blocks it already drew', async ({
  page,
}) => {
  await openLead(page)
  const json = JSON.stringify(
    {
      checks: ['lint', 'types', 'tests', 'e2e'],
      passed: { unit: 402, e2e: 88, rust: 310 },
    },
    null,
    2,
  )
  await agent(
    page,
    [
      say(
        'agent',
        `First paragraph.\n\nSecond paragraph.\n\n\`\`\`json\n${json}\n\`\`\`\n\nAfter the data.\n\nStill writing`,
      ),
    ],
    'running',
  )
  const timeline = page.locator('#timeline')
  await expect(timeline.getByText('Still writing')).toBeVisible()
  await expect(timeline.locator('.reply-block')).toHaveCount(1)
  // Once it's typed out, tag what it drew.
  await page.waitForTimeout(500)
  await page.evaluate(() => {
    const reply = document.querySelector('#timeline .agent-markdown')!
    Object.assign(window, {
      drawn: [
        reply.querySelector('p'),
        reply.querySelector('.reply-block'),
        ...reply.querySelectorAll('p'),
      ],
    })
  })
  await agent(
    page,
    [{ type: 'turnEnd', stop_reason: 'end_turn', error: null }],
    'idle',
  )
  await expect(timeline.locator('.type-cursor')).toHaveCount(0)
  await page.waitForTimeout(200)
  const kept = await page.evaluate(() =>
    (window as unknown as { drawn: Element[] }).drawn.map((element) =>
      document.contains(element),
    ),
  )
  // The paragraphs and the data block are the same nodes, not drawn again.
  expect(kept).toEqual(kept.map(() => true))
})

test('a thought being written is enhanced once it’s done, not on every chunk', async ({
  page,
}) => {
  await openLead(page)
  await agent(
    page,
    [say('thought', 'Looking at src/lib/auth.ts first.')],
    'running',
  )
  await page.getByText('Thinking…').click()
  const counts = await callCounts(page, ['enhanceMarkdown'], async () => {
    for (let chunk = 0; chunk < 20; chunk++) {
      await agent(page, [say('thought', ` Then step ${chunk}.`)])
      await page.waitForTimeout(30)
    }
    await expect(page.getByText('Then step 19.')).toBeVisible()
    await agent(page, [say('agent', 'Here is the answer.')])
    await expect(page.getByText('Here is the answer.')).toBeVisible()
    await page.waitForTimeout(200)
  })
  // Once, as it finishes (the answer after it ends it); it ran on all 20 chunks before.
  expect(counts.enhanceMarkdown).toBeLessThanOrEqual(2)
})

test('finished prose renders the same block by block as all at once', async ({
  page,
}) => {
  await openLead(page)
  const mismatches = await page.evaluate(async () => {
    const { parseProse } = (await import(
      '/src/lib/thread/reply/parse.ts' as string
    )) as typeof import('../src/lib/thread/reply/parse')
    const { proseParts } = (await import(
      '/src/lib/thread/reply/prose-parts.ts' as string
    )) as typeof import('../src/lib/thread/reply/prose-parts')
    const { replyMarkdown } = (await import(
      '/src/lib/thread/reply/render-markdown.ts' as string
    )) as typeof import('../src/lib/thread/reply/render-markdown')
    const lines = [
      'Some text with **bold** and `code`',
      'A [link](https://example.com) and a path src/lib/a.ts:12',
      '# Heading',
      '- item',
      '  - nested',
      '1. one',
      '3. three',
      '> quote',
      '> [!NOTE]',
      '> **Warning:** careful',
      '```ts',
      'const a: number = 1',
      '```',
      '```',
      '    indented code',
      '',
      '',
      '| a | b |',
      '|:---|---:|',
      '| 1 | 2 |',
      '---',
      '===',
      '![Shot](/tmp/shot.png)',
      '![remote](https://example.com/a.png)',
      'Line one\nline two',
    ]
    let state = 7
    const next = () => {
      state = (state * 1664525 + 1013904223) >>> 0
      return state / 2 ** 32
    }
    const found: string[] = []
    for (let doc = 0; doc < 400; doc++) {
      const text = Array.from(
        { length: 1 + Math.floor(next() * 30) },
        () => lines[Math.floor(next() * lines.length)],
      ).join('\n')
      for (const segment of parseProse(text, { streaming: false })) {
        if (segment.kind !== 'text' || segment.renderWhole) continue
        const apart = proseParts([segment], false)
          .map((part) => (part.kind === 'html' ? part.html : ''))
          .join('')
        // Alone, indented code marked folded into a paragraph loses a newline before the
        // paragraph closes, which a paragraph's white-space doesn't show.
        const norm = (html: string) => html.replaceAll('\n</p>', '</p>')
        if (norm(apart) !== norm(replyMarkdown.chat(segment.raw))) {
          found.push(segment.raw)
        }
      }
    }
    return found
  })
  expect(mismatches).toEqual([])
})

test('a long fence being written shows all its code, and settles on the full highlight', async ({
  page,
}) => {
  await openLead(page)
  const result = await page.evaluate(async () => {
    const { markdownRenderer } = (await import(
      '/src/lib/markdown/render.ts' as string
    )) as typeof import('../src/lib/markdown/render')
    const { stableMarkdown } = (await import(
      '/src/lib/thread/typing.ts' as string
    )) as typeof import('../src/lib/thread/typing')
    // A highlight takes one tick of this clock, and each render reads it once or twice.
    let clock = 0
    const renderer = markdownRenderer(undefined, () => (clock += 1))
    const block = renderer.growing()
    const code = Array.from(
      { length: 300 },
      (_, i) => `const value${i} = compute(${i}, "a <b> & 'c'") // ${i}`,
    ).join('\n')
    const source = '```ts\n' + code + '\n```'
    const textOf = (html: string) => {
      const box = document.createElement('div')
      box.innerHTML = html
      return box.textContent
    }
    const lost: number[] = []
    let highlighted = 0
    let frames = 0
    for (let shown = 20; shown <= source.length; shown += 97) {
      // Typing shows it closed for now; caught up, it's the fence as far as it's written.
      const raw =
        shown % 2
          ? stableMarkdown(source.slice(0, shown))
          : source.slice(0, shown)
      const html = block.render(raw)
      frames++
      if (html === renderer.chat(raw, true)) highlighted++
      if (textOf(html) !== textOf(renderer.chat(raw, true))) lost.push(shown)
    }
    clock += 1000
    return {
      lost,
      highlighted,
      frames,
      settled: block.render(source) === renderer.chat(source),
    }
  })
  // Every frame shows exactly the code so far; some in full colour, all once it's written.
  expect(result.lost).toEqual([])
  expect(result.highlighted).toBeGreaterThan(1)
  expect(result.highlighted).toBeLessThan(result.frames / 5)
  expect(result.settled).toBe(true)
})

test('a long fence the agent pauses in comes into colour without more text', async ({
  page,
}) => {
  // Shown as it lands, rather than typed out, so each chunk renders once.
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await openLead(page)
  const lines = (from: number, to: number) =>
    Array.from(
      { length: to - from },
      (_, i) => `\nconst value${from + i} = compute(${from + i}, "label")`,
    ).join('')
  const timeline = page.locator('#timeline')
  const highlighted = (n: number) =>
    timeline.locator('pre code .hljs-number', { hasText: new RegExp(`^${n}$`) })
  await agent(
    page,
    [say('agent', `Here:\n\n\`\`\`ts${lines(0, 1500)}`)],
    'running',
  )
  await expect(highlighted(1499)).toBeAttached()
  // Straight after the last highlight, so it shows uncoloured at first.
  await agent(page, [say('agent', lines(1500, 1510))])
  await expect(timeline.getByText('const value1509')).toBeAttached()
  // It ends up highlighted, though nothing more arrives.
  await expect(highlighted(1509)).toBeAttached({ timeout: 5000 })
})

test('a streaming reply doesn’t read the prompt history again', async ({
  page,
}) => {
  await openLead(page)
  await agent(page, [say('agent', 'Starting.')], 'running')
  const counts = await callCounts(page, ['promptHistory'], async () => {
    for (let chunk = 0; chunk < 20; chunk++) {
      await agent(page, [say('agent', ` Word ${chunk}.`)])
      await page.waitForTimeout(30)
    }
    await expect(page.getByText(/Word 19\./)).toBeVisible()
  })
  // Only ↑ in the composer reads it; every chunk did before.
  expect(counts.promptHistory).toBe(0)
})

test('scrolled up, a streaming reply schedules no follow frames', async ({
  page,
}) => {
  // Short enough to draw every row, so the whole column is watched as it grows.
  await page.goto('/?longThread=30')
  await page.getByRole('button', { name: /^OAuth login,/ }).click()
  const timeline = page.locator('#timeline')
  await expect(timeline.getByText('Answer 30', { exact: true })).toBeVisible()
  await agent(page, [say('agent', 'Starting.')], 'running')
  await page.locator('#thread-scroll').hover()
  for (let i = 0; i < 10; i++) await page.mouse.wheel(0, -400)
  await page.waitForTimeout(500)
  const counts = await callCounts(page, ['followStep'], async () => {
    for (let chunk = 0; chunk < 20; chunk++) {
      await agent(page, [say('agent', `\n\nMore ${chunk}.`)])
      await page.waitForTimeout(40)
    }
    await page.waitForTimeout(1500)
  })
  expect(counts.followStep).toBe(0)
})

test('a data block draws its closed branches only when opened', async ({
  page,
}) => {
  await openLead(page)
  const data = {
    files: Object.fromEntries(
      Array.from({ length: 12 }, (_, f) => [
        `file${f}`,
        {
          hunks: Array.from({ length: 10 }, (_, h) => ({
            line: h,
            text: `x${h}`,
          })),
        },
      ]),
    ),
  }
  const json = JSON.stringify(data, null, 2)
  await agent(
    page,
    [say('agent', `Data:\n\n\`\`\`json\n${json}\n\`\`\``)],
    'idle',
  )
  const block = page.locator('#timeline .reply-block')
  await expect(block.getByText('file11')).toBeVisible()
  const elements = await block.evaluate(
    (node) => node.querySelectorAll('*').length,
  )
  // Two levels open; each file's 10 hunks stay closed and undrawn.
  expect(elements).toBeLessThan(400)
  await expect(block.getByText('text', { exact: false })).toHaveCount(0)
  // Opening one draws it, level by level.
  const branch = (name: string) =>
    block.locator('summary', { hasText: new RegExp(`^\\s*${name}:`) }).first()
  await branch('file0').click()
  await branch('hunks').click()
  await branch('0').click()
  await expect(block.getByText('"x0"').first()).toBeVisible()
})

test('a fence left unhighlighted asks for no settling once it isn’t the growing block', async ({
  page,
}) => {
  await openLead(page)
  const waits = await page.evaluate(async () => {
    const { markdownRenderer } = (await import(
      '/src/lib/markdown/render.ts' as string
    )) as typeof import('../src/lib/markdown/render')
    const { GrowingProse, parseProse } = (await import(
      '/src/lib/thread/reply/parse.ts' as string
    )) as typeof import('../src/lib/thread/reply/parse')
    const { proseParts } = (await import(
      '/src/lib/thread/reply/prose-parts.ts' as string
    )) as typeof import('../src/lib/thread/reply/prose-parts')
    // A highlight takes one tick; nothing else moves the clock.
    let clock = 0
    const renderer = markdownRenderer(undefined, () => (clock += 1))
    const code = (lines: number) =>
      '```ts' +
      Array.from({ length: lines }, (_, i) => `\nconst v${i} = ${i}`).join('')
    const leftUnhighlighted = () => {
      const block = renderer.growing()
      const prose = new GrowingProse()
      proseParts(prose.segments(code(50)), true, block)
      proseParts(prose.segments(code(60)), true, block)
      return block
    }
    // The reply finishes: its parts come from the finished path.
    const finished = leftUnhighlighted()
    const before = finished.settlesIn()
    proseParts(parseProse(code(60), { streaming: false }), false, finished)
    // Media after it: the fence is no longer the newest block.
    const overtaken = leftUnhighlighted()
    proseParts(
      new GrowingProse().segments(`${code(60)}\n\`\`\`\n\n![shot](/tmp/a.png)`),
      true,
      overtaken,
    )
    return {
      before,
      finished: finished.settlesIn(),
      overtaken: overtaken.settlesIn(),
    }
  })
  // Left unhighlighted, it asked to settle; once nothing renders it again, it doesn't.
  expect(waits.before).not.toBeNull()
  expect(waits.finished).toBeNull()
  expect(waits.overtaken).toBeNull()
})
