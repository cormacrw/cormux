import { fileURLToPath } from 'node:url'
import { svelte } from '@sveltejs/vite-plugin-svelte'
import { defineConfig } from 'vitest/config'

const alias = {
  $lib: fileURLToPath(new URL('./src/lib', import.meta.url)),
}

export default defineConfig({
  // Compiles the runes in `.svelte.ts` stores, so a test can import a module that reads them.
  plugins: [svelte()],
  resolve: { alias },
  test: {
    environment: 'node',
    projects: [
      {
        extends: true,
        test: {
          name: 'unit',
          include: ['src/**/*.test.ts'],
          exclude: ['src/**/*.svelte.test.ts'],
        },
      },
      {
        // Svelte's client runtime, so `$effect` runs and a test can count what re-derives.
        extends: true,
        resolve: { conditions: ['browser'] },
        test: {
          name: 'runes',
          include: ['src/**/*.svelte.test.ts'],
          environment: './vitest.client-env.ts',
        },
      },
    ],
  },
})
