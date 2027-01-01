import { describe, expect, it } from 'vitest'
import {
  routeIsLive,
  windowTitle,
  type Route,
  type RouteLookups,
} from './route'

const named =
  (names: Record<string, string>) =>
  (id: string): string | undefined =>
    names[id]

const lookups: RouteLookups = {
  workspace: named({ 'ws-1': 'Auth session timeout' }),
  repo: named({ 'my-app': 'my-app' }),
}

const nothing: RouteLookups = {
  workspace: () => undefined,
  repo: () => undefined,
}

describe('routeIsLive', () => {
  it('keeps a route whose workspace or repo still exists', () => {
    const routes: Route[] = [
      { view: 'workspace', workspaceId: 'ws-1', threadId: null },
      { view: 'repo', repoId: 'my-app' },
      { view: 'settings', section: 'repos' },
      { view: 'newThread' },
    ]
    for (const route of routes) expect(routeIsLive(route, lookups)).toBe(true)
  })

  it('drops a route once the thing it shows is gone', () => {
    const gone: Route[] = [
      { view: 'workspace', workspaceId: 'ws-torn-down', threadId: 'th-1' },
      { view: 'repo', repoId: 'removed' },
    ]
    for (const route of gone) expect(routeIsLive(route, lookups)).toBe(false)
  })
})

describe('windowTitle', () => {
  it('titles the new thread page and Settings', () => {
    expect(windowTitle({ view: 'newThread' }, lookups)).toBe(
      'Cormux · New thread',
    )
    expect(windowTitle({ view: 'settings', section: 'repos' }, lookups)).toBe(
      'Cormux · Settings',
    )
  })

  it('names dev builds in the title', () => {
    expect(windowTitle({ view: 'newThread' }, lookups, 'Cormux Dev')).toBe(
      'Cormux Dev · New thread',
    )
  })

  it('titles an open workspace or repo by name, else by id', () => {
    const workspace: Route = {
      view: 'workspace',
      workspaceId: 'ws-1',
      threadId: null,
    }
    expect(windowTitle(workspace, lookups)).toBe(
      'Cormux · Auth session timeout',
    )
    expect(windowTitle(workspace, nothing)).toBe('Cormux · ws-1')
    expect(windowTitle({ view: 'repo', repoId: 'my-app' }, lookups)).toBe(
      'Cormux · my-app',
    )
  })
})
