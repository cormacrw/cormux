import { repos } from '$lib/state/repos.svelte'
import { expandRepoAliases } from './repo-aliases'

/** What a message says to the agent: `@repo` as the repo's folder. */
export function expandMessage(text: string): string {
  return expandRepoAliases(text, repos.items)
}
