import type {
  PlanStepStatus,
  ToolRole,
  TranscriptEvent,
} from '$lib/ipc/bindings'

/** Transcript events as tests write them. */
const chunk =
  (role: 'user' | 'agent' | 'thought') =>
  (text: string): TranscriptEvent => ({ type: 'messageChunk', role, text })

export const userChunk = chunk('user')
export const agentChunk = chunk('agent')
export const thoughtChunk = chunk('thought')

/** A one-step plan at `status`. */
export const planEvent = (status: PlanStepStatus): TranscriptEvent =>
  ({
    type: 'plan',
    entries: [{ content: 'Step', status }],
  }) as TranscriptEvent

export const commandRole = (text: string): ToolRole => ({
  kind: 'command',
  command: text,
  description: null,
})
