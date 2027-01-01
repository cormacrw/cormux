import { expect, test } from '@playwright/test'
import { mkdirSync } from 'node:fs'
import { setScenario } from './harness'

// Bug: a sub-thread's report was drawn as a message from the user, showing the
// <thread_report> markup the engine is prompted with in a bubble signed "You".
test('sub-thread reports draw as cards, not as a message from you', async ({
  page,
}) => {
  const errors: string[] = []
  page.on('pageerror', (error) => errors.push(error.message))
  const row = (seq: number, kind: string, event: object) => ({
    id: 9000 + seq,
    threadId: 'th-lead',
    seq,
    kind,
    payload: JSON.stringify(event),
    createdAt: '2026-09-29 12:00:00',
  })
  const message = (seq: number, role: string, text: string) =>
    row(seq, 'message', { type: 'messageChunk', role, text })
  const reports = [
    {
      thread_id: 'th-hello',
      title: 'Thread spawn test',
      status: 'idle',
      body: 'Hello! Thread spawning works. I changed `src/app.ts` and the tests pass.',
    },
    {
      thread_id: 'th-tests',
      title: 'Add login tests',
      status: 'blocked',
      body: "Blocked until the user answers an approval for Bash. You can't answer it.",
    },
  ]
  await setScenario(page, {
    timeline: [
      message(1, 'user', 'Start two sub-threads and say hello'),
      message(2, 'agent', 'I started two sub-threads.'),
      row(3, 'turn_end', {
        type: 'turnEnd',
        stop_reason: 'end_turn',
        error: null,
      }),
      row(4, 'message', {
        type: 'threadReports',
        role: 'user',
        text: '<thread_report id="th-hello" title="Thread spawn test" status="idle">\nHello!\n</thread_report>',
        reports,
      }),
      message(5, 'agent', 'The first sub-thread said hello.'),
    ],
  })
  await page.goto('/')
  await page
    .getByRole('button', { name: /OAuth login/ })
    .first()
    .click()
  const timeline = page.locator('#timeline')
  const cards = timeline.locator('[data-od-id="thread-report"]')

  await expect(cards).toHaveCount(2)
  await expect(cards.first()).toContainText('Report from Thread spawn test')
  await expect(cards.first()).toContainText('Finished its turn')
  await expect(cards.first().locator('code')).toHaveText('src/app.ts')
  await expect(cards.nth(1)).toContainText('Needs your approval')
  // The prompt's markup is the engine's to read, and the user sent one message, not two.
  await expect(timeline).not.toContainText('thread_report')
  await expect(timeline.getByText(/^You/)).toHaveCount(1)
  // The model is named again where the agent answers the reports, and never the engine.
  const speakers = timeline.locator('[data-od-id="speaker"]')
  await expect(speakers).toHaveCount(2)
  await expect(speakers.first()).toContainText(/^Fable 5\.2 · /)
  await expect(speakers.nth(1)).toContainText('Fable 5.2')
  await expect(timeline).not.toContainText('Claude Code')
  mkdirSync('e2e/output', { recursive: true })
  await timeline.screenshot({ path: 'e2e/output/thread-reports.png' })
  expect(errors).toEqual([])
})
