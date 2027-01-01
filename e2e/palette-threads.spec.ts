import { expect, test } from '@playwright/test'
import { setScenario } from './harness'

test('the palette opens a workspace’s retired thread', async ({ page }) => {
  await setScenario(page, { retiredThread: true })
  await page.goto('/')
  await page.getByRole('button', { name: /Search or run a command/ }).click()
  const dialog = page.getByRole('dialog')
  await page.keyboard.type('Open Reviewer')
  const option = dialog.getByText('Open Reviewer in OAuth login')
  await expect(option).toBeVisible()
  await option.click()
  await expect(dialog).toHaveCount(0)
  await expect(page.getByRole('heading', { name: 'OAuth login' })).toBeVisible()
})

test('the palette finds a thread by its PR number', async ({ page }) => {
  await setScenario(page, {
    pullRequests: [
      {
        id: 'acme/app#57',
        repoId: 'my-app',
        number: 57,
        title: 'OAuth login',
        payload: {
          num: 57,
          title: 'OAuth login',
          author: 'you',
          head: 'feat/oauth-login',
          base: 'main',
          updatedAt: '2026-09-29T20:00:00Z',
          checks: 'pass',
          review: 'required',
          files: 3,
          isDraft: false,
          htmlUrl: 'https://github.com/acme/app/pull/57',
          repoFullName: 'acme/app',
          repoId: 'my-app',
        },
      },
    ],
  })
  await page.goto('/')
  await page.getByRole('button', { name: /Search or run a command/ }).click()
  const dialog = page.getByRole('dialog')
  for (const query of ['#57', 'pr 57']) {
    await page.keyboard.press('ControlOrMeta+A')
    await page.keyboard.type(query)
    await expect(dialog.getByText('Open OAuth login')).toBeVisible()
    await expect(dialog.getByText('PR #57 · Needs Attention')).toBeVisible()
  }
  // Reviewing a PR is no longer a palette command.
  await expect(dialog.getByText(/^Review PR/)).toHaveCount(0)
  await dialog.getByText('Open OAuth login').click()
  await expect(page.getByRole('heading', { name: 'OAuth login' })).toBeVisible()
})

test('the palette finds a thread by a ticket it references', async ({
  page,
}) => {
  await setScenario(page, {
    entities: [
      {
        id: 1,
        threadId: 'th-lead',
        name: 'CU-86b2 Session timeout',
        url: 'https://app.clickup.com/t/86b2abc',
        createdAt: '2026-11-01 10:00:00',
      },
    ],
  })
  await page.goto('/')
  await page.getByRole('button', { name: /Search or run a command/ }).click()
  const dialog = page.getByRole('dialog')
  await page.keyboard.type('86b2abc')
  await expect(dialog.getByText('Open OAuth login')).toBeVisible()
  // Why it matched shows under the label.
  await expect(dialog.getByText('CU-86b2 Session timeout')).toBeVisible()
  await dialog.getByText('Open OAuth login').click()
  await expect(page.getByRole('heading', { name: 'OAuth login' })).toBeVisible()
})

test('the palette opens on recent threads and core actions only', async ({
  page,
}) => {
  await page.goto('/')
  await page.getByRole('button', { name: /Search or run a command/ }).click()
  const dialog = page.getByRole('dialog')
  const headings = dialog.locator('[data-command-group-heading]')
  await expect(headings).toHaveText(['Recent threads', 'Actions'])
  const recent = dialog
    .locator('[data-command-group]')
    .filter({ hasText: 'Recent threads' })
    .getByRole('option')
  expect(await recent.count()).toBeLessThanOrEqual(3)
  await expect(dialog.getByText('Open settings')).toBeVisible()
  await expect(dialog.getByText(/reduced motion/)).toHaveCount(0)
  await expect(dialog.getByText('Open Settings › Agents')).toHaveCount(0)
  await page.screenshot({ path: 'e2e/output/palette-idle.png' })

  // Typing brings the rest back.
  await page.keyboard.type('reduced')
  await expect(dialog.getByText('Enable reduced motion')).toBeVisible()
})
