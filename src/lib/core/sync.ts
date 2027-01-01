import {
  commands,
  events,
  type Snapshot,
  type StateChanged,
} from '$lib/ipc/bindings'
import { coalesce } from './coalesce'

type Change = StateChanged['change']

/**
 * How long an event waits before fetching. The core sends a change's event from inside the
 * command that made it, so the event lands just before the command's answer, and the caller
 * then re-reads to see what it did. Waiting this long lets that read answer the event too.
 */
const EVENT_SETTLE_MS = 16

/**
 * Keeps the stores in step with the core. The core owns the truth and the webview re-reads a
 * whole snapshot after every state event, so this is the only place that fetches or applies
 * one: stores hand it their slice with `onSnapshot` and never see each other's.
 */
export function createSync(fetch: () => Promise<Snapshot>) {
  const slices = new Set<(snapshot: Snapshot) => void>()
  const changeListeners = new Set<(change: Change | 'gap') => void>()
  let applied: Snapshot | null = null
  let seenVersion = 0

  function apply(snapshot: Snapshot) {
    // A fetch that started before a newer snapshot landed must not undo it.
    if (applied && snapshot.version < applied.version) return
    applied = snapshot
    seenVersion = Math.max(seenVersion, snapshot.version)
    for (const slice of slices) slice(snapshot)
  }

  // The fetch on its way, so an event it already covers can wait for it instead of another.
  let inFlight: Promise<Snapshot> | null = null

  const refreshSnapshot = coalesce(async () => {
    const fetching = fetch()
    inFlight = fetching
    try {
      apply(await fetching)
    } finally {
      if (inFlight === fetching) inFlight = null
    }
  })

  // The core reads a snapshot's version before its state, so one at `version` or later
  // already holds every change that event announced.
  const covers = (version: number) =>
    applied !== null && applied.version >= version

  /** Fetches for an event, unless the snapshot applied, or the one on its way, covers it. */
  async function catchUp(version: number) {
    if (covers(version)) return
    const pending = inFlight
    if (pending) {
      await pending.catch(() => {})
      if (covers(version)) return
    }
    await refreshSnapshot()
  }

  function receive(event: StateChanged) {
    if (event.version > seenVersion + 1) {
      for (const listener of changeListeners) listener('gap')
    } else {
      seenVersion = Math.max(seenVersion, event.version)
      for (const listener of changeListeners) listener(event.change)
    }
    const { version } = event
    setTimeout(() => void catchUp(version), EVENT_SETTLE_MS)
  }

  return {
    refreshSnapshot,
    receive,
    /**
     * Applies `slice` to every snapshot from now on, starting with the last one if a store
     * registers late (a lazily loaded view's).
     */
    onSnapshot(slice: (snapshot: Snapshot) => void) {
      slices.add(slice)
      if (applied) slice(applied)
      return () => void slices.delete(slice)
    },
    /** What a state event says changed besides the snapshot; `gap` after a missed one. */
    onChange(listener: (change: Change | 'gap') => void) {
      changeListeners.add(listener)
      return () => void changeListeners.delete(listener)
    },
  }
}

async function fetchSnapshot(): Promise<Snapshot> {
  const result = await commands.getSnapshot()
  if (result.status === 'error') {
    throw new Error(`get_snapshot failed: ${JSON.stringify(result.error)}`)
  }
  return result.data
}

const sync = createSync(fetchSnapshot)

export const { refreshSnapshot, onSnapshot, onChange } = sync

/** Listen for the core's state events; resolves to the function that stops listening. */
function listenForStateChanges() {
  return events.stateChanged.listen((event) => sync.receive(event.payload))
}

type Session = {
  /** Resolves once the first snapshot has landed; rejects if it couldn't be read. */
  ready: Promise<void>
  /** Resolves to the function that stops listening. */
  listening: Promise<() => void>
}

let session: Session | null = null

/**
 * Starts listening for state events, then reads the first snapshot. boot.ts calls it before
 * the app's code has even loaded, so the read overlaps that; the app's own call gets the same
 * session. Listening first means no change can land between the read and the listener.
 */
export function startSync(): Session {
  if (!session) {
    const listening = listenForStateChanges()
    const ready = listening
      .catch((error: unknown) =>
        console.warn('state events unavailable', error),
      )
      .then(() => refreshSnapshot())
    // Whoever awaits `ready` sees a failure; this keeps one nobody awaits yet from being unhandled.
    ready.catch(() => {})
    session = { ready, listening }
  }
  return session
}

/** Stops listening; the next `startSync` starts over (after a hot reload, say). */
export function stopSync() {
  const stopping = session
  session = null
  void stopping?.listening.then((stop) => stop()).catch(() => {})
}
