import { defineConfig } from 'vitest/config';
import { svelte } from '@sveltejs/vite-plugin-svelte';

export default defineConfig({
  plugins: [svelte()],
  test: {
    environment: 'jsdom',
    globals: true,
    setupFiles: ['./src/tests/setup.js'],
    exclude: ['e2e/**', 'node_modules/**'],
    // A test that renders whole screens takes a second alone, and more than the default five beside a compilation: a
    // time limit ends what hangs, it does not judge the speed of the machine.
    testTimeout: 60_000,
  },
  resolve: {
    conditions: ['browser'],
  },
});
