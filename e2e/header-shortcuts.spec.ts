import { expect, test } from '@playwright/test'
import { mkdirSync } from 'node:fs'

test('workspace header actions have keyboard shortcuts', async ({ page }) => {
  const errors: string[] = []
  page.on('pageerror', (error) => errors.push(error.message))
  mkdirSync('e2e/output', { recursive: true })
  await page.setViewportSize({ width: 1600, height: 800 })
  await page.goto('/')
  await page.getByRole('button', { name: /^OAuth login,/ }).click()

  await page.screenshot({ path: 'e2e/output/workspace-header-shortcuts.png' })

  // The actions live in ⋯ at every width.
  await expect(
    page.getByRole('button', { name: 'More workspace actions' }),
  ).toBeVisible()
  await page.keyboard.press('ControlOrMeta+t')
  await expect
    .poll(() => page.evaluate(() => window.__HARNESS__!.openedTerminal))
    .toBe('ws-auth')

  // Open in editor has its own button, top right, and ⌘⇧O.
  await page.keyboard.press('ControlOrMeta+Shift+o')
  await expect
    .poll(() => page.evaluate(() => window.__HARNESS__!.openedEditor))
    .toBe('ws-auth')
  await page.evaluate(() => (window.__HARNESS__!.openedEditor = null))
  await page.getByRole('button', { name: 'Open in Zed' }).click()
  await expect
    .poll(() => page.evaluate(() => window.__HARNESS__!.openedEditor))
    .toBe('ws-auth')

  await page.keyboard.press('ControlOrMeta+d')
  const teardown = page.getByRole('alertdialog')
  await expect(teardown.getByText('Teardown & delete worktree?')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(teardown).toHaveCount(0)

  await page.keyboard.press('ControlOrMeta+b')
  await expect(page.getByRole('menu', { name: 'Switch branch' })).toBeVisible()
  await expect(page.getByPlaceholder('Search branches…')).toBeFocused()
  await page.keyboard.press('Escape')
  await expect(page.getByRole('menu')).toHaveCount(0)

  expect(errors).toEqual([])
})

test('narrow windows fold the secondary actions into ⋯', async ({ page }) => {
  await page.setViewportSize({ width: 700, height: 720 })
  await page.goto('/')
  await page.getByRole('button', { name: /^OAuth login,/ }).click()
  await expect(
    page.getByRole('button', { name: 'Delete workspace' }),
  ).toHaveCount(0)
  await page.keyboard.press('ControlOrMeta+j')
  const menu = page.getByRole('menu')
  await expect(
    menu.getByRole('menuitem', { name: /Open in Terminal/ }),
  ).toBeVisible()
  await expect(
    menu.getByRole('menuitem', { name: /Delete workspace/ }),
  ).toBeVisible()
  await expect(
    menu.getByRole('menuitem', {
      name: /Rebase|Push|Rename|New thread|editor/,
    }),
  ).toHaveCount(0)
  await page.screenshot({ path: 'e2e/output/workspace-header-narrow.png' })
})
