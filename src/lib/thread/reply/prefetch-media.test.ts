import { describe, expect, it, vi } from 'vitest'
import type { TimelineItem } from '../timeline-types'

vi.mock('$lib/ipc', () => ({ commands: {} }))
vi.mock('@tauri-apps/api/core', () => ({
  convertFileSrc: (path: string) => path,
}))

const { prefetchThreadMedia } = await import('./prefetch-media')

const reply = (id: string, text: string): TimelineItem => ({
  kind: 'reply',
  id,
  text,
  seq: 1,
  atMs: 5_000,
})

describe('prefetchThreadMedia', () => {
  it('resolves each finished reply’s media once, and skips the one still typing', () => {
    const resolve = vi.fn(() => Promise.resolve(null))
    const done = reply(
      'r1',
      'Here:\n\n![After](/tmp/a.png)\n\n[Flow](/tmp/f.webm)',
    )
    const typing = reply('r2', '![Half](/tmp/b.png)')
    const user: TimelineItem = {
      kind: 'user',
      id: 'u1',
      text: '![mine](/tmp/c.png)',
      seq: 1,
      atMs: 0,
    }
    prefetchThreadMedia([user, done, typing], '/wt', 'r2', resolve)
    expect(resolve.mock.calls).toEqual([
      ['/tmp/a.png', '/wt', 5_000],
      ['/tmp/f.webm', '/wt', 5_000],
    ])

    prefetchThreadMedia([user, done, typing], '/wt', null, resolve)
    expect(resolve.mock.calls.slice(2)).toEqual([['/tmp/b.png', '/wt', 5_000]])
  })
})
