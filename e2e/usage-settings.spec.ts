import { expect, test } from '@playwright/test'

test('Settings › Usage says what the log holds and exports it to a file', async ({
  page,
}) => {
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await page.goto('/')
  await page.getByRole('button', { name: 'Settings' }).click()
  await page
    .locator('[data-od-id="settings-view"]')
    .getByRole('button', { name: 'Usage', exact: true })
    .click()
  const usage = page.locator('[data-od-id="settings-usage"]')

  await expect(
    usage.locator('[data-od-id="settings-usage-summary"]'),
  ).toHaveText('1,204 events since 3 Dec 2026: 312 turns, 48 threads.')
  await expect(usage).toContainText('never records prompts, replies')
  await page.screenshot({ path: 'e2e/output/usage-settings.png' })

  await usage.getByRole('button', { name: 'Export…' }).click()
  await expect(page.getByText('Exported 1,204 events to')).toBeVisible()
  await expect(
    page.getByText(/cormux-usage-\d{4}-\d{2}-\d{2}-1a2b3c4d\.jsonl/),
  ).toBeVisible()
  await page.screenshot({ path: 'e2e/output/usage-settings-exported.png' })
})
