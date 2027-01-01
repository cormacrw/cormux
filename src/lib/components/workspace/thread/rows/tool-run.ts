import { plural } from '$lib/format/plural'
import { agentIsRunning, type RunStep } from '$lib/thread/timeline-types'
import type { IconName } from './icon-name'
import { stepIcon } from './step-icons'

type Chip = { label: string; tone: 'success' | 'muted' }

const AUTO_APPROVED: Chip = { label: 'Read-only, auto-approved', tone: 'muted' }
const SCRATCH: Chip = { label: 'Read-only, no worktree', tone: 'muted' }

/** A run this long folds down to its summary once the agent has moved on. */
const COLLAPSE_RUN_AT = 6

export function runCollapses(steps: RunStep[], active: boolean): boolean {
  // A run with an agent still working stays open, so the agent stays in view.
  return (
    steps.length >= COLLAPSE_RUN_AT && !active && !steps.some(agentIsRunning)
  )
}

export function toolIcon(step: RunStep): IconName {
  if (step.kind === 'step') return stepIcon(step.step)
  const { role } = step
  switch (role.kind) {
    case 'edit':
      return role.verb === 'Deleted' ? 'trash' : 'pencil'
    case 'read':
      return 'file'
    case 'search':
    case 'toolLookup':
      return 'search'
    // A test run gets a check, the way its summary reads.
    case 'command':
      return role.command.toLowerCase().includes('test') ? 'check' : 'terminal'
    case 'fetch':
    case 'webSearch':
      return 'globe'
    case 'skill':
      return 'skill'
    case 'subagent':
      return 'agent'
    case 'mcp':
      return 'plug'
    case 'planMode':
    case 'other':
      return 'wrench'
  }
}

export function stepChips(step: RunStep, scratch: boolean): Chip[] {
  if (step.kind === 'tool' && step.role.kind === 'edit') return []
  // Steps a scratch took, back when scratches ran, are marked as its reads.
  if (step.autoApproved) return [scratch ? SCRATCH : AUTO_APPROVED]
  if (step.kind === 'step') return []
  if (scratch && (step.role.kind === 'read' || step.role.kind === 'search')) {
    return [SCRATCH]
  }
  return []
}

/** A run of reads shares its chips, so only show the ones that change. */
export function newChips(
  step: RunStep,
  prev: RunStep | undefined,
  scratch: boolean,
): Chip[] {
  const prevLabels = prev
    ? stepChips(prev, scratch).map((chip) => chip.label)
    : []
  return stepChips(step, scratch).filter(
    (chip) => !prevLabels.includes(chip.label),
  )
}

/** A step still going: an agent until it reports back, any other step only while its run is live. */
export function stepRunning(step: RunStep, live: boolean): boolean {
  if (step.kind !== 'tool') return false
  if (agentIsRunning(step)) return true
  return live && (step.status === 'inProgress' || step.status === 'pending')
}

/** How a step is doing, after its chips: `running · 4 steps`, `4 steps`, `failed`. */
export function stepStatus(step: RunStep, live: boolean): string {
  if (step.kind !== 'tool') return ''
  const steps = step.children?.length
    ? plural(step.children.length, 'step')
    : ''
  const state =
    step.status === 'failed'
      ? 'failed'
      : stepRunning(step, live)
        ? 'running'
        : ''
  return [state, steps].filter(Boolean).join(' · ')
}

/** The icon's colour: red when it failed, pulsing while it runs, the accent on an edit. */
export function iconTone(step: RunStep, live: boolean): string {
  if (step.kind === 'tool' && step.status === 'failed') {
    return 'text-destructive'
  }
  if (stepRunning(step, live)) return 'animate-pulse text-primary'
  if (step.kind === 'tool' && step.role.kind === 'edit') return 'text-primary'
  return 'text-muted-foreground/80'
}
