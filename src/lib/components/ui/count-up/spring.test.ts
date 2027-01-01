import { describe, expect, it } from 'vitest'
import { springCurve } from './spring'

// The count-up's spring at `duration` 1 (ChangeCounts' setting): motion 13.5's own values for
// the same physics, which this replaced. Checked against motion-dom's generator at every ms.
const physics = { damping: 60, stiffness: 100 }

describe('springCurve', () => {
  it("moves as motion's spring did", () => {
    const at = springCurve(5, 240, physics)
    expect(at(0).value).toBe(5)
    expect(at(300).value).toBeCloseTo(95.28792, 4)
    const down = springCurve(240, 5, physics)
    expect(down(300).value).toBeCloseTo(149.71208, 4)
    expect(springCurve(0, 1, physics)(300).value).toBeCloseTo(0.384204, 5)
  })

  it('comes to rest when motion said it had, exactly on the target', () => {
    const settle = (from: number, to: number) => {
      const at = springCurve(from, to, physics)
      let t = 0
      while (!at(t).done) t++
      return { t, value: at(t).value }
    }
    expect(settle(5, 240)).toEqual({ t: 3604, value: 240 })
    expect(settle(0, 1)).toEqual({ t: 3106, value: 1 })
    expect(settle(0, 12)).toEqual({ t: 1870, value: 12 })
  })

  it('never overshoots, as a spring this damped does not', () => {
    const at = springCurve(0, 100, physics)
    for (let t = 0; t < 4000; t += 10)
      expect(at(t).value).toBeLessThanOrEqual(100)
  })
})
