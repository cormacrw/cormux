import { describe, expect, it, vi } from 'vitest'

// The first load fails (a chunk that didn't arrive); the next one works.
const loads = vi.hoisted(() => ({ count: 0 }))
vi.mock('katex/dist/katex.min.css', () => ({}))
vi.mock('katex', () => {
  loads.count += 1
  if (loads.count === 1) throw new Error('chunk failed to load')
  return {
    default: { renderToString: (tex: string) => `<span>${tex}</span>` },
  }
})

describe('renderMath', () => {
  it('tries loading KaTeX again after a failed load', async () => {
    const { mathNow, renderMath } = await import('./render-math')
    await expect(renderMath('x^2', true)).rejects.toThrow()
    expect(mathNow('x^2', true)).toBeNull()
    await expect(renderMath('x^2', true)).resolves.toBe('<span>x^2</span>')
    expect(mathNow('y', false)).toBe('<span>y</span>')
  })
})
