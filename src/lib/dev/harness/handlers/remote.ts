import type { RemotePairing } from '$lib/ipc/bindings'
import { CHANGE, type HarnessRuntime } from '../runtime'
import type { HandlerSlice } from '../types'

/** A code-shaped grid: three finder corners, and a scatter between them. */
function fixtureQr(): boolean[][] {
  const size = 29
  const finder = (x: number, y: number) => {
    const edge = Math.max(Math.abs(x - 3), Math.abs(y - 3))
    return edge <= 3 && edge !== 2
  }
  return Array.from({ length: size }, (_, y) =>
    Array.from({ length: size }, (_, x) => {
      if (x < 7 && y < 7) return finder(x, y)
      if (x >= size - 7 && y < 7) return finder(x - (size - 7), y)
      if (x < 7 && y >= size - 7) return finder(x, y - (size - 7))
      if (x < 8 && y < 8) return false
      if (x >= size - 8 && y < 8) return false
      if (x < 8 && y >= size - 8) return false
      return (x * 7 + y * 13 + ((x * y) % 5)) % 3 === 0
    }),
  )
}

export function remoteHandlers({ db, emitStateChanged }: HarnessRuntime) {
  return {
    remote_begin_pairing: (): RemotePairing => {
      const status = db.snapshot.remote
      if (status.state !== 'listening') {
        throw {
          kind: 'Invalid',
          message:
            "Tailscale isn't connected on this Mac, so a phone couldn't reach it.",
        }
      }
      return {
        uri: `cormux://pair?host=${status.address}&port=${status.port}&code=fixture&name=Mac`,
        qr: fixtureQr(),
        expiresAt: Date.now() + 10 * 60_000,
      }
    },
    remote_revoke_device: ({ deviceId }: { deviceId: string }) => {
      const runner = db.runner
      runner.devices = runner.devices.filter((device) => device.id !== deviceId)
      emitStateChanged(CHANGE.state)
      return null
    },
  } satisfies HandlerSlice
}
