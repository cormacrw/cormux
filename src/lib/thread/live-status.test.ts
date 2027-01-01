import { describe, expect, it } from 'vitest'
import { progressReplyIds } from './live-status'
import type { TimelineItem } from './timeline-types'

const user = (id: string): TimelineItem => ({
  kind: 'user',
  id,
  text: 'go',
  seq: 0,
  atMs: 0,
})
const reply = (id: string): TimelineItem => ({
  kind: 'reply',
  id,
  text: 'text',
  seq: 0,
  atMs: 0,
})
const run = (id: string): TimelineItem => ({
  kind: 'toolRun',
  id,
  steps: [],
  seq: 0,
})
const worked = (id: string): TimelineItem => ({
  kind: 'worked',
  id,
  startedAtMs: 0,
  seq: 0,
  atMs: 0,
})

describe('progressReplyIds', () => {
  it('marks replies followed by tools in their turn, not the answer', () => {
    const items = [
      user('u1'),
      reply('r1'),
      run('t1'),
      reply('r2'),
      run('t2'),
      reply('answer'),
      worked('w1'),
    ]
    expect([...progressReplyIds(items)]).toEqual(['r2', 'r1'])
  })

  it('keeps the reply being written full strength until a tool follows it', () => {
    expect(progressReplyIds([user('u1'), run('t1'), reply('r1')]).size).toBe(0)
    expect([
      ...progressReplyIds([user('u1'), run('t1'), reply('r1'), run('t2')]),
    ]).toEqual(['r1'])
  })

  it('does not reach across turns', () => {
    const items = [
      user('u1'),
      reply('answer'),
      worked('w1'),
      user('u2'),
      run('t1'),
    ]
    expect(progressReplyIds(items).size).toBe(0)
  })
})
