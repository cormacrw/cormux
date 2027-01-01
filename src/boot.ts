// Vite drops this branch from production builds, so the harness and its fixtures never ship.
// `pnpm build:e2e` keeps it, for profiling the production build in Playwright.
if (import.meta.env.DEV || import.meta.env.VITE_E2E_HARNESS === '1') {
  const { installBrowserHarness } = await import('./lib/dev/browser-harness')
  installBrowserHarness()
}
await import('./main')
