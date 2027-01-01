import { expect, test } from '@playwright/test'

test('a folder git ignores can be added to the ones copied into new worktrees', async ({
  page,
}) => {
  await page.goto('/')
  await page
    .getByRole('navigation', { name: 'Sidebar' })
    .getByRole('button', { name: /Settings/ })
    .click()
  await page.getByRole('button', { name: /Configure my-app/ }).click()
  const card = page.locator('[data-od-id="settings-repo-my-app"]')
  const field = card.locator('[id^="copy-"]')
  await expect(field).toHaveValue('')

  await card
    .getByRole('button', { name: 'Copy node_modules into new worktrees' })
    .click()
  await expect(field).toHaveValue('node_modules')
  // Only what isn't listed yet is offered.
  await expect(
    card.getByRole('button', { name: 'Copy node_modules into new worktrees' }),
  ).toHaveCount(0)
  await expect(
    card.getByRole('button', {
      name: 'Copy src-tauri/target into new worktrees',
    }),
  ).toBeVisible()

  await card.scrollIntoViewIfNeeded()
  await card.screenshot({ path: 'e2e/output/repo-copy-paths.png' })
})
