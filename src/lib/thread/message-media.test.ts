import { describe, expect, it } from 'vitest'
import type { MessageMedia } from '$lib/ipc/bindings'
import { textBesideMedia } from './message-media'

const image = (name: string): MessageMedia => ({
  kind: 'image',
  name,
  path: `/media/${name}`,
})

describe('textBesideMedia', () => {
  it('drops the line when every attachment is a thumbnail', () => {
    expect(
      textBesideMedia('Fix this\n\nAttached: shot.png', [image('shot.png')]),
    ).toBe('Fix this')
  })

  it('keeps the files that are not media named', () => {
    expect(
      textBesideMedia('Look\n\nAttached: shot.png, notes.txt', [
        image('shot.png'),
      ]),
    ).toBe('Look\n\nAttached: notes.txt')
  })

  it('leaves a message of only media empty', () => {
    expect(
      textBesideMedia('Attached: a.png, b.mp4', [
        image('a.png'),
        { kind: 'video', name: 'b.mp4', path: '/media/b.mp4' },
      ]),
    ).toBe('')
  })

  it('leaves text alone without media, or without the core’s line', () => {
    expect(textBesideMedia('Attached: a.png', [])).toBe('Attached: a.png')
    expect(textBesideMedia('I said Attached: a.png', [image('a.png')])).toBe(
      'I said Attached: a.png',
    )
    expect(textBesideMedia('Attached: a.png\nmore', [image('a.png')])).toBe(
      'Attached: a.png\nmore',
    )
  })
})
