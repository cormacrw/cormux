import { expect, test } from '@playwright/test'
import { setScenario } from './harness'

// Bug: messages sent back to back ran together in one bubble, and a steer sent mid-turn sat
// above whatever the agent did before it read it.
test('each message gets its own bubble; a steer waits queued until the agent reads it', async ({
  page,
}) => {
  const errors: string[] = []
  page.on('pageerror', (error) => errors.push(error.message))
  await setScenario(page, { slowReply: true, landAfterMs: 1500 })
  await page.goto('/?longThread=2')
  await page.getByRole('button', { name: /^OAuth login,/ }).click()
  const input = page.locator('#composer-input')
  const bubbles = page.locator('.user-bubble')
  const before = await bubbles.count()

  await input.fill('Start on the login fix')
  await page.keyboard.press('Enter')
  await expect(page.locator('[data-od-id="composer-stop"]')).toBeVisible()

  await input.fill('Also keep the old session cookie')
  await page.keyboard.press('Enter')
  await input.fill('And add a test for it')
  await page.keyboard.press('Enter')

  await expect(bubbles).toHaveCount(before + 3)
  const queued = page.locator('[data-queued]')
  await expect(queued).toHaveCount(2)
  await expect(page.getByText('Queued · the agent reads it')).toHaveCount(2)
  await page.screenshot({ path: 'e2e/output/queued-messages-waiting.png' })

  // Read at the agent's next step: no longer queued, and placed after what it did before.
  await expect(queued).toHaveCount(0, { timeout: 5000 })
  await expect(bubbles).toHaveCount(before + 3)
  await expect(bubbles.nth(before + 1)).toHaveText(
    'Also keep the old session cookie',
  )
  await expect(bubbles.nth(before + 2)).toHaveText('And add a test for it')
  await page.screenshot({ path: 'e2e/output/queued-messages-landed.png' })

  expect(errors).toEqual([])
})

test('⌥↵ cuts the agent off and starts it on the message', async ({ page }) => {
  await setScenario(page, { slowReply: true, landAfterMs: 60_000 })
  await page.goto('/?longThread=2')
  await page.getByRole('button', { name: /^OAuth login,/ }).click()
  const input = page.locator('#composer-input')

  await input.fill('Start on the login fix')
  await page.keyboard.press('Enter')
  await input.fill('Wait, use the new token store')
  await page.keyboard.press('Enter')
  await expect(page.locator('[data-queued]')).toHaveCount(1)

  await input.fill('Actually, stop and write the plan first')
  await page.keyboard.press('Alt+Enter')
  await expect(
    page.getByText('You interrupted the agent').first(),
  ).toBeVisible()
  // What was waiting lands where the turn was cut off, not left hanging.
  await expect(page.locator('[data-queued]')).toHaveCount(0)
  await expect(page.locator('.user-bubble').last()).toHaveText(
    'Actually, stop and write the plan first',
  )
  await expect(page.locator('[data-od-id="composer-stop"]')).toBeVisible()
  await page.screenshot({ path: 'e2e/output/queued-messages-interrupted.png' })
})
