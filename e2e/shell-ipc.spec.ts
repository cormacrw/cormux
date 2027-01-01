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
  await page.getByRole('button', { name: /^Billing fix,/ }).click()
  await expect(page).toHaveTitle(/Billing fix/)
  expect(await calls(page, 'plugin:window|set_title')).toBe(before + 1)
})
