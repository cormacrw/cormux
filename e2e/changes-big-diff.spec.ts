import { expect, test, type Locator } from '@playwright/test'
import { setScenario } from './harness'

// Files of 240 lines each: far more diff than fits on screen.
const FILES = 30
// Big enough steps to get through quickly, small enough to stop in every file.
const STEP = 2500

// The app's own comment store, as the page loaded it.
const STORE: string = '/src/lib/changes/diff-comments.svelte.ts'
type Comment = { id: string } & Record<string, unknown>
type Store = {
  diffComments: {
    byWorkspace: Record<string, Comment[]>
    add(workspaceId: string, comment: Comment): void
    remove(workspaceId: string, id: string): void
  }
}

/** Scrolls `diff` to `top` and waits for the diffs coming near it to mount. */
async function scrollTo(diff: Locator, top: number) {
  await diff.evaluate((el, y) => (el.scrollTop = y), top)
  await diff.page().waitForTimeout(150)
}

/** The first file header on screen and where it sits, to see it doesn't move. */
function anchor(diff: Locator) {
  return diff.evaluate((el) => {
    const view = el.getBoundingClientRect()
    const header = Array.from(
      el.querySelectorAll<HTMLElement>('[aria-expanded]'),
    ).find((button) => button.getBoundingClientRect().top >= view.top)
    return header
      ? {
          name: header.textContent ?? '',
          top: header.getBoundingClientRect().top,
        }
      : null
  })
}

test('a big diff keeps only the files near the screen mounted, and never jumps', async ({
  page,
}) => {
  test.setTimeout(120_000)
  await setScenario(page, { bigDiff: FILES })
  await page.goto('/')
  await page.getByRole('button', { name: /^OAuth login,/ }).click()
  await page.locator('#tray-changes').click()
  const panel = page.getByRole('region', { name: 'Git', exact: true })
  const diff = panel.getByRole('region', { name: 'Proposed changes' })
  await expect(diff.getByText('export const value1 ').first()).toBeVisible()

  const mounted = () => diff.locator('.changes-diff').count()
  // Down through every file.
  const step = STEP
  let mostMounted = 0
  for (let top = 0; ; top += step) {
    await scrollTo(diff, top)
    mostMounted = Math.max(mostMounted, await mounted())
    const end = await diff.evaluate(
      (el) => el.scrollTop + el.clientHeight >= el.scrollHeight - 1,
    )
    if (end) break
  }
  await expect(diff.getByText(`// ${FILES - 1}`).first()).toBeAttached()
  // Only the files around the screen are live, not every one scrolled past.
  expect(mostMounted).toBeLessThan(8)

  // Back up: each file that remounts fills the space it left, so nothing on screen moves.
  const scrollHeight = await diff.evaluate((el) => el.scrollHeight)
  let top = await diff.evaluate((el) => el.scrollTop)
  while (top > 0) {
    top = Math.max(0, top - step)
    await diff.evaluate((el, y) => (el.scrollTop = y), top)
    const before = await anchor(diff)
    await page.waitForTimeout(150)
    const after = await anchor(diff)

    expect(after).toEqual(before)
    expect(await diff.evaluate((el) => el.scrollTop)).toBe(top)
  }
  expect(await diff.evaluate((el) => el.scrollHeight)).toBe(scrollHeight)
})

test('a diff being commented on stays mounted when scrolled far away', async ({
  page,
}) => {
  await setScenario(page, { bigDiff: FILES })
  await page.goto('/')
  await page.getByRole('button', { name: /^OAuth login,/ }).click()
  await page.locator('#tray-changes').click()
  const panel = page.getByRole('region', { name: 'Git', exact: true })
  const diff = panel.getByRole('region', { name: 'Proposed changes' })

  const line = diff.locator('tr', { hasText: 'value3 = ' }).first()
  await line.hover()
  await line.locator('.diff-add-widget').first().click()
  const box = panel.getByRole('textbox', { name: /Comment on line/ })
  await box.fill('Half-written note')

  const bottom = await diff.evaluate((el) => el.scrollHeight)
  await scrollTo(diff, bottom)
  await scrollTo(diff, 0)
  await expect(box).toHaveValue('Half-written note')
})

test('a diff whose comments went while it was away comes back at its new height', async ({
  page,
}) => {
  test.setTimeout(120_000)
  await setScenario(page, { bigDiff: FILES })
  await page.goto('/')
  await page.getByRole('button', { name: /^OAuth login,/ }).click()
  await page.locator('#tray-changes').click()
  const panel = page.getByRole('region', { name: 'Git', exact: true })
  const diff = panel.getByRole('region', { name: 'Proposed changes' })

  // Comments on the first file, taken down and put back after a reload, so the diff showing
  // them is one nobody has clicked in, which is free to unmount.
  for (const value of ['value3 = ', 'value9 = ', 'value15 = ']) {
    const line = diff.locator('tr', { hasText: value }).first()
    await line.hover()
    await line.locator('.diff-add-widget').first().click()
    await panel
      .getByRole('textbox', { name: /Comment on line/ })
      .fill(`A note on ${value}`)
    await panel.getByRole('button', { name: /Add comment/ }).click()
  }
  const written = await page.evaluate(async (store) => {
    const { diffComments } = (await import(store)) as Store
    return JSON.stringify(diffComments.byWorkspace)
  }, STORE)
  await page.reload()
  await page.getByRole('button', { name: /^OAuth login,/ }).click()
  await page.evaluate(
    async ([store, written]) => {
      const { diffComments } = (await import(store)) as Store
      const byWorkspace = JSON.parse(written) as typeof diffComments.byWorkspace
      for (const [workspaceId, comments] of Object.entries(byWorkspace)) {
        for (const comment of comments) diffComments.add(workspaceId, comment)
      }
    },
    [STORE, written] as const,
  )
  await page.locator('#tray-changes').click()
  await expect(diff.locator('.diff-comment-card')).toHaveCount(3)

  // Far enough down that the first file unmounts, with its comments' height.
  await scrollTo(diff, 3 * STEP)
  await scrollTo(diff, 6 * STEP)
  await expect(diff.locator('.diff-comment-card')).toHaveCount(0)
  // Sent to the agent while it was away.
  await page.evaluate(async (store) => {
    const { diffComments } = (await import(store)) as Store
    for (const [workspaceId, comments] of Object.entries(
      diffComments.byWorkspace,
    )) {
      for (const comment of comments) {
        diffComments.remove(workspaceId, comment.id)
      }
    }
  }, STORE)

  // Its placeholder shrinks then, as a diff on screen does when its comments go.
  await page.waitForTimeout(150)

  // Back up: the first file remounts above the screen at the height it now has.
  let top = await diff.evaluate((el) => el.scrollTop)
  while (top > 0) {
    top = Math.max(0, top - STEP / 5)
    await diff.evaluate((el, y) => (el.scrollTop = y), top)
    const before = await anchor(diff)
    await page.waitForTimeout(150)
    expect(await anchor(diff)).toEqual(before)
    expect(await diff.evaluate((el) => el.scrollTop)).toBe(top)
  }
})
