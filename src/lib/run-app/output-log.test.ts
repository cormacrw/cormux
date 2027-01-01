import { describe, expect, it } from 'vitest'
import type { LogEntry } from '$lib/ipc/bindings'
import {
  OUTPUT_LINE_CAP,
  appendOutputLines,
  classifyOutputLine,
  outputLineText,
  queueOutputLine,
  type OutputLine,
} from './output-log'

const output = (text: string): LogEntry => ({ kind: 'output', text })

describe('classifyOutputLine', () => {
  it("styles Cormux's own lines by kind", () => {
    expect(classifyOutputLine({ kind: 'command', text: 'pnpm dev' })).toBe(
      'cmd',
    )
    expect(classifyOutputLine({ kind: 'marker', text: 'App stopped' })).toBe(
      'sep',
    )
    expect(classifyOutputLine({ kind: 'interrupt', text: '^C' })).toBe('dim')
    expect(
      classifyOutputLine({ kind: 'warning', text: 'Port 8000 is taken' }),
    ).toBe('warn')
  })

  it('reads what dev tools print', () => {
    expect(
      classifyOutputLine(output('Port 5173 is in use, trying another one...')),
    ).toBe('warn')
    expect(classifyOutputLine(output('VITE v5.4.8  ready in 612 ms'))).toBe(
      'ok',
    )
    expect(classifyOutputLine(output('> not a command we ran'))).toBe('out')
    expect(classifyOutputLine(output('  '))).toBe('blank')
  })
})

describe('outputLineText', () => {
  it('draws a marker as a rule', () => {
    expect(outputLineText({ kind: 'marker', text: 'Worktree ready' })).toBe(
      '──── Worktree ready ────',
    )
  })
})

describe('appendOutputLines', () => {
  it('keeps the newest lines up to the cap', () => {
    const line = (id: number) => ({ id, ...output(`${id}`) })
    const old = Array.from({ length: OUTPUT_LINE_CAP }, (_, id) => line(id))
    const next = appendOutputLines(old, [line(OUTPUT_LINE_CAP)])
    expect(next).toHaveLength(OUTPUT_LINE_CAP)
    expect(next[0]?.id).toBe(1)
    expect(next.at(-1)?.id).toBe(OUTPUT_LINE_CAP)
  })
})

describe('queueOutputLine', () => {
  const line = (id: number): OutputLine => ({ id, ...output(`${id}`) })

  it('holds a bounded queue however much arrives while the log is hidden', () => {
    const pending: OutputLine[] = []
    for (let id = 0; id < OUTPUT_LINE_CAP * 7 + 3; id += 1) {
      queueOutputLine(pending, line(id))
      expect(pending.length).toBeLessThan(OUTPUT_LINE_CAP * 2)
    }
  })

  it('shows the same lines as keeping only the newest, at any count', () => {
    for (const count of [
      0,
      1,
      OUTPUT_LINE_CAP,
      OUTPUT_LINE_CAP * 2 - 1,
      OUTPUT_LINE_CAP * 2,
      2345,
    ]) {
      const old = [line(-2), line(-1)]
      const pending: OutputLine[] = []
      const all: OutputLine[] = []
      for (let id = 0; id < count; id += 1) {
        queueOutputLine(pending, line(id))
        all.push(line(id))
      }
      expect(appendOutputLines(old, pending)).toEqual(
        [...old, ...all].slice(-OUTPUT_LINE_CAP),
      )
    }
  })
})
