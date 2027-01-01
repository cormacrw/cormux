import { describe, expect, it } from 'vitest'
import { badgeColor, badgeLetter } from './repo-badge'

describe('repo badge', () => {
  it('picks the colour the iPhone app picks for the same name', () => {
    // Worked by hand from the Swift: 'a' is 97, % 8 = 1 (indigo); "my-app" sums to 18048, % 8 = 0 (teal).
    expect(badgeColor('a')).toBe('#5856d6')
    expect(badgeColor('my-app')).toBe('#30b0c7')
    expect(badgeColor('cormux')).not.toBe(badgeColor('web'))
    expect(badgeColor('')).toBe('#30b0c7')
  })

  it('shows the first character upper-cased', () => {
    expect(badgeLetter('cormux')).toBe('C')
    expect(badgeLetter('ébène')).toBe('É')
    expect(badgeLetter('')).toBe('')
  })
})
