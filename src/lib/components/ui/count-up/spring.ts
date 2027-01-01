/**
 * A spring from `from` to `to`, as motion's `animate(from, to, { type: 'spring' })` moves a
 * number: the same closed-form solution (mass 1, starting at rest, time in ms) and the same
 * rule for when it has settled. The count-up was motion's only user, so this replaces it.
 */
export function springCurve(
  from: number,
  to: number,
  { stiffness, damping }: { stiffness: number; damping: number },
) {
  const delta = to - from
  const ratio = damping / (2 * Math.sqrt(stiffness))
  const freq = Math.sqrt(stiffness) / 1000
  const decay = ratio * freq
  // Smaller thresholds for a small range, as motion picks them.
  const granular = Math.abs(delta) < 5
  const restSpeed = granular ? 0.01 : 2
  const restDelta = granular ? 0.005 : 0.5

  let position: (t: number) => number
  let velocity: (t: number) => number
  if (ratio < 1) {
    const angular = freq * Math.sqrt(1 - ratio * ratio)
    const a = (decay * delta) / angular
    position = (t) =>
      to -
      Math.exp(-decay * t) *
        (a * Math.sin(angular * t) + delta * Math.cos(angular * t))
    velocity = (t) =>
      Math.exp(-decay * t) *
      ((decay * a + delta * angular) * Math.sin(angular * t) +
        (decay * delta - a * angular) * Math.cos(angular * t))
  } else if (ratio === 1) {
    position = (t) => to - Math.exp(-freq * t) * (delta + freq * delta * t)
    velocity = (t) => Math.exp(-freq * t) * freq * freq * delta * t
  } else {
    const damped = freq * Math.sqrt(ratio * ratio - 1)
    const slow = decay - damped
    const fast = decay + damped
    // Past this both terms decay at the damping rate, as motion has it.
    const limit = 300 / damped
    const decayAt = (rate: number, t: number) =>
      Math.exp(t > limit ? -rate * limit - decay * (t - limit) : -rate * t)
    const p = (decay * delta) / damped
    const s = (delta + p) / 2
    const f = (delta - p) / 2
    position = (t) => to - s * decayAt(slow, t) - f * decayAt(fast, t)
    velocity = (t) => slow * s * decayAt(slow, t) + fast * f * decayAt(fast, t)
  }

  /** Where the spring is `t` ms in, and whether it has come to rest (at `to` exactly). */
  return (t: number): { value: number; done: boolean } => {
    const value = position(t)
    const done =
      Math.abs(velocity(t) * 1000) <= restSpeed &&
      Math.abs(to - value) <= restDelta
    return { value: done ? to : value, done }
  }
}

/** Runs the spring on animation frames; `finished` resolves when it settles or is stopped. */
export function animateSpring(
  from: number,
  to: number,
  options: {
    stiffness: number
    damping: number
    onUpdate: (value: number) => void
  },
): { stop: () => void; finished: Promise<void> } {
  const at = springCurve(from, to, options)
  let frame = 0
  let start: number | undefined
  let settle!: () => void
  const finished = new Promise<void>((resolve) => (settle = resolve))
  const step = (now: number) => {
    start ??= now
    const { value, done } = at(Math.round(now - start))
    options.onUpdate(value)
    if (done) settle()
    else frame = requestAnimationFrame(step)
  }
  frame = requestAnimationFrame(step)
  return {
    stop: () => {
      cancelAnimationFrame(frame)
      settle()
    },
    finished,
  }
}
