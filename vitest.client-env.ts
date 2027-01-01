import type { EnvironmentReturn } from 'vitest/runtime'

/**
 * Node globals, but modules transformed for the client: Svelte compiles `.svelte.ts` runes for
 * the browser, so `$effect` runs and a test can count what re-derives. No DOM.
 */
export default {
  name: 'svelte-client',
  viteEnvironment: 'client',
  setup: (): EnvironmentReturn => ({ teardown: () => {} }),
}
