import { expect, test, type Page } from '@playwright/test'
import { setScenario } from './harness'

// Every kind of step a tool run draws, so their look can be checked side by side.

type Payload = Record<string, unknown> & { type: string }

const role = {
  read: { kind: 'read' },
  search: { kind: 'search' },
  edited: { kind: 'edit', verb: 'Edited' },
  created: { kind: 'edit', verb: 'Created' },
  deleted: { kind: 'edit', verb: 'Deleted' },
  command: (command: string) => ({
    kind: 'command',
    command,
    description: null,
  }),
  fetch: (url: string) => ({ kind: 'fetch', url }),
  webSearch: (query: string) => ({ kind: 'webSearch', query }),
  skill: (name: string) => ({ kind: 'skill', name }),
  mcp: (server: string, action: string) => ({ kind: 'mcp', server, action }),
  subagent: (description: string) => ({ kind: 'subagent', description }),
  toolLookup: { kind: 'toolLookup' },
  planMode: { kind: 'planMode' },
  other: (name: string) => ({ kind: 'other', name }),
}

function tool(
  id: string,
  title: string,
  toolRole: object,
  extra = {},
): Payload {
  return {
    type: 'toolCall',
    id,
    title,
    role: toolRole,
    status: 'completed',
    locations: [],
    detail: null,
    parent_id: null,
    ...extra,
  }
}

const say = (text: string): Payload => ({
  type: 'messageChunk',
  role: 'agent',
  text,
})

async function openThread(page: Page, payloads: Payload[]) {
  await setScenario(page, {
    timeline: payloads.map((payload, at) => ({
      id: 9700 + at,
      threadId: 'th-lead',
      seq: at + 1,
      kind: payload.type === 'messageChunk' ? 'message' : 'tool',
      payload: JSON.stringify(payload),
      createdAt: `2026-09-29 12:${String(Math.floor(at / 2)).padStart(2, '0')}:00`,
    })),
  })
  await page.goto('/')
  await page
    .getByRole('button', { name: /OAuth login/ })
    .first()
    .click()
  const timeline = page.locator('#timeline')
  await expect(timeline.getByText('Gallery end.')).toBeVisible()
  return timeline
}

const shot = (name: string) =>
  `e2e/output/tool-runs-${process.env.SHOT_TAG ?? 'now'}-${name}.png`

test('every tool step kind', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 1400 })
  const timeline = await openThread(page, [
    { type: 'messageChunk', role: 'user', text: 'Show every tool' },
    tool('r1', 'Read', role.read, { locations: ['src/lib/thread/fold.ts'] }),
    tool('r2', 'Grep', role.search, { detail: 'runCollapses' }),
    tool('e1', 'Edit', role.edited, { locations: ['src/lib/thread/fold.ts'] }),
    tool('e2', 'Write', role.created, { locations: ['src/lib/new-file.ts'] }),
    tool('e3', 'Delete', role.deleted, { locations: ['src/lib/old-file.ts'] }),
    say('Reads, searches and edits.'),
    tool('c1', 'git status', role.command('git status --short')),
    tool(
      'c2',
      'long',
      role.command(
        'pnpm exec playwright test e2e/tool-run-gallery.spec.ts --reporter=list --workers=1',
      ),
    ),
    tool('c3', 'pnpm test', role.command('pnpm test')),
    {
      type: 'toolCallUpdate',
      id: 'c3',
      title: null,
      status: 'completed',
      locations: [],
      output: '  Tests  12 passed (12)\n',
    },
    say('Commands.'),
    tool('w1', 'WebFetch', role.fetch('https://www.example.com/docs/api/'), {
      detail: 'https://www.example.com/docs/api/',
    }),
    tool('w2', 'WebSearch', role.webSearch('svelte 5 snippets'), {
      detail: 'svelte 5 snippets',
    }),
    tool('k1', 'Skill', role.skill('vitest'), { detail: 'vitest' }),
    tool('m1', 'mcp', role.mcp('Linear', 'create issue'), {
      detail: 'Fix spacing',
    }),
    tool('t1', 'ToolSearch', role.toolLookup, { detail: 'select:Monitor' }),
    say('Web, skills and MCP.'),
    tool('o1', 'NotebookEdit', role.other('NotebookEdit'), {
      detail: 'analysis.ipynb',
    }),
    tool('p1', 'EnterPlanMode', role.planMode),
    tool('a1', 'Agent', role.subagent('Explore the code'), {
      detail: 'Explore the code',
    }),
    tool('s1', 'Read', role.read, { parent_id: 'a1', locations: ['d.ts'] }),
    tool('s2', 'Edit', role.edited, {
      parent_id: 'a1',
      locations: ['src/d.ts'],
    }),
    tool('s3', 'ls', role.command('ls'), { parent_id: 'a1' }),
    {
      type: 'step',
      id: 'f1',
      title: 'Received 2 findings',
      detail: 'Null check\nOff by one',
      step: {
        kind: 'legacy',
        title: 'Received 2 findings',
        icon: 'list',
        run: true,
      },
    },
    {
      type: 'step',
      id: 'f2',
      title: 'Fixed 2 findings',
      detail: null,
      step: {
        kind: 'legacy',
        title: 'Fixed 2 findings',
        icon: 'check',
        run: true,
      },
    },
    say('Other tools, agents and core steps.'),
    tool('x1', 'Read', role.read, {
      locations: ['missing.ts'],
      status: 'failed',
    }),
    tool('x2', 'cargo build', role.command('cargo build'), {
      status: 'failed',
    }),
    tool('x3', 'Agent', role.subagent('Hunt the bug'), {
      detail: 'Hunt the bug',
      status: 'failed',
    }),
    tool('x4', 'Read', role.read, { parent_id: 'x3', locations: ['e.ts'] }),
    tool('x5', 'grep', role.command('rg TODO'), {
      parent_id: 'x3',
      status: 'failed',
    }),
    say('Failures.'),
    tool('l1', 'Read', role.read, { locations: ['a.ts'] }),
    tool('l2', 'Read', role.read, { locations: ['b.ts'] }),
    tool('l3', 'Edit', role.edited, { locations: ['src/a.ts'] }),
    tool('l4', 'pnpm lint', role.command('pnpm lint')),
    tool('l5', 'pnpm check', role.command('pnpm check')),
    tool('l6', 'Edit', role.edited, { locations: ['src/b.ts'] }),
    say('Gallery end.'),
  ])
  await timeline.screenshot({ path: shot('all') })

  // A step with more than its line shows opens to it; any step shows its time on hover.
  const legacy = timeline
    .locator('[data-od-id="run-step"]')
    .filter({ hasText: 'Received 2 findings' })
  await legacy.locator('summary').click()
  const command = timeline
    .locator('[data-od-id="run-step"]')
    .filter({ hasText: 'playwright test' })
  await command.locator('summary').click()
  await legacy.locator('summary').hover()
  await expect(legacy.locator('pre')).toContainText('Off by one')
  await timeline.screenshot({ path: shot('expanded') })
  await timeline
    .locator('[data-od-id="tool-run-summary"] summary')
    .first()
    .click()
  await timeline.screenshot({ path: shot('all-open') })
})

test('a running agent and live steps', async ({ page }) => {
  const timeline = await openThread(page, [
    { type: 'messageChunk', role: 'user', text: 'Work' },
    say('Gallery end.'),
    { type: 'messageChunk', role: 'user', text: 'Keep going' },
    tool('r1', 'Read', role.read, { locations: ['src/a.ts'] }),
    tool('a1', 'Agent', role.subagent('Explore the code'), {
      detail: 'Explore the code',
      status: 'inProgress',
    }),
    tool('s1', 'Read', role.read, { parent_id: 'a1', locations: ['d.ts'] }),
    tool('s2', 'ls', role.command('ls'), {
      parent_id: 'a1',
      status: 'inProgress',
    }),
    tool('c1', 'pnpm build', role.command('pnpm build'), {
      status: 'inProgress',
    }),
  ])
  await timeline.screenshot({ path: shot('live') })
})
