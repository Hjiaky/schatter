// The client has no Node types; these two imports are all of Node it uses.
// @ts-ignore
import { execSync } from 'node:child_process';
// @ts-ignore
import { readFileSync } from 'node:fs';
import { defineConfig, loadEnv } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

/**
 * Which build this is: the commit. `git archive` writes it into `build-id`
 * (`.gitattributes`), a checkout asks git, and a build with neither (Docker)
 * is told apart by its time.
 */
function buildId(): string {
  const sources = [
    () => readFileSync('build-id', 'utf8'),
    () => execSync('git rev-parse --short HEAD', { stdio: ['ignore', 'pipe', 'ignore'] }).toString(),
  ];
  for (const read of sources) {
    try {
      const id = read().trim();
      if (id && !id.includes('$')) return id;
    } catch {
      /* the next source */
    }
  }
  return new Date().toISOString().slice(0, 16).replace(/\D/g, '');
}

// `SCHATTER_DEV_SERVER=http://host:port pnpm dev` points the dev proxy elsewhere.
export default defineConfig(({ mode }) => {
  const env = loadEnv(mode, '.', 'SCHATTER_');
  const server = env.SCHATTER_DEV_SERVER ?? 'http://localhost:4747';
  const build = buildId();
  return {
  plugins: [
    svelte(),
    // The server reads this file to say which client it serves (`web.rs`).
    { name: 'build-id', generateBundle() { this.emitFile({ type: 'asset', fileName: 'build.txt', source: build }); } },
  ],
  define: {
    __APP_VERSION__: JSON.stringify(JSON.parse(readFileSync('package.json', 'utf8')).version),
    __APP_BUILD__: JSON.stringify(build),
    // Where the source of this client and its server is, shown under Settings → About. Whoever
    // runs a changed Schatter for others owes them its source (AGPL, section 13) and names
    // theirs here: `SCHATTER_SOURCE=https://… pnpm build`.
    __APP_SOURCE__: JSON.stringify(/^https:\/\//.test(env.SCHATTER_SOURCE ?? '') ? env.SCHATTER_SOURCE : 'https://github.com/hjiaky/schatter'),
  },
  base: '/',
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    target: 'es2022',
    sourcemap: false,
  },
  server: {
    // The patch notes at the top of the repository are bundled (Changelog.svelte).
    fs: { allow: ['.', '../CHANGELOG.md'] },
    proxy: {
      '/ws': { target: server, ws: true, changeOrigin: false },
      '/api': { target: server, changeOrigin: false },
    },
  },
  };
});
