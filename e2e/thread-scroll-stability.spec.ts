import { expect, test, type Page } from '@playwright/test'
import { setScenario } from './harness'

// The thread view has to stay still and cheap while it scrolls: see AGENTS.md.

const chunk = (seq: number, role: string, text: string) => ({
  id: 9000 + seq,
  threadId: 'th-lead',
  seq,
  kind: 'message',
  payload: JSON.stringify({ type: 'messageChunk', role, text }),
  createdAt: '2026-09-29 12:00:00',
})

/**
 * A thread whose replies each carry a screenshot; past 50 turns its timeline virtualizes.
 * Resolves to the page's errors so far, as a live list: an effect loop shows up there.
 */
async function openMediaThread(page: Page, turns: number) {
  const errors: string[] = []
  page.on('pageerror', (error) => errors.push(error.message))
  const timeline = []
  let seq = 1
  for (let i = 0; i < turns; i++) {
    timeline.push(chunk(seq++, 'user', `Question ${i}`))
    timeline.push(
      chunk(
        seq++,
        'agent',
        `Answer ${i}\n\n![Shot ${i}](/tmp/shots/shot-${i}.png)\n\nAfter the image ${i}.`,
      ),
    )
  }
  await setScenario(page, { timeline })
  await page.goto('/')
  await page
    .getByRole('button', { name: /OAuth login/ })
    .first()
    .click()
  await expect(
    page.getByText(`After the image ${turns - 1}.`, { exact: true }),
  ).toBeInViewport()
  return errors
}

test('scrolling up through screenshots never pulls the thread back down', async ({
  page,
}) => {
  const errors = await openMediaThread(page, 120)
  await page.evaluate(() => {
    const scroller = document.getElementById('thread-scroll')!
    const moves: number[] = []
    let last = scroller.scrollTop
    scroller.addEventListener('scroll', () => {
      if (scroller.scrollTop > last) moves.push(scroller.scrollTop - last)
      last = scroller.scrollTop
    })
    Object.assign(window, { downwardMoves: moves })
  })
  await page.locator('#thread-scroll').hover()
  for (let i = 0; i < 60; i++) {
    await page.mouse.wheel(0, -150)
    await page.waitForTimeout(20)
  }
  await page.waitForTimeout(300)
  const moves = await page.evaluate(
    () => (window as unknown as { downwardMoves: number[] }).downwardMoves,
  )
  // A row drawing a little off its estimate may nudge the list; a screenshot growing in after
  // its row drew moved it by the screenshot's height, 350px and more.
  expect(Math.max(0, ...moves)).toBeLessThan(40)
  // Screenshots reserve their box before they load.
  const image = page.locator('#timeline img').first()
  await expect(image).toHaveAttribute('width', '1600')
  await expect(image).toHaveAttribute('height', '1000')
  expect(errors).toEqual([])
})

test('activity in other threads leaves the open thread’s DOM alone', async ({
  page,
}) => {
  const errors = await openMediaThread(page, 20)
  await page.waitForTimeout(500)
  await page.evaluate(() => {
    const observer = new MutationObserver((records) => {
      const w = window as unknown as { timelineMutations: number }
      w.timelineMutations += records.length
    })
    Object.assign(window, { timelineMutations: 0 })
    observer.observe(document.getElementById('timeline')!, {
      subtree: true,
      childList: true,
      attributes: true,
      characterData: true,
    })
  })
  const harness = () =>
    page.evaluate(() => {
      const h = window.__HARNESS__!
      h.setStatus('Billing fix', 'running')
      h.setStatus('Billing fix', 'idle')
    })
  for (let i = 0; i < 10; i++) {
    await harness()
    await page.waitForTimeout(50)
  }
  await page.waitForTimeout(300)
  expect(
    await page.evaluate(
      () =>
        (window as unknown as { timelineMutations: number }).timelineMutations,
    ),
  ).toBe(0)
  expect(errors).toEqual([])
})

/** `turns` questions and answers in `threadId`, each answer `lines` lines tall. */
function turnsIn(threadId: string, turns: number, lines: number) {
  const rows = []
  let seq = 1
  const row = (role: string, text: string) => ({
    id: (threadId === 'th-lead' ? 20_000 : 40_000) + seq,
    threadId,
    seq: seq++,
    kind: 'message',
    payload: JSON.stringify({ type: 'messageChunk', role, text }),
    createdAt: '2026-09-29 12:00:00',
  })
  for (let i = 0; i < turns; i++) {
    rows.push(row('user', `Question ${i}`))
    const body = Array.from({ length: lines }, (_, l) => `Line ${l}.`)
    rows.push(row('agent', `Answer ${i}\n\n${body.join('\n\n')}`))
  }
  return rows
}

const timelineHeight = (page: Page) =>
  page.evaluate(
    () =>
      (document.querySelector('#timeline > div') as HTMLElement).offsetHeight,
  )

async function openBilling(page: Page) {
  await page.getByRole('button', { name: /^Billing fix,/ }).click()
  await expect(page.getByText('Short 199', { exact: true })).toBeInViewport()
  await page.waitForTimeout(300)
}

test('a thread doesn’t take the row heights another thread measured', async ({
  page,
}) => {
  test.setTimeout(60_000)
  // Both threads' rows are keyed by their seq, so the same keys in both: the Lead's answers are
  // tall and Billing's short.
  const billing = turnsIn('th-billing', 200, 1).map((row) => ({
    ...row,
    payload: row.payload.replace('Answer', 'Short'),
  }))
  await setScenario(page, {
    secondWorkspace: true,
    timeline: [...turnsIn('th-lead', 200, 12), ...billing],
  })
  await page.goto('/')
  await openBilling(page)
  const fresh = await timelineHeight(page)

  await page.reload()
  await page.getByRole('button', { name: /^OAuth login,/ }).click()
  await expect(page.getByText('Answer 199', { exact: true })).toBeInViewport()
  // Draw, and so measure, the Lead's rows all the way up. A wheel first, as scrolling from code
  // doesn't unpin the thread from its end.
  await page.locator('#thread-scroll').hover()
  await page.mouse.wheel(0, -300)
  await page.evaluate(async () => {
    const scroller = document.getElementById('thread-scroll')!
    for (let i = 0; i < 400 && scroller.scrollTop > 0; i++) {
      scroller.scrollTop -= scroller.clientHeight
      await new Promise((done) => requestAnimationFrame(() => done(null)))
      await new Promise((done) => requestAnimationFrame(() => done(null)))
    }
  })
  await openBilling(page)
  expect(Math.abs((await timelineHeight(page)) - fresh)).toBeLessThan(50)
})

test('math scrolled back on screen draws typeset, not as TeX first', async ({
  page,
}) => {
  const timeline = []
  let seq = 1
  for (let i = 0; i < 100; i++) {
    timeline.push(chunk(seq++, 'user', `Question ${i}`))
    timeline.push(
      chunk(
        seq++,
        'agent',
        `Answer ${i}\n\n$$E_{${i}} = mc^2 + \\frac{a}{b}$$\n\nInline $x_{${i}}$ too.`,
      ),
    )
  }
  await setScenario(page, { timeline })
  await page.goto('/')
  await page.getByRole('button', { name: /^OAuth login,/ }).click()
  await expect(
    page.locator('#timeline .reply-math .katex').last(),
  ).toBeVisible()
  await page.waitForTimeout(500)
  // TeX drawn as text, then swapped for KaTeX once it loads: the row changes height.
  await page.evaluate(() => {
    const late = { count: 0 }
    Object.assign(window, { lateMath: late })
    new MutationObserver((records) => {
      for (const record of records) {
        for (const node of record.addedNodes) {
          if (!(node instanceof Element)) continue
          const lateBlock =
            node.matches('.reply-math') && node.querySelector(':scope > code')
          const lateInline =
            node.classList.contains('katex') &&
            record.target instanceof Element &&
            record.target.isConnected &&
            !record.target.closest('.reply-math')
          if (lateBlock || lateInline) late.count += 1
        }
      }
    }).observe(document.getElementById('timeline')!, {
      subtree: true,
      childList: true,
    })
  })
  await page.locator('#thread-scroll').hover()
  await page.mouse.wheel(0, -300)
  await page.evaluate(async () => {
    const scroller = document.getElementById('thread-scroll')!
    const frame = () => new Promise((done) => requestAnimationFrame(done))
    for (let i = 0; i < 12; i++) {
      scroller.scrollTop -= scroller.clientHeight
      await frame()
      await frame()
    }
    for (let i = 0; i < 12; i++) {
      scroller.scrollTop += scroller.clientHeight
      await frame()
      await frame()
    }
  })
  await page.waitForTimeout(300)
  expect(
    await page.evaluate(
      () =>
        (window as unknown as { lateMath: { count: number } }).lateMath.count,
    ),
  ).toBe(0)
})
