import type { SettingsPatch } from '$lib/ipc/bindings'
import {
  workspacePendingApprovals,
  workspacesNeedingAttention,
} from '../attention'
import { threadActivity } from '../db'
import { fixtureEngines, runnerOff } from '../fixtures'
import { CHANGE, type HarnessRuntime } from '../runtime'
import type { HandlerSlice } from '../types'

export function coreHandlers({ db, emitStateChanged }: HarnessRuntime) {
  return {
    get_snapshot: () => {
      const { snapshot } = db
      snapshot.persisted.threadActivity = threadActivity(db)
      snapshot.workspacePendingApprovals = workspacePendingApprovals(snapshot)
      snapshot.workspacesNeedingAttention = workspacesNeedingAttention(snapshot)
      const runner = { ...db.runner, port: snapshot.settings.remotePort }
      snapshot.remote = snapshot.settings.remoteEnabled
        ? runner
        : runnerOff(runner)
      // A copy, as the real IPC deserialises one: the stores keep rows whose contents didn't
      // change, so handing them the harness's own objects would hide its edits.
      return structuredClone(snapshot)
    },
    // There's no shell environment to read again.
    reload_environment: () => null,
    detect_engines: () => fixtureEngines,
    installed_engines: () =>
      fixtureEngines
        .filter((status) => status.installed)
        .map((status) => status.kind),
    update_settings: ({ patch }: { patch: SettingsPatch }) => {
      const changes = Object.fromEntries(
        Object.entries(patch).filter(([, value]) => value != null),
      )
      db.snapshot.settings = { ...db.snapshot.settings, ...changes }
      emitStateChanged(CHANGE.state)
      return db.snapshot.settings
    },
    // Nothing behind a subscription needs stopping: its channel just goes quiet.
    unsubscribe: () => null,
  } satisfies HandlerSlice
}
