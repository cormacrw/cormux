import { expect, test } from '@playwright/test'
import { mkdirSync } from 'node:fs'
import type { WorkspaceLifecycle } from '../src/lib/ipc/bindings'

test('the first page is a new thread, and typing into it spawns a workspace', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 800 })
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'New thread' })).toBeVisible()
  await expect(page.getByRole('dialog')).toHaveCount(0)
  const composer = page.locator('#composer-input')
  await expect(composer).toBeFocused()

  // The repo lives in the prompt bar.
  await expect(page.locator('#new-thread-repo')).toHaveText('my-app')

  mkdirSync('e2e/output', { recursive: true })
  await page.screenshot({ path: 'e2e/output/new-thread.png' })

  await composer.fill('Add rate limiting to the API')
  await page.keyboard.press('Enter')

  // Straight into the thread, with the message showing.
  await expect(page.locator('[data-od-id="new-thread"]')).toHaveCount(0)
  await expect(
    page.locator('#timeline').getByText('Add rate limiting to the API'),
  ).toBeVisible()
  await expect(
    page.locator('[data-od-id="thread-list"] [aria-current="page"]'),
  ).toContainText('my-app')
})

test('the new thread’s conversation rises in once it has opened', async ({
  page,
}) => {
  await page.addInitScript(() => {
    const w = window as Window & { __rises?: number }
    w.__rises = 0
    const animate = Element.prototype.animate
    Element.prototype.animate = function (...args) {
      if (this.id === 'timeline') {
        w.__rises! += 1
      }
      return animate.apply(this, args)
    }
  })
  await page.goto('/')
  await page.locator('#composer-input').fill('Add rate limiting to the API')
  await page.keyboard.press('Enter')
  await expect(
    page.locator('#timeline').getByText('Add rate limiting to the API'),
  ).toBeVisible()
  await expect
    .poll(() =>
      page.evaluate(
        () => (window as Window & { __rises?: number }).__rises ?? 0,
      ),
    )
    .toBeGreaterThan(0)
})

test('⌘↵ starts a thread and stays on the new thread page', async ({
  page,
}) => {
  await page.goto('/')
  const composer = page.locator('#composer-input')
  await composer.fill('Queue this one up')
  await page.keyboard.press('ControlOrMeta+Enter')

  const list = page.locator('[data-od-id="thread-list"]')
  await expect(list.getByText('Queue this one up')).toBeVisible()
  await expect(page.locator('[data-od-id="new-thread"]')).toBeVisible()
  await expect(composer).toHaveValue('')
  await expect(composer).toBeFocused()
})

test('the new thread page offers skills and hints at them and bangs', async ({
  page,
}) => {
  await page.goto('/')
  const foot = page.locator('[data-od-id="composer-foot"]')
  await expect(foot).toContainText('skills')
  await expect(foot).toContainText('bangs')
  await expect(foot).not.toContainText('send')
  await expect(foot).not.toContainText('new line')

  await page.locator('#composer-input').pressSequentially('/')
  const options = page.getByRole('listbox', { name: 'Skills' })
  await expect(options.getByText('/deploy')).toBeVisible()
  await page.keyboard.press('Enter')
  await expect(page.locator('#composer-input')).toHaveValue(/^\/deploy/)
})

test('going from a new thread into it plays the first prompt transition', async ({
  page,
}) => {
  await page.goto('/')
  await page.evaluate(() => {
    const seen: string[] = []
    ;(window as unknown as { __CLASSES__: string[] }).__CLASSES__ = seen
    new MutationObserver(() =>
      seen.push(document.documentElement.className),
    ).observe(document.documentElement, { attributes: true })
  })
  await page.locator('#composer-input').fill('Fall away')
  await page.keyboard.press('Enter')
  await expect(page.locator('[data-od-id="new-thread"]')).toHaveCount(0)
  const classes = await page.evaluate(
    () => (window as unknown as { __CLASSES__: string[] }).__CLASSES__,
  )
  expect(classes.join(' ')).toContain('first-prompt')
})

test('a new thread starts on the model picked in its prompt bar', async ({
  page,
}) => {
  await page.goto('/')
  await page.getByRole('button', { name: 'Model: Fable 5.2' }).click()
  await page.getByRole('menuitemradio', { name: 'Haiku' }).click()
  await expect(page.locator('#composer-input')).toBeFocused()
  await expect(page.getByRole('button', { name: 'Model: Haiku' })).toBeVisible()

  await page.locator('#composer-input').fill('Pick a model first')
  await page.keyboard.press('Enter')
  await expect(page.locator('[data-od-id="new-thread"]')).toHaveCount(0)
  await expect(page.getByRole('button', { name: 'Model: Haiku' })).toBeVisible()
})

test('a new thread runs on the agent picked in its prompt bar, with that agent’s models', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 800 })
  await page.goto('/')
  // Claude Code is the default; Codex is installed too, Antigravity isn't.
  await page.getByRole('button', { name: 'Model: Fable 5.2' }).click()
  await page.getByRole('menuitemradio', { name: 'Opus 5.6' }).click()
  await page.getByRole('button', { name: 'Agent: Claude Code' }).click()
  await expect(page.getByRole('menuitemradio')).toHaveText([
    'Claude Code',
    'Codex',
  ])
  mkdirSync('e2e/output', { recursive: true })
  await page.waitForTimeout(400)
  await page.screenshot({ path: 'e2e/output/new-thread-engine.png' })
  await page.getByRole('menuitemradio', { name: 'Codex' }).click()
  await expect(page.locator('#composer-input')).toBeFocused()

  // Opus was Claude's, so the model is the new agent's own newest, over its own list.
  await page.getByRole('button', { name: 'Model: GPT-6.3-Astra' }).click()
  await expect(page.getByRole('menuitemradio')).toHaveText([
    'GPT-6.3-Astra',
    'GPT-6-Luna',
  ])
  await page.getByRole('menuitemradio', { name: 'GPT-6-Luna' }).click()

  await page.locator('#composer-input').fill('Hand this one to Codex')
  await page.keyboard.press('Enter')
  await expect(page.locator('[data-od-id="new-thread"]')).toHaveCount(0)
  await expect(
    page.getByRole('button', { name: 'Model: GPT-6-Luna' }),
  ).toBeVisible()
  // The thread is Codex's: it's named over its turns, and its menu is still Codex's list.
  await expect(page.locator('#timeline')).toContainText('Codex')
  await page.getByRole('button', { name: 'Model: GPT-6-Luna' }).click()
  await expect(page.getByRole('menuitemradio')).toHaveText([
    'GPT-6.3-Astra',
    'GPT-6-Luna',
  ])
})

test('sending a message turns the row into a spinner straight away', async ({
  page,
}) => {
  await page.goto('/')
  const row = page.getByRole('button', { name: /^OAuth login,/ })
  await row.click()
  await expect(row).toHaveAttribute('data-urgency', 'attention')

  await page.locator('#composer-input').fill('Do the thing')
  await page.keyboard.press('Enter')
  // The mock never moves the workspace on, so this is the thread alone.
  await expect(row.locator('[data-od-id="thread-row-spinner"]')).toBeVisible()
  await expect(row).toHaveAttribute('data-urgency', 'quiet')
  await expect(row).toHaveAttribute('data-urgency', 'attention', {
    timeout: 20_000,
  })
})

test('the sidebar is a flat list that says where each thread lives', async ({
  page,
}) => {
  await page.goto('/')
  const row = page.getByRole('button', { name: /^OAuth login,/ })
  await expect(row).toContainText('my-app')
  await expect(row).toContainText('feat/')
})

test('a working thread only moves to Working once you leave it', async ({
  page,
}) => {
  await page.goto('/')
  const threads = page.locator('[data-od-id="thread-list"]')
  const toggle = page.locator('[data-od-id="working-toggle"]')
  await threads.getByRole('button', { name: /^OAuth login,/ }).click()
  await page.evaluate(() =>
    window.__HARNESS__!.setStatus('OAuth login', 'running'),
  )

  const row = page.getByRole('button', { name: /^OAuth login,/ })
  await expect(threads.locator(row)).toHaveAttribute('data-urgency', 'quiet')
  await expect(toggle).toHaveCount(0)

  await page.locator('[data-od-id="nav-new-thread"]').click()
  await expect(toggle).toContainText('1')
  await expect(toggle).toHaveAttribute('aria-expanded', 'false')
  await expect(row).toHaveCount(0)

  await toggle.click()
  await expect(
    page.locator('[data-od-id="working-list"]').locator(row),
  ).toBeVisible()

  // Opening it brings it back up, so the thread you're on is always in sight.
  await page.locator('[data-od-id="working-list"]').locator(row).click()
  await expect(threads.locator(row)).toBeVisible()
  await expect(toggle).toHaveCount(0)
})

test('a thread row carries no status dot and no status text', async ({
  page,
}) => {
  await page.goto('/')
  await page.locator('[data-od-id="nav-new-thread"]').click()
  await page.locator('#composer-input').fill('Second thread')
  await page.keyboard.press('Enter')
  await expect(page.locator('[data-od-id="new-thread"]')).toHaveCount(0)

  const row = page.getByRole('button', { name: /^OAuth login,/ })
  await expect(row).toHaveAttribute('data-urgency', 'attention')
  await expect(row).not.toContainText('Idle')
  // No dot: what needs you is said by the order, and working by a spinner.
  await expect(row.locator('.status-flash')).toHaveCount(0)

  const rows = page.locator('[data-od-id="thread-list"] button')
  await expect(rows).toHaveCount(3)
  const setStatus = (name: string, status: WorkspaceLifecycle) =>
    page.evaluate(
      ({ name, status }) => window.__HARNESS__!.setStatus(name, status),
      { name, status },
    )

  // Working goes quiet and moves below what's waiting, with no words either way.
  await setStatus('OAuth login', 'running')
  await expect(row).toHaveCount(0)
  await page.locator('[data-od-id="working-toggle"]').click()
  await expect(row).toHaveAttribute('data-urgency', 'quiet')
  await expect(row.locator('[data-od-id="thread-row-spinner"]')).toBeVisible()
  mkdirSync('e2e/output', { recursive: true })
  await page.waitForTimeout(1600) // let the rows and the greeting settle
  await page.screenshot({ path: 'e2e/output/thread-working.png' })
  await expect(row).not.toContainText('Running')
  await expect(rows.first()).toContainText('Second thread')

  await page.evaluate(() => window.__HARNESS__!.requestApproval('th-lead'))
  await expect(row).toHaveAttribute('data-urgency', 'attention')
  await expect(row.locator('.status-flash')).toHaveCount(0)
  mkdirSync('e2e/output', { recursive: true })
  await page.screenshot({ path: 'e2e/output/thread-attention.png' })
})

test('⌘⇧R picks the repo with the arrow keys and ↵', async ({ page }) => {
  mkdirSync('e2e/output', { recursive: true })
  await page.setViewportSize({ width: 1280, height: 800 })
  await page.goto('/?secondRepo')
  const composer = page.locator('#composer-input')
  await expect(composer).toBeFocused()
  const repo = page.locator('#new-thread-repo')
  const list = page.locator('[role="menu"][data-state="open"]')

  await page.keyboard.press('ControlOrMeta+Shift+R')
  await expect(list).toContainText('Repository')
  await page.waitForTimeout(300)
  await page.screenshot({ path: 'e2e/output/repo-shortcut.png' })
  await page.keyboard.press('ArrowDown')
  await page.keyboard.press('Enter')
  await expect(list).toHaveCount(0)
  await expect(repo).toHaveText('api')
  await expect(composer).toBeFocused()
})

// Bug: the last repo used was remembered and beat the "Default repository" setting.
test('the new thread page starts on the default repository, not the last one used', async ({
  page,
}) => {
  await page.goto('/?secondRepo')
  const composer = page.locator('#composer-input')
  await expect(composer).toBeFocused()
  await page.keyboard.press('ControlOrMeta+Shift+R')
  await page.keyboard.press('ArrowDown')
  await page.keyboard.press('Enter')
  await expect(page.locator('#new-thread-repo')).toHaveText('api')
  await composer.fill('Start in api')
  await page.keyboard.press('ControlOrMeta+Enter')
  await expect(composer).toHaveValue('')

  await page.reload()
  await expect(page.locator('#new-thread-repo')).toHaveText('my-app')
})

test('the shortcuts swap one picker for another, keeping the arrow keys', async ({
  page,
}) => {
  await page.goto('/?secondRepo')
  const composer = page.locator('#composer-input')
  await expect(composer).toBeFocused()
  const menu = page.locator('[role="menu"][data-state="open"]')

  await page.keyboard.press('ControlOrMeta+Shift+R')
  await expect(menu).toContainText('Repository')
  await page.keyboard.press('ControlOrMeta+Shift+M')
  await expect(menu).toContainText('Model')
  // The arrow keys start from the model the thread would start on.
  await page.keyboard.press('ArrowDown')
  await expect(
    menu.getByRole('menuitemradio', { name: 'Opus 5.6' }),
  ).toBeFocused()

  await page.keyboard.press('ControlOrMeta+Shift+E')
  await expect(menu).toContainText('Effort')
  await page.keyboard.press('ArrowDown')
  await expect(
    menu.getByRole('menuitemradio', { name: 'High', exact: true }),
  ).toBeFocused()

  await page.keyboard.press('ControlOrMeta+Shift+R')
  await expect(menu).toContainText('Repository')
  await page.keyboard.press('ArrowDown')
  await page.keyboard.press('Enter')
  await expect(page.locator('#new-thread-repo')).toHaveText('api')
  await expect(composer).toBeFocused()
})

test('the new thread page starts on the picked model and effort', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 800 })
  await page.goto('/')
  await page.locator('#composer-input').focus()
  await page.keyboard.press('ControlOrMeta+Shift+E')
  await page.getByRole('menuitemradio', { name: 'Low' }).focus()
  await page.keyboard.press('Enter')
  await expect(page.getByRole('button', { name: 'Effort: Low' })).toBeVisible()

  await page.locator('#composer-input').fill('Tune the prompts')
  await page.keyboard.press('Enter')
  await expect(page.getByRole('button', { name: 'Effort: Low' })).toBeVisible()
  await expect(page.locator('[data-od-id="new-thread"]')).toHaveCount(0)
})
