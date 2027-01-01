import { describe, expect, it } from 'vitest'
import { estimateRowHeight } from './row-estimate'
import type { TimelineRow } from './timeline-types'

const reply = (text: string): TimelineRow => ({
  kind: 'item',
  item: { kind: 'reply', id: text, text, seq: 1, atMs: 0 },
})

describe('estimateRowHeight', () => {
  it('grows with the text a reply holds', () => {
    const short = estimateRowHeight(reply('Done.'))
    const long = estimateRowHeight(reply('word '.repeat(200)))
    expect(long).toBeGreaterThan(short + 150)
  })

  it('counts the room screenshots and recordings take', () => {
    const plain = estimateRowHeight(reply('Here it is.'))
    const shot = estimateRowHeight(reply('Here it is.\n\n![After](/tmp/a.png)'))
    const both = estimateRowHeight(
      reply('Here.\n\n![After](/tmp/a.png)\n\n[Flow](/tmp/flow.webm)'),
    )
    expect(shot - plain).toBeGreaterThanOrEqual(350)
    expect(both - shot).toBeGreaterThanOrEqual(350)
    // A link to a page is prose, not media.
    expect(estimateRowHeight(reply('See [the docs](https://x.dev/a)'))).toBe(
      estimateRowHeight(reply('See [the docs](https://x.dev/b)')),
    )
  })

  it('keeps a speaker line and a folded thought small', () => {
    expect(
      estimateRowHeight({
        kind: 'speaker',
        id: 's',
        model: 'Fable 5.2',
        seq: 1,
        atMs: 0,
      }),
    ).toBeLessThan(40)
    expect(
      estimateRowHeight({
        kind: 'item',
        item: {
          kind: 'thought',
          id: 't',
          text: 'x'.repeat(5000),
          seq: 1,
          atMs: 0,
        },
      }),
    ).toBeLessThan(60)
  })
})
