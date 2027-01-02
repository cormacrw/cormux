import { Channel } from '@tauri-apps/api/core'
import {
  commands,
  type DiffUpdate,
  type Error as CoreError,
  type PtyChunk,
  type Result,
  type StreamedEvent,
} from './bindings'

/**
 * Subscribe helpers for high-volume ordered streams. The core owns the bytes;
 * the webview only listens while a surface is visible. Each returns a stop
 * function that ends the core task behind the channel.
 */
function subscribe<T>(
  start: (channel: Channel<T>) => Promise<Result<number, CoreError>>,
  onMessage: (message: T) => void,
): () => void {
  const channel = new Channel<T>()
  let stopped = false
  channel.onmessage = (message) => {
    if (!stopped) onMessage(message)
  }
  const id = start(channel).then(
    (result) => {
      if (result.status === 'ok') return result.data
      console.warn('subscription refused', result.error)
      return null
    },
    (error: unknown) => {
      console.warn('subscription failed', error)
      return null
    },
  )
  return () => {
    if (stopped) return
    stopped = true
    void id.then((value) => {
      if (value !== null) void commands.unsubscribe(value)
    })
  }
}

/** The core sends a burst of events as one message; each still reaches `onEvent`, in order. */
export function subscribeAgentEvents(
  threadId: string,
  onEvent: (event: StreamedEvent) => void,
) {
  return subscribe<StreamedEvent[]>(
    (channel) => commands.subscribeAgentEvents(threadId, channel),
    (batch) => {
      for (const event of batch) onEvent(event)
    },
  )
}

export function subscribePty(
  workspaceId: string,
  onChunk: (chunk: PtyChunk) => void,
) {
  return subscribe(
    (channel) => commands.subscribePty(workspaceId, channel),
    onChunk,
  )
}

export function subscribeDiffs(
  workspaceId: string,
  onUpdate: (update: DiffUpdate) => void,
) {
  return subscribe(
    (channel) => commands.subscribeDiffs(workspaceId, channel),
    onUpdate,
  )
}
