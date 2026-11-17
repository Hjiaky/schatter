// Copies the client build next to main.js, then packs it for the current platform.
import { spawnSync } from 'node:child_process';
import { cpSync, existsSync, rmSync } from 'node:fs';

const src = new URL('../client/dist', import.meta.url);
const dst = new URL('client', import.meta.url);
if (!existsSync(src)) {
  console.error('client/dist is missing: run `pnpm --dir client build` first');
  process.exit(1);
}
rmSync(dst, { recursive: true, force: true });
cpSync(src, dst, { recursive: true });

// shell: npm's .cmd shim on Windows cannot be spawned without one
const r = spawnSync('npx', ['electron-builder'], { cwd: import.meta.dirname, stdio: 'inherit', shell: process.platform === 'win32' });
process.exit(r.status ?? 1);
