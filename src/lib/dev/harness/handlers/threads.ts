import {
  ENGINE_EFFORTS,
  ENGINE_MODELS,
  type EngineKind,
  type ModelOption,
  type PromptAttachment,
} from '$lib/ipc/bindings'
import {
  eventPage,
  sessionToResume,
  shownMedia,
  shownMessage,
  threadConversations,
} from '../db'
import { fixtureEngineModels } from '../fixtures'
import { CHANGE, type HarnessRuntime } from '../runtime'
import type { HandlerSlice, Input, Unsupported } from '../types'

export const threadUnsupported = [
  'pause_thread',
  'resume_thread',
] as const satisfies Unsupported

const MODELS: ModelOption[] = [...ENGINE_MODELS]
const EFFORTS = [...ENGINE_EFFORTS]

const PIXEL_PNG =
  'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8Xw8AAwMCAO+ip1sAAAAASUVORK5CYII='

export function threadHandlers(runtime: HarnessRuntime) {
  const {
    db,
    scenario,
    controls,
    threadModels,
    lastModels,
    threadEfforts,
    append,
    findThread,
    emitStateChanged,
  } = runtime
  // A thread's models are its engine's.
  const modelsOf = (threadId: string) =>
    fixtureEngineModels[findThread(threadId)?.engine as EngineKind] ?? MODELS
  const defaultEngine = () => db.snapshot.settings.defaultEngine
  // The model last picked for the engine while it's still listed, else the first listed.
  const startingModel = (kind: EngineKind, options: ModelOption[]) => {
    const last = lastModels.get(kind)
    return options.some((option) => option.id === last)
      ? (last ?? null)
      : (options[0]?.id ?? null)
  }
  // Stops the reply running in a thread, as interrupting the engine would.
  const stopReply = new Map<string, () => void>()
  // Queued messages each thread's agent hasn't read yet, by seq.
  const untaken = new Map<string, number[]>()

  /** The agent reads a queued message at its next step: one more tool call, then it lands. */
  const landLater = (threadId: string, seq: number) => {
    untaken.set(threadId, [...(untaken.get(threadId) ?? []), seq])
    setTimeout(
      () => {
        const waiting = untaken.get(threadId) ?? []
        if (!waiting.includes(seq)) return
        untaken.set(
          threadId,
          waiting.filter((other) => other !== seq),
        )
        append(threadId, {
          type: 'toolCall',
          id: `harness-read-${runtime.newId()}`,
          title: 'Read',
          role: { kind: 'read' },
          status: 'completed',
          locations: ['src/lib/session.ts'],
          detail: 'src/lib/session.ts',
        })
        append(threadId, { type: 'promptsLanded', message_seqs: [seq] })
      },
      typeof scenario.landAfterMs === 'number' ? scenario.landAfterMs : 300,
    )
  }

  /** What's still queued lands at once: the turn it waited on is over. */
  const landNow = (threadId: string) => {
    const waiting = untaken.get(threadId) ?? []
    untaken.delete(threadId)
    if (waiting.length)
      append(threadId, { type: 'promptsLanded', message_seqs: waiting })
  }

  // Stream a reply the way a real engine does: many small chunks, then a turn end that
  // the backend follows with a state-changed refetch.
  const streamReply = (threadId: string, text: string) => {
    let stopped = false
    stopReply.set(threadId, () => {
      stopped = true
    })
    // One tool call first, the way agents read before they answer.
    setTimeout(() => {
      if (stopped) return
      append(threadId, {
        type: 'toolCall',
        id: `harness-read-${runtime.newId()}`,
        title: 'Read',
        role: { kind: 'read' },
        status: 'completed',
        locations: ['src/lib/auth.ts'],
        detail: 'src/lib/auth.ts',
      })
    }, 40)
    const slow = scenario.slowReply === true
    const wordMs = slow ? 40 : 10
    const body = slow
      ? Array.from(
          { length: 12 },
          (_, n) => `Paragraph ${n + 1}: ${'streamed word '.repeat(25)}`,
        ).join('\n\n')
      : 'streamed word '.repeat(40)
    const words = `Reply to "${text}": ${body}done.`.split(' ')
    words.forEach((word, i) => {
      setTimeout(
        () => {
          if (stopped) return
          append(threadId, {
            type: 'messageChunk',
            role: 'agent',
            text: `${i ? ' ' : ''}${word}`,
          })
        },
        50 + i * wordMs,
      )
    })
    setTimeout(
      () => {
        if (stopped) return
        stopReply.delete(threadId)
        landNow(threadId)
        append(threadId, {
          type: 'turnEnd',
          stop_reason: 'end_turn',
          error: null,
        })
        const thread = findThread(threadId)
        if (thread) thread.status = 'idle'
        emitStateChanged(CHANGE.state)
      },
      80 + words.length * wordMs,
    )
  }

  /** Ends the thread's session, then notes that in its timeline like the core does. */
  const switchSession = (
    threadId: string,
    resume: Input<'resume_thread_session'>['input'] | null,
  ) => {
    const thread = findThread(threadId)
    const resumes = resume
      ? sessionToResume(db, threadId, resume.conversationId)
      : null
    if (resumes === undefined) {
      throw {
        kind: 'Invalid',
        message: `unknown conversation ${resume?.conversationId}`,
      }
    }
    const ended = thread?.sessionId ?? null
    append(threadId, {
      type: 'step',
      id: `step-${runtime.newId()}`,
      title: resume
        ? 'Resumed an earlier conversation'
        : 'Started a new session',
      detail: null,
      step: resume
        ? {
            kind: 'sessionResumed',
            conversation: resume.conversationId,
            ended_session: ended,
          }
        : { kind: 'sessionStarted', ended_session: ended },
    })
    if (thread) {
      thread.status = 'idle'
      thread.sessionId = resumes
    }
    emitStateChanged(CHANGE.state)
    return null
  }

  return {
    get_thread_events: (args: Parameters<typeof eventPage>[1]) =>
      eventPage(db, args),
    get_thread_conversations: ({ threadId }: { threadId: string }) =>
      threadConversations(db, threadId),
    subscribe_agent_events: ({
      threadId,
      channel,
    }: {
      threadId: string
      channel: { id: number }
    }) => {
      runtime.agentChannels.set(threadId, { id: channel.id, index: 0 })
      return runtime.newId()
    },
    send_thread_prompt: (args: {
      threadId: string
      text: string
      attachments: PromptAttachment[]
    }) => {
      controls.prompts.push(args)
      const text = shownMessage(
        args.text.trim(),
        args.attachments.map((attachment) => attachment.name),
      )
      if (!text) return null
      const thread = findThread(args.threadId)
      // Mid-turn, a Claude agent reads it at its next tool call, as the core queues it.
      if (
        thread?.status === 'running' &&
        stopReply.has(args.threadId) &&
        (thread.engine ?? 'claude') === 'claude'
      ) {
        const seq = append(args.threadId, {
          type: 'messageChunk',
          role: 'user',
          text,
          queued: true,
          attachments: shownMedia(args.attachments),
        })
        landLater(args.threadId, seq)
        return { seq, text }
      }
      const seq = append(args.threadId, {
        type: 'messageChunk',
        role: 'user',
        text,
        attachments: shownMedia(args.attachments),
      })
      if (thread) {
        thread.status = 'running'
        thread.sessionId ??= `session-${runtime.newId()}`
      }
      emitStateChanged(CHANGE.state)
      streamReply(args.threadId, args.text)
      return { seq, text }
    },
    interrupt_thread_with_prompt: (args: {
      threadId: string
      text: string
      attachments: PromptAttachment[]
    }) => {
      controls.prompts.push(args)
      const text = shownMessage(
        args.text.trim(),
        args.attachments.map((attachment) => attachment.name),
      )
      if (!text) return null
      const thread = findThread(args.threadId)
      if (thread?.status === 'running' && stopReply.has(args.threadId)) {
        stopReply.get(args.threadId)?.()
        stopReply.delete(args.threadId)
        landNow(args.threadId)
        append(args.threadId, {
          type: 'step',
          id: `step-${runtime.newId()}`,
          title: 'You interrupted the agent',
          detail: null,
          step: { kind: 'agentInterrupted' },
        })
      }
      const seq = append(args.threadId, {
        type: 'messageChunk',
        role: 'user',
        text,
        attachments: shownMedia(args.attachments),
      })
      if (thread) {
        thread.status = 'running'
        thread.sessionId ??= `session-${runtime.newId()}`
      }
      emitStateChanged(CHANGE.state)
      streamReply(args.threadId, args.text)
      return { seq, text }
    },
    cancel_thread_turn: ({ threadId }: { threadId: string }) => {
      stopReply.get(threadId)?.()
      stopReply.delete(threadId)
      landNow(threadId)
      append(threadId, {
        type: 'turnEnd',
        stop_reason: 'cancelled',
        error: null,
      })
      append(threadId, {
        type: 'step',
        id: `step-${runtime.newId()}`,
        title: 'You stopped the agent',
        detail: null,
        step: { kind: 'agentStopped' },
      })
      const thread = findThread(threadId)
      if (thread) thread.status = 'idle'
      emitStateChanged(CHANGE.state)
      return null
    },
    new_thread_session: ({ threadId }: { threadId: string }) =>
      switchSession(threadId, null),
    resume_thread_session: ({ input }: Input<'resume_thread_session'>) => {
      controls.resumed = input
      return switchSession(input.threadId, input)
    },
    engine_models: ({ engine }: { engine: EngineKind | null }) => {
      const kind = engine ?? defaultEngine()
      const options = fixtureEngineModels[kind] ?? MODELS
      return { current: startingModel(kind, options), options }
    },
    thread_models: ({ threadId }: { threadId: string }) => {
      const options = modelsOf(threadId)
      // A fixture thread has run already, on its engine's newest at the time.
      return {
        current: threadModels.get(threadId) ?? options[0]?.id ?? null,
        options,
      }
    },
    set_thread_model: ({
      threadId,
      model,
    }: {
      threadId: string
      model: string | null
    }) => {
      threadModels.set(threadId, model ?? null)
      const kind = findThread(threadId)?.engine as EngineKind | undefined
      if (model && kind) lastModels.set(kind, model)
      return null
    },
    engine_efforts: ({ engine }: { engine: EngineKind | null }) =>
      engine === 'antigravity' ? EFFORTS.slice(0, 4) : EFFORTS,
    thread_efforts: ({ threadId }: { threadId: string }) => ({
      current: threadEfforts.get(threadId) ?? null,
      options: EFFORTS,
    }),
    set_thread_effort: ({
      threadId,
      effort,
    }: {
      threadId: string
      effort: string | null
    }) => {
      threadEfforts.set(threadId, effort ?? null)
      return null
    },
    list_thread_skills: () => [
      {
        name: 'deploy',
        description: 'Build and ship the app to staging',
        source: 'project',
      },
      {
        name: 'code-review',
        description: 'Review the current diff for bugs',
        source: 'user',
      },
      {
        name: 'release-notes',
        description: 'Draft release notes from merged PRs',
        source: 'user',
      },
    ],
    answer_question: ({
      id,
      answers,
    }: {
      id: string
      answers: Record<string, string>
    }) => {
      controls.answered.push({ id, answers })
      const row = db.snapshot.persisted.approvals.find(
        (entry) => entry.id === id,
      )
      if (row?.payload) {
        row.status = 'approved'
        row.payload = { ...row.payload, resolvedAtMs: Date.now(), answers }
      }
      emitStateChanged(CHANGE.state)
      return null
    },
    resolve_approval: ({
      id,
      approved,
      denyReason,
    }: {
      id: string
      approved: boolean
      denyReason: string | null
    }) => {
      const row = db.snapshot.persisted.approvals.find(
        (entry) => entry.id === id,
      )
      if (row) {
        row.status = approved ? 'approved' : 'denied'
        if (row.payload) {
          row.payload = {
            ...row.payload,
            resolvedAtMs: Date.now(),
            ...(denyReason ? { denyReason } : {}),
          }
        }
      }
      emitStateChanged(CHANGE.state)
      return null
    },
    resolve_thread_media: ({ source }: { source: string }) => {
      const name = source.split('/').filter(Boolean).pop() ?? source
      const kind = /\.(mp4|webm|mov|m4v)$/i.test(name) ? 'video' : 'image'
      return {
        kind,
        name,
        // The harness's convertFileSrc hands a path back as is, so an image's path is its pixels.
        path: kind === 'image' ? PIXEL_PNG : `/fixtures/${name}`,
        previewUrl: null,
        // A screenshot's proportions, so the reserved box matches a real one.
        width: kind === 'image' ? 1600 : null,
        height: kind === 'image' ? 1000 : null,
      }
    },
    // The core serves it on its own scheme; a browser has no app CSP to keep out of the frame.
    html_preview_url: ({ html }: { html: string }) =>
      `data:text/html;charset=utf-8,${encodeURIComponent(html)}`,
    // The core returns null for a file it can't decode, and the chip then goes without a thumbnail.
    image_preview: () => null,
  } satisfies HandlerSlice
}
