import { afterEach, describe, expect, it, vi } from 'vitest'
import { countFormatter } from './format'

// What the component did before, building a formatter for each value.
function formatOnce(value: number, decimals: number, separator: string) {
  const formatted = Intl.NumberFormat('en-US', {
    useGrouping: !!separator,
    minimumFractionDigits: decimals,
    maximumFractionDigits: decimals,
  }).format(value)
  return separator ? formatted.replace(/,/g, separator) : formatted
}

describe('countFormatter', () => {
  afterEach(() => vi.restoreAllMocks())

  it('formats as building a formatter per value did', () => {
    const values = [0, 1, 7.5, 12.345, 999.999, 1234, 1234567.891, -42.1]
    for (const decimals of [0, 1, 2, 3]) {
      for (const separator of ['', ',', ' ', '.']) {
        const format = countFormatter(decimals, separator)
        for (const value of values) {
          expect(format(value)).toBe(formatOnce(value, decimals, separator))
        }
      }
    }
  })

  it('builds one Intl.NumberFormat for a whole count', () => {
    const built = vi.spyOn(Intl, 'NumberFormat')
    const format = countFormatter(0, '')
    for (let frame = 0; frame < 120; frame += 1) format(frame * 3.7)
    expect(built).toHaveBeenCalledTimes(1)
  })
})
