import { expect, test } from '@playwright/test'
import { mkdirSync } from 'node:fs'
import type { ScheduledRow } from '../src/lib/ipc/bindings'
import { setScenario } from './harness'

const NOW = Date.now()

const watch: ScheduledRow = {
  id: 'wk-ci',
  threadId: 'th-lead',
  kind: 'watch',
  note: 'CI on PR #42; fix anything that fails',
  dueAtMs: NOW + 90_000,
  command: 'gh pr checks 42',
  everySecs: 120,
  until: 'exitZero',
  expiresAtMs: NOW + 4 * 3_600_000,
  checks: 3,
  lastCheckedAtMs: NOW - 30_000,
  lastExit: 8,
  lastOutput: 'build  pending',
  fired: null,
  createdAtMs: NOW - 360_000,
}

const timer: ScheduledRow = {
  ...watch,
  id: 'wk-standup',
  kind: 'timer',
  note: 'Post the summary before standup',
  dueAtMs: NOW + 45 * 60_000,
  command: null,
  everySecs: null,
  until: null,
  expiresAtMs: null,
  checks: 0,
  lastCheckedAtMs: null,
  lastExit: null,
  lastOutput: null,
}

test('a thread waiting on a watch shows what it waits on, the wakeup that came, and cancels', async ({
  page,
}) => {
  const errors: string[] = []
  page.on('pageerror', (error) => errors.push(error.message))
  await page.setViewportSize({ width: 1280, height: 800 })
  // The neutral theme, as the repo's dark screenshots use.
  await page.addInitScript(() =>
    localStorage.setItem('cormux-theme', 'neutral'),
  )
  const row = (seq: number, kind: string, event: object) => ({
    id: 9100 + seq,
    threadId: 'th-lead',
    seq,
    kind,
    payload: JSON.stringify(event),
    createdAt: '2026-12-31 12:00:00',
  })
  const message = (seq: number, role: string, text: string) =>
    row(seq, 'message', { type: 'messageChunk', role, text })
  const turnEnd = (seq: number) =>
    row(seq, 'turn_end', {
      type: 'turnEnd',
      stop_reason: 'end_turn',
      error: null,
    })
  await setScenario(page, {
    scheduled: [watch, timer],
    timeline: [
      message(1, 'user', 'Push the fix and babysit CI until it is green'),
      message(
        2,
        'agent',
        "Pushed. I'm watching `gh pr checks 42` every 2 minutes and will pick this up when it passes.",
      ),
      turnEnd(3),
      row(4, 'message', {
        type: 'wakeups',
        role: 'user',
        text: '<wakeup id="wk-lint" kind="watch" reason="met">…</wakeup>',
        wakeups: [
          {
            id: 'wk-lint',
            kind: 'watch',
            fired: 'met',
            note: 'Lint job on PR #42',
            command: 'gh pr checks 42 --required',
            exit: 0,
            output: 'lint   pass   1m12s\ntypes  pass   58s',
            checks: 4,
          },
        ],
      }),
      message(
        5,
        'agent',
        'Lint and types pass. The build is still running, so I kept the CI watch going.',
      ),
      turnEnd(6),
    ],
  })
  await page.goto('/')

  // Waiting on its watch, not on you: out of the needs-you list, saying what it waits on.
  await page.getByRole('button', { name: /^Working/ }).click()
  const sidebarRow = page.getByRole('button', { name: /^OAuth login,/ })
  await expect(sidebarRow).toHaveAttribute('data-urgency', 'quiet')
  await expect(sidebarRow).toHaveAccessibleName(/waiting, Watching/)
  await expect(
    sidebarRow.locator('[data-od-id="thread-row-waiting"]'),
  ).toHaveText('Watching')
  await sidebarRow.click()

  const timeline = page.locator('#timeline')
  const card = timeline.locator('[data-od-id="thread-wakeup"]')
  await expect(card).toHaveCount(1)
  await expect(card).toContainText('Check passed')
  await expect(card).toContainText('4 checks')
  await expect(card).toContainText('$ gh pr checks 42 --required')
  await expect(card).toContainText('Exit code 0')
  await expect(timeline).not.toContainText('<wakeup')
  await expect(timeline.getByText(/^You/)).toHaveCount(1)

  const strip = page.locator('[data-od-id="scheduled-strip"]')
  const rows = strip.locator('[data-od-id="scheduled-row"]')
  await expect(rows).toHaveCount(2)
  await expect(rows.first()).toContainText('Watching every 2 min')
  await expect(rows.first()).toContainText('CI on PR #42')
  await expect(rows.nth(1)).toContainText(/Wakes \S/)
  await expect(rows.first()).toHaveAttribute('title', /gh pr checks 42/)

  mkdirSync('e2e/output', { recursive: true })
  await page.waitForTimeout(500) // let the strip float in
  await page.screenshot({ path: 'e2e/output/waiting-thread.png' })

  await rows
    .nth(1)
    .getByRole('button', { name: /^Cancel timer/ })
    .click()
  await expect(rows).toHaveCount(1)
  await rows
    .first()
    .getByRole('button', { name: /^Cancel watch/ })
    .click()
  await expect(strip).toHaveCount(0)
  // Nothing left to wait on: it's the user's again.
  await expect(sidebarRow).toHaveAttribute('data-urgency', 'attention')
  expect(errors).toEqual([])
})
