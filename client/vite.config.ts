import { defineConfig, loadEnv } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

// `SCHATTER_DEV_SERVER=http://host:port pnpm dev` points the dev proxy elsewhere.
export default defineConfig(({ mode }) => {
  const env = loadEnv(mode, '.', 'SCHATTER_');
  const server = env.SCHATTER_DEV_SERVER ?? 'http://localhost:4747';
  return {
  plugins: [svelte()],
  base: '/',
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    target: 'es2022',
    sourcemap: false,
  },
  server: {
    proxy: {
      '/ws': { target: server, ws: true, changeOrigin: false },
      '/api': { target: server, changeOrigin: false },
    },
  },
  };
});
