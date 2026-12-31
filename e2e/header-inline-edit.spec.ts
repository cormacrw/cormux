import { expect, test } from '@playwright/test'
import { mkdirSync } from 'node:fs'

test('the header title and branch are edited where they sit', async ({
  page,
}) => {
  const errors: string[] = []
  page.on('pageerror', (error) => errors.push(error.message))
  mkdirSync('e2e/output', { recursive: true })
  await page.setViewportSize({ width: 1400, height: 700 })
  await page.goto('/')
  await page.getByRole('button', { name: /^OAuth login,/ }).click()

  const header = page.locator('[data-od-id="ws-header"]')
  const clip = async (path: string) => {
    const box = (await header.boundingBox())!
    await page.screenshot({
      path,
      clip: { x: box.x, y: box.y, width: box.width, height: box.height },
    })
  }

  await expect(
    page.getByRole('button', { name: 'Rename workspace' }),
  ).toHaveCount(0)
  await clip('e2e/output/header-inline-edit-rest.png')

  const title = header.getByRole('button', { name: 'OAuth login', exact: true })
  await title.hover()
  await page.waitForTimeout(250)
  await clip('e2e/output/header-inline-edit-title-hover.png')

  // Escape keeps the old name.
  await title.click()
  const titleField = page.getByRole('textbox', { name: 'Workspace name' })
  await expect(titleField).toBeFocused()
  await titleField.fill('Google sign-in')
  await clip('e2e/output/header-inline-edit-title-editing.png')
  await page.keyboard.press('Escape')
  await expect(titleField).toHaveCount(0)
  await expect(title).toBeFocused()

  await title.click()
  await titleField.fill('Google sign-in')
  await page.keyboard.press('Enter')
  await expect(
    header.getByRole('heading', { name: 'Google sign-in' }),
  ).toBeVisible()

  const branch = header.getByRole('button', {
    name: 'feat/oauth-login',
    exact: true,
  })
  await branch.hover()
  await page.waitForTimeout(250)
  await clip('e2e/output/header-inline-edit-branch-hover.png')
  await branch.click()
  const branchField = page.getByRole('textbox', { name: 'Branch' })
  await branchField.fill('feat/google-sign-in')
  await clip('e2e/output/header-inline-edit-branch-editing.png')
  // Leaving the field saves, like Enter.
  await page
    .locator('main, body')
    .first()
    .click({ position: { x: 5, y: 650 } })
  await expect(
    header.getByRole('button', { name: 'feat/google-sign-in', exact: true }),
  ).toBeVisible()
  await clip('e2e/output/header-inline-edit-saved.png')

  // Switching branches has no button any more; ⌘B still opens it.
  await expect(
    header.getByRole('button', { name: 'Switch branch' }),
  ).toHaveCount(0)
  await page.keyboard.press('ControlOrMeta+b')
  await expect(page.getByRole('menu', { name: 'Switch branch' })).toBeVisible()
  await page.screenshot({
    path: 'e2e/output/header-inline-edit-switch-menu.png',
    clip: { x: 0, y: 0, width: 900, height: 480 },
  })
  await page.keyboard.press('Escape')

  expect(errors).toEqual([])
})
