import { expect, test, type Page } from '@playwright/test'
import { setScenario } from './harness'

// What the shell asks the core for, counted by the harness: the window's title, the snapshot.

const calls = (page: Page, cmd: string) =>
  page.evaluate((name) => window.__HARNESS__!.calls[name] ?? 0, cmd)

/** Resolves once the stores have had every snapshot the core was asked for. */
async function settle(page: Page) {
  let last = -1
  await expect
    .poll(async () => {
      const now = await calls(page, 'get_snapshot')
      const same = now === last
      last = now
      return same
    })
    .toBe(true)
}

test('the window title is only sent when it changes', async ({ page }) => {
  await setScenario(page, { secondWorkspace: true })
  await page.goto('/')
  await page.getByRole('button', { name: /^OAuth login,/ }).click()
  await expect(page).toHaveTitle(/OAuth login/)
  await settle(page)
  const before = await calls(page, 'plugin:window|set_title')

  // Another thread moving leaves this one's title alone.
  await page.evaluate(() => {
    window.__HARNESS__!.setStatus('Billing fix', 'running')
    window.__HARNESS__!.setStatus('Billing fix', 'idle')
  })
  await settle(page)
  expect(await calls(page, 'plugin:window|set_title')).toBe(before)

  // Going somewhere else does change it, once.
  await page.locator('[data-od-id="nav-new-thread"]').click()
  await expect(page).toHaveTitle(/New thread/)
  expect(await calls(page, 'plugin:window|set_title')).toBe(before + 1)
})

test('a change made in the window fetches the snapshot once', async ({
  page,
}) => {
  await page.goto('/')
  await page.getByRole('button', { name: 'Settings' }).click()
  const runEverything = page.getByRole('switch', { name: 'Run everything' })
  await expect(runEverything).toBeVisible()
  await settle(page)

  for (const checked of ['true', 'false']) {
    const before = await calls(page, 'get_snapshot')
    await runEverything.click()
    await expect(runEverything).toHaveAttribute('aria-checked', checked)
    await settle(page)
    // The save's own read; the state event it raised needs no second one.
    expect(await calls(page, 'get_snapshot')).toBe(before + 1)
  }
})

test('the first snapshot is read before the app mounts, after the listener is up', async ({
  page,
}) => {
  await page.addInitScript(() => {
    const order: string[] = []
    Object.assign(window, { ipcOrder: order })
    let internals: { invoke: (cmd: string, args?: unknown) => unknown }
    Object.defineProperty(window, '__TAURI_INTERNALS__', {
      configurable: true,
      get: () => internals,
      set(value: typeof internals) {
        const invoke = value.invoke
        value.invoke = (cmd, args) => {
          const event = (args as { event?: string } | undefined)?.event
          const mounted = document.getElementById('app')!.childElementCount > 0
          if (cmd === 'get_snapshot' || event === 'state-changed')
            order.push(`${event ?? cmd}${mounted ? ' (mounted)' : ''}`)
          return invoke(cmd, args)
        }
        internals = value
      },
    })
  })
  await page.goto('/')
  await expect(
    page.getByRole('button', { name: /^OAuth login,/ }),
  ).toBeVisible()
  const order = await page.evaluate(
    () => (window as unknown as { ipcOrder: string[] }).ipcOrder,
  )
  expect(order.slice(0, 2)).toEqual(['state-changed', 'get_snapshot'])
})
