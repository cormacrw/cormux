import { openWorkspace, openWorkspaceThread } from '$lib/nav/open'
import type { ToastPayload } from './toast-payload'

export type ToastTarget = Pick<ToastPayload, 'workspaceId' | 'threadId'>

export function hasToastTarget(target: ToastTarget): boolean {
  return Boolean(target.workspaceId)
}

export function openToastTarget(target: ToastTarget) {
  const { workspaceId, threadId } = target
  if (!workspaceId) return
  if (threadId) openWorkspaceThread(workspaceId, threadId)
  else openWorkspace(workspaceId)
}
