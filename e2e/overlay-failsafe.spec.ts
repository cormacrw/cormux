import { expect, test } from '@playwright/test'
import { setScenario } from './harness'

// Some WebKit installs never report a closing layer's exit animation as finished, so bits-ui
// kept the invisible overlay mounted and the body at pointer-events: none. Simulate that and
// check the app still takes clicks once the dialog closes.
test('the app stays clickable when a dialog exit animation never finishes', async ({
  page,
}) => {
  await page.addInitScript(() => {
    const stuck = {
      finished: new Promise(() => {}),
      pending: false,
      playState: 'running',
      finish() {},
    }
    Element.prototype.getAnimations = function () {
      return this.hasAttribute('data-ending-style')
        ? [stuck as unknown as Animation]
        : []
    }
  })
  await page.goto('/')

  // The sidebar command bar opens the palette, a dialog like any other.
  const newWorkspace = page.getByRole('button', {
    name: 'Search or run a command (Command K)',
  })
  await newWorkspace.click()
  await expect(page.getByRole('dialog')).toBeVisible()
  await page.keyboard.press('Escape')

  // Without the failsafe the overlay stays in place and this click never lands.
  await newWorkspace.click({ timeout: 5000 })
  await expect(
    page.getByRole('dialog', { name: /Command palette/i }),
  ).toBeVisible()
  await page.keyboard.press('Escape')
  await expect
    .poll(() => page.evaluate(() => document.body.style.pointerEvents))
    .not.toBe('none')
})

// The dialog closes cleanly but the body keeps pointer-events: none, so the keyboard
// still works and the mouse does nothing. The failsafe clears it once nothing is open.
test('the app stays clickable when a closed dialog leaves the body locked', async ({
  page,
}) => {
  await page.goto('/')
  // The sidebar command bar opens the palette, a dialog like any other.
  const newWorkspace = page.getByRole('button', {
    name: 'Search or run a command (Command K)',
  })
  await newWorkspace.click()
  await expect(page.getByRole('dialog')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog')).toHaveCount(0)

  await page.evaluate(() => (document.body.style.pointerEvents = 'none'))
  await newWorkspace.click({ timeout: 5000 })
  await expect(page.getByRole('dialog')).toBeVisible()
})

test('an open menu keeps the body locked', async ({ page }) => {
  await page.goto('/')
  await page.getByRole('button', { name: /^OAuth login,/ }).click()
  await page.keyboard.press('ControlOrMeta+b')
  await expect(page.getByRole('menu', { name: 'Switch branch' })).toBeVisible()
  await expect
    .poll(() => page.evaluate(() => document.body.style.pointerEvents))
    .toBe('none')
  await page.waitForTimeout(800)
  expect(await page.evaluate(() => document.body.style.pointerEvents)).toBe(
    'none',
  )
})

// It only needs the body's own style and the layers portalled beside #app, so a thread
// scrolling or streaming in #app must not reach it at all.
test('scrolling a long thread sends the failsafe nothing to check', async ({
  page,
}) => {
  await page.addInitScript(() => {
    const Native = window.MutationObserver
    const w = window as unknown as { failsafeRecords: number }
    w.failsafeRecords = 0
    const failsafe = new WeakSet<MutationObserver>()
    window.MutationObserver = class extends Native {
      constructor(callback: MutationCallback) {
        super((records, observer) => {
          if (failsafe.has(observer)) w.failsafeRecords += records.length
          callback(records, observer)
        })
      }
      observe(target: Node, options?: MutationObserverInit) {
        if (options?.attributeFilter?.includes('data-ending-style'))
          failsafe.add(this)
        super.observe(target, options)
      }
    }
  })
  const timeline = Array.from({ length: 240 }, (_, i) => ({
    id: 9000 + i,
    threadId: 'th-lead',
    seq: i + 1,
    kind: 'message',
    payload: JSON.stringify({
      type: 'messageChunk',
      role: i % 2 ? 'agent' : 'user',
      text: `Turn ${i}\n\nSome **markdown** with \`code\` in it.`,
    }),
    createdAt: '2026-09-29 12:00:00',
  }))
  await setScenario(page, { timeline })
  await page.goto('/')
  await page.getByRole('button', { name: /^OAuth login,/ }).click()
  await expect(page.getByText('Turn 239', { exact: true })).toBeInViewport()
  await page.waitForTimeout(300)
  const before = await page.evaluate(
    () => (window as unknown as { failsafeRecords: number }).failsafeRecords,
  )
  await page.locator('#thread-scroll').hover()
  for (let i = 0; i < 40; i++) {
    await page.mouse.wheel(0, -200)
    await page.waitForTimeout(20)
  }
  await page.waitForTimeout(300)
  const during =
    (await page.evaluate(
      () => (window as unknown as { failsafeRecords: number }).failsafeRecords,
    )) - before
  expect(during).toBe(0)
})
