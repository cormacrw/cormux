import { defineConfig, devices } from '@playwright/test'

// Parallel worktrees each need their own server: one on 1420 would answer for all of them.
const port = Number(process.env.E2E_PORT ?? 1420)
const url = `http://127.0.0.1:${port}`

// `E2E_PROD=1` (`pnpm test:e2e:perf`) runs against a production build with the harness kept
// in (`pnpm build:e2e`), in Chromium and WebKit: timing and jank checks mean little against
// `pnpm dev`, whose Svelte debug runtime swamps the numbers.
const prod = process.env.E2E_PROD === '1'

export default defineConfig({
  testDir: './e2e',
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 1 : 0,
  workers: process.env.CI ? 1 : undefined,
  reporter: process.env.CI ? 'github' : 'list',
  use: {
    baseURL: url,
    trace: 'on-first-retry',
    colorScheme: 'dark',
    viewport: { width: 1280, height: 800 },
  },
  webServer: prod
    ? {
        command: `pnpm build:e2e && pnpm exec vite preview --outDir dist-e2e --host 127.0.0.1 --port ${port} --strictPort`,
        url,
        // A dev server already on the port would be profiled instead, so never reuse one.
        reuseExistingServer: false,
        timeout: 180_000,
      }
    : {
        command: `pnpm dev --host 127.0.0.1 --port ${port}`,
        url,
        reuseExistingServer: !process.env.CI,
        timeout: 60_000,
      },
  projects: prod
    ? [
        { name: 'chromium', use: { ...devices['Desktop Chrome'] } },
        { name: 'webkit', use: { ...devices['Desktop Safari'] } },
      ]
    : [{ name: 'chromium', use: { ...devices['Desktop Chrome'] } }],
})
