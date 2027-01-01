import { beforeEach, describe, expect, it, vi } from 'vitest'

const resolveThreadMedia = vi.fn()

vi.mock('$lib/ipc', () => ({ commands: { resolveThreadMedia } }))
vi.mock('@tauri-apps/api/core', () => ({
  convertFileSrc: (path: string) => `asset://${path}`,
}))

const { resolveLocalMedia, resolvedMediaNow } = await import('./resolve-media')

const shot = {
  status: 'ok',
  data: {
    kind: 'image',
    name: 'shot.png',
    path: '/media/shot.png',
    previewUrl: null,
    width: 1600,
    height: 1000,
  },
}

describe('resolveLocalMedia', () => {
  beforeEach(() => {
    resolveThreadMedia.mockReset()
    vi.spyOn(console, 'warn').mockImplementation(() => {})
  })

  it('resolves a file once, then answers from the cache', async () => {
    resolveThreadMedia.mockResolvedValue(shot)
    const first = await resolveLocalMedia('shot.png', '/wt-a')
    const again = await resolveLocalMedia('shot.png', '/wt-a')
    expect(first).toEqual({
      kind: 'image',
      name: 'shot.png',
      url: 'asset:///media/shot.png',
      width: 1600,
      height: 1000,
    })
    expect(again).toBe(first)
    // Once resolved, a remount gets it without waiting, so it draws at its size at once.
    expect(resolvedMediaNow('shot.png', '/wt-a')).toBe(first)
    expect(resolvedMediaNow('shot.png', '/wt-b')).toBeUndefined()
    expect(resolveThreadMedia).toHaveBeenCalledTimes(1)
  })

  it('resolves one path separately for each reply, as of when it was written', async () => {
    resolveThreadMedia.mockResolvedValue(shot)
    await resolveLocalMedia('same.png', '/wt-a', 1_000)
    await resolveLocalMedia('same.png', '/wt-a', 2_000)
    await resolveLocalMedia('same.png', '/wt-a', 1_000)
    expect(resolveThreadMedia.mock.calls).toEqual([
      ['same.png', '/wt-a', 1_000],
      ['same.png', '/wt-a', 2_000],
    ])
    expect(resolvedMediaNow('same.png', '/wt-a', 2_000)).toBeDefined()
    expect(resolvedMediaNow('same.png', '/wt-a')).toBeUndefined()
  })

  it('asks again after a failure instead of keeping it for the session', async () => {
    resolveThreadMedia
      .mockResolvedValueOnce({
        status: 'error',
        error: { kind: 'Io', message: 'busy' },
      })
      .mockRejectedValueOnce(new Error('ipc closed'))
      .mockResolvedValueOnce(shot)
    expect(await resolveLocalMedia('late.png', '/wt-b')).toBeNull()
    expect(await resolveLocalMedia('late.png', '/wt-b')).toBeNull()
    expect(await resolveLocalMedia('late.png', '/wt-b')).not.toBeNull()
    expect(resolveThreadMedia).toHaveBeenCalledTimes(3)
    expect(console.warn).toHaveBeenCalledTimes(2)
  })
})
