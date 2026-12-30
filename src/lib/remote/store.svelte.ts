import type { RemoteStatus } from '$lib/ipc/bindings'
import { DEFAULT_SETTINGS } from '$lib/ipc/bindings'
import { onSnapshot } from '$lib/core/sync'
import { deepEqual } from '$lib/deep-equal'

const OFF: RemoteStatus = {
  state: 'off',
  port: DEFAULT_SETTINGS.remotePort,
  address: null,
  error: null,
  devices: [],
  power: { keepingAwake: false, onAc: true, batteryPercent: null },
}

/** The runner a phone connects to, as the core last reported it. */
export class RemoteStore {
  // Raw and replaced whole: readers see a new object only when something changed.
  status = $state.raw<RemoteStatus>(OFF)

  hydrate(status: RemoteStatus) {
    if (!deepEqual(status, this.status)) this.status = status
  }
}

export const remote = new RemoteStore()

onSnapshot((snapshot) => remote.hydrate(snapshot.remote))
