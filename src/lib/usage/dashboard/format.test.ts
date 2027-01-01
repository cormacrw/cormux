import { describe, expect, it } from 'vitest'
import {
  byEffort,
  foldTail,
  formatCost,
  formatCount,
  formatDuration,
  formatShare,
  niceTicks,
} from './format'

describe('usage formatting', () => {
  it('writes counts in full under 10,000, then compact', () => {
    expect(formatCount(1284)).toBe('1,284')
    expect(formatCount(12_940)).toBe('12.9K')
    expect(formatCount(4_200_000)).toBe('4.2M')
  })

  it('writes cost in dollars and cents', () => {
    expect(formatCost(0.4)).toBe('$0.40')
    expect(formatCost(1234.5)).toBe('$1,234.50')
  })

  it('writes durations in their two biggest units', () => {
    expect(formatDuration(42_000)).toBe('42s')
    expect(formatDuration(12 * 60_000)).toBe('12m')
    expect(formatDuration(3 * 3_600_000 + 5 * 60_000)).toBe('3h 05m')
    expect(formatDuration(52 * 3_600_000)).toBe('2d 4h')
  })

  it('rounds shares, keeping a sliver from reading as nothing', () => {
    expect(formatShare(46, 100)).toBe('46%')
    expect(formatShare(1, 400)).toBe('<1%')
    expect(formatShare(0, 0)).toBe('0%')
  })
})

describe('usage splits', () => {
  const slice = (name: string, count: number) => ({
    name,
    count,
    tokens: count,
  })

  it('folds the tail into Other', () => {
    const folded = foldTail(
      [slice('a', 5), slice('b', 3), slice('c', 2), slice('d', 1)],
      2,
    )
    expect(folded).toEqual([slice('a', 5), slice('b', 3), slice('Other', 3)])
  })

  it('orders efforts from least to most', () => {
    const ordered = byEffort([
      slice('high', 9),
      slice('default', 3),
      slice('low', 1),
      slice('xhigh', 2),
    ])
    expect(ordered.map((s) => s.name)).toEqual([
      'default',
      'low',
      'high',
      'xhigh',
    ])
  })

  it('picks round ticks that reach the top value', () => {
    expect(niceTicks(1000)).toEqual([0, 250, 500, 750, 1000])
    expect(niceTicks(37)).toEqual([0, 10, 20, 30, 40])
    expect(niceTicks(0)).toEqual([0, 1])
  })
})
