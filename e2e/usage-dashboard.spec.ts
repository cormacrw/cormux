import { expect, test } from '@playwright/test'
import { setScenario } from './harness'

test('the sidebar opens Usage, whose range picker rescopes every number', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 1000 })
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await page.goto('/')
  await page.getByRole('button', { name: 'Usage', exact: true }).click()

  const view = page.locator('[data-od-id="usage-view"]')
  await expect(view.getByRole('heading', { name: 'Usage' })).toBeFocused()
  await expect(
    page.locator('[data-od-id="nav-usage"][aria-current="page"]'),
  ).toBeVisible()
  await expect(view).toContainText('the last 30 days')
  const turns = view.locator('[data-od-id="usage-tile-turns"]')
  await expect(turns).toContainText('Turns')
  const monthTurns = await turns.locator('span').nth(1).textContent()
  await expect(view.locator('[data-od-id="usage-models"]')).toContainText(
    'claude-opus-5-6',
  )
  await expect(view.locator('[data-od-id="usage-tools"]')).toContainText(
    'Command',
  )
  await page.screenshot({ path: 'e2e/output/usage-dashboard-dark.png' })
  await view.locator('[data-od-id="usage-repos"]').scrollIntoViewIfNeeded()
  await expect(view.locator('[data-od-id="usage-outcomes"]')).toContainText(
    'Completed',
  )
  await page.screenshot({ path: 'e2e/output/usage-dashboard-dark-bottom.png' })

  await view.getByRole('radio', { name: '7 days' }).click()
  await expect(view).toContainText('the last 7 days')
  await expect(turns.locator('span').nth(1)).not.toHaveText(monthTurns ?? '')

  // The crosshair finds a day and the tooltip reads it out.
  await view.getByRole('radio', { name: 'Turns' }).click()
  const chart = view.getByRole('slider', { name: 'Turns per day' })
  const box = (await chart.boundingBox())!
  await page.mouse.move(box.x + box.width * 0.55, box.y + box.height / 2)
  await expect(view.getByRole('tooltip')).toContainText('Turns ·')
  await page.screenshot({ path: 'e2e/output/usage-dashboard-week-hover.png' })

  await page.emulateMedia({ colorScheme: 'light' })
  await view.getByRole('radio', { name: '90 days' }).click()
  await page.mouse.move(0, 0)
  await expect(view).toContainText('the last 90 days')
  await page.screenshot({ path: 'e2e/output/usage-dashboard-light.png' })
})

test('Usage says so when nothing is recorded yet', async ({ page }) => {
  await setScenario(page, { emptyUsage: true })
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await page.goto('/')
  await page.getByRole('button', { name: 'Usage', exact: true }).click()
  const empty = page.locator('[data-od-id="usage-empty"]')
  await expect(empty).toContainText('No turns in the last 30 days')
  const all = page
    .locator('[data-od-id="usage-view"]')
    .getByRole('radio', { name: 'All' })
  await all.click()
  await expect(all).toHaveAttribute('aria-checked', 'true')
  await expect(empty).toContainText('Nothing recorded yet')
  await page.screenshot({ path: 'e2e/output/usage-dashboard-empty.png' })
})
