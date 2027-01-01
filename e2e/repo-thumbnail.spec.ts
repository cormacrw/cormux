import { expect, test } from '@playwright/test'
import { setScenario } from './harness'
import { mkdirSync } from 'node:fs'

// The harness shows a picked "file" as it is, so a data URL stands in for the cropped PNG.
const THUMBNAIL = `data:image/svg+xml,${encodeURIComponent(
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#7c3aed"/><stop offset="1" stop-color="#f97316"/></linearGradient></defs><rect width="64" height="64" fill="url(#g)"/><circle cx="32" cy="32" r="14" fill="white"/></svg>',
)}`

test('a repo shows the thumbnail picked in Settings, and its letter without one', async ({
  page,
}) => {
  const errors: string[] = []
  page.on('pageerror', (error) => errors.push(error.message))
  mkdirSync('e2e/output', { recursive: true })
  await setScenario(page, { pickedFile: THUMBNAIL })
  await page.goto('/')

  // Before a pick, the sidebar row shows the letter badge.
  const sidebarBadge = page
    .locator('[data-od-id="repo-badge"][data-letter="M"]')
    .first()
  await expect(sidebarBadge).toBeVisible()
  await page.screenshot({ path: 'e2e/output/repo-thumbnail-letter.png' })

  await page.getByRole('button', { name: 'Settings' }).click()
  await page.getByRole('button', { name: 'Configure my-app' }).click()
  await page.getByRole('button', { name: 'Choose image…' }).click()

  const row = page.locator('[data-od-id="settings-repo-my-app"]')
  await expect(
    row.locator('[data-od-id="repo-badge"][data-thumbnail] img').first(),
  ).toHaveAttribute('src', THUMBNAIL)
  await expect(
    page.getByRole('button', { name: 'Change image…' }),
  ).toBeVisible()
  await page.screenshot({ path: 'e2e/output/repo-thumbnail-settings.png' })

  await page.getByText('OAuth login').first().click()
  await expect(page.getByRole('heading', { name: 'OAuth login' })).toBeVisible()
  await expect(
    page.locator('[data-od-id="repo-badge"][data-thumbnail]').first(),
  ).toBeVisible()
  await page.screenshot({ path: 'e2e/output/repo-thumbnail-workspace.png' })

  // Removing it goes back to the letter everywhere.
  await page.getByRole('button', { name: 'Settings' }).click()
  const configure = page.getByRole('button', { name: 'Configure my-app' })
  if ((await configure.getAttribute('aria-expanded')) !== 'true')
    await configure.click()
  await page.locator('[data-od-id="repo-thumbnail-remove"]').click()
  await expect(
    page.getByRole('button', { name: 'Choose image…' }),
  ).toBeVisible()
  await expect(
    page.locator('[data-od-id="repo-badge"][data-thumbnail]'),
  ).toHaveCount(0)

  expect(errors).toEqual([])
})
