import { expect, test } from '@playwright/test'
import { mkdirSync } from 'node:fs'
import { setScenario } from './harness'

// A sub-thread is a reference beside the conversation, so its report draws nothing in it: not
// as a card, and never as the <thread_report> prompt in a bubble signed "You".
test('sub-thread reports draw nothing in the conversation', async ({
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

  await expect(timeline).toContainText('The first sub-thread said hello.')
  await expect(timeline.locator('[data-od-id="thread-report"]')).toHaveCount(0)
  await expect(timeline).not.toContainText('Thread spawn test')
  await expect(timeline).not.toContainText('thread_report')
  await expect(timeline.getByText(/^You/)).toHaveCount(1)
  // The model names the agent, never the engine.
  const speakers = timeline.locator('[data-od-id="speaker"]')
  await expect(speakers.first()).toContainText(/^Fable 5\.2 · /)
  await expect(timeline).not.toContainText('Claude Code')
  mkdirSync('e2e/output', { recursive: true })
  await timeline.screenshot({ path: 'e2e/output/thread-reports.png' })
  expect(errors).toEqual([])
})
