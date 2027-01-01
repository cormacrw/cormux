import { describe, expect, it } from 'vitest'
import { groupBy } from './group-by'

describe('groupBy', () => {
  it('keeps each group in the order its items came in', () => {
    const rows = [
      { id: 'a', owner: 'x' },
      { id: 'b', owner: 'y' },
      { id: 'c', owner: 'x' },
    ]
    const groups = groupBy(rows, (row) => row.owner)
    expect(groups.get('x')?.map((row) => row.id)).toEqual(['a', 'c'])
    expect(groups.get('y')?.map((row) => row.id)).toEqual(['b'])
  })

  it('leaves out an item with no key', () => {
    const rows = [{ parent: null }, { parent: undefined }, { parent: 'p' }]
    expect([...groupBy(rows, (row) => row.parent).keys()]).toEqual(['p'])
  })
})
