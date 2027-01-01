import type { PowerStatus, RemoteStatus } from '$lib/ipc/bindings'

/** One word for the runner's state, and whether it is the good one. */
export function stateLabel(status: RemoteStatus): {
  label: string
  tone: 'ok' | 'waiting' | 'bad'
} {
  switch (status.state) {
    case 'listening':
      return { label: 'Listening', tone: 'ok' }
    case 'waitingForTailscale':
      return { label: 'Waiting for Tailscale', tone: 'waiting' }
    case 'failed':
      return { label: "Can't listen", tone: 'bad' }
    case 'off':
      return { label: 'Off', tone: 'waiting' }
  }
}

/** Where a phone reaches the runner, or why it can't yet. */
export function stateDetail(status: RemoteStatus): string {
  switch (status.state) {
    case 'listening':
      return `A paired phone on your Tailscale network reaches this Mac at ${status.address}:${status.port}.`
    case 'waitingForTailscale':
      return "Tailscale isn't connected on this Mac. The runner starts listening as soon as it is."
    case 'failed':
      return status.error ?? "The runner couldn't start listening."
    case 'off':
      return ''
  }
}

/** What the Mac is running on, and whether it is being kept awake. */
export function powerDetail(power: PowerStatus, floor: number): string {
  const source = power.onAc
    ? 'Plugged in'
    : power.batteryPercent == null
      ? 'On battery'
      : `On battery at ${power.batteryPercent}%`
  if (power.keepingAwake) return `${source}, and kept awake.`
  if (!power.onAc && power.batteryPercent != null)
    return `${source}, below ${floor}%, so this Mac may sleep.`
  return `${source}.`
}

/** The dark modules of a QR code as one SVG path, a unit square each. */
export function qrPath(rows: boolean[][]): string {
  let path = ''
  rows.forEach((row, y) => {
    row.forEach((dark, x) => {
      if (dark) path += `M${x} ${y}h1v1h-1z`
    })
  })
  return path
}
