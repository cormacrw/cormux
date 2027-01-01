import { startSync } from './lib/core/sync'

// Vite drops this branch from production builds, so the harness and its fixtures never ship.
// `pnpm build:e2e` keeps it, for profiling the production build in Playwright.
if (import.meta.env.DEV || import.meta.env.VITE_E2E_HARNESS === '1') {
  const { installBrowserHarness } = await import('./lib/dev/browser-harness')
  installBrowserHarness()
}
// The first snapshot is read while the app's code loads, not after it mounts.
startSync()
await import('./main')
