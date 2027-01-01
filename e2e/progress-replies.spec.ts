import { expect, test } from '@playwright/test'
import { setScenario } from './harness'

// What the agent says on its way to the answer draws muted and italic; the answer doesn't.

type Payload = Record<string, unknown> & { type: string }

const say = (role: string, text: string): Payload => ({
  type: 'messageChunk',
  role,
  text,
})

const tool = (id: string, command: string): Payload => ({
  type: 'toolCall',
  id,
  title: command,
  role: { kind: 'command', command, description: null },
  status: 'completed',
  locations: [],
  detail: null,
  parent_id: null,
})

test('replies followed by tool calls draw quieter than the answer', async ({
  page,
}) => {
  await page.addInitScript(() => {
    localStorage.setItem('cormux-theme', 'neutral')
  })
  await page.emulateMedia({ colorScheme: 'dark' })
  const payloads = [
    say('user', 'Why is the build slow?'),
    say('agent', "I'll start by timing each step of the build."),
    tool('t1', 'pnpm build --profile'),
    say(
      'agent',
      'Most of the time goes to `vite build` type-checking. Checking whether **svelte-check** runs twice.',
    ),
    tool('t2', 'cat package.json'),
    tool('t3', 'pnpm check'),
    say(
      'agent',
      'The build runs `svelte-check` before Vite, and Vite checks the types again. Dropping the first pass roughly halves the build.',
    ),
  ]
  await setScenario(page, {
    timeline: payloads.map((payload, at) => ({
      id: 9800 + at,
      threadId: 'th-lead',
      seq: at + 1,
      kind: payload.type === 'messageChunk' ? 'message' : 'tool',
      payload: JSON.stringify(payload),
      createdAt: '2026-09-29 12:00:00',
    })),
  })
  await page.goto('/')
  await page
    .getByRole('button', { name: /OAuth login/ })
    .first()
    .click()

  const progress = page.locator('#timeline .agent-progress')
  await expect(progress).toHaveCount(2)
  await expect(progress.first()).toContainText('timing each step')
  await expect(progress.first().locator('.agent-markdown')).toHaveCSS(
    'font-style',
    'italic',
  )
  const answer = page
    .locator('#timeline .agent-markdown')
    .filter({ hasText: 'halves the build' })
  await expect(answer).toHaveCSS('font-style', 'normal')

  await page.screenshot({ path: 'e2e/output/progress-replies.png' })
})
