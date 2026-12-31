/// <reference types="vitest/config" />
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

// In development the studio talks to a running npc-client (its API).
export default defineConfig({
  plugins: [react()],
  // Relative: the studio is at the root of a player's client, under a path in the cluster (/studio-pnj/).
  base: './',
  server: { proxy: { '/api': 'http://127.0.0.1:9500' } },
  build: { outDir: 'dist', emptyOutDir: true, chunkSizeWarningLimit: 1200 },
  test: { setupFiles: ['src/test-setup.ts'] },
});
