import { expect, test } from '@playwright/test'
import { mkdirSync } from 'node:fs'
import { setScenario } from './harness'

// Bug: a thread that went idle to wait for its sub-threads' reports sat among the threads
// needing you, though it was their move, not yours.
test('a thread waiting on its sub-threads steps out of the way and says what it waits on', async ({
  page,
}) => {
  const errors: string[] = []
  page.on('pageerror', (error) => errors.push(error.message))
  await page.setViewportSize({ width: 1280, height: 800 })
  await page.addInitScript(() =>
    localStorage.setItem('cormux-theme', 'neutral'),
  )
  await setScenario(page, {
    secondWorkspace: true,
    startedByLead: 'subThread',
    subThreadRunning: true,
  })
  await page.goto('/')

  // Neither needs you: the Lead thread waits on Billing fix, which is at work.
  await expect(page.locator('#side-threads-label')).toHaveText(/Threads\s*0/)
  await page.getByRole('button', { name: 'Working 2' }).click()
  const waiting = page.locator('[data-od-id="thread-row-waiting"]')
  await expect(waiting).toHaveText('1 thread')
  await expect(waiting).toHaveAttribute(
    'title',
    'Its agent is waiting on a sub-thread',
  )

  mkdirSync('e2e/output', { recursive: true })
  await page.screenshot({ path: 'e2e/output/waiting-on-sub-threads.png' })
  expect(errors).toEqual([])
})
