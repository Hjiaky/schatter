// Starts a packaged desktop app (the AppImage, or the installed Schatter.exe)
// once and fails unless it is still running after 20 seconds: what users get
// starts, not just the unpacked source that desktop/check.mjs starts.
//
//   node .github/scripts/packaged-start.mjs <executable> [args…]
//
// The app's own --auto checks are not run here: started packaged, they did not
// finish (docs/review/fixes/13-ci-build.md, R20-15).
import { spawn, spawnSync } from 'node:child_process';

const [exe, ...args] = process.argv.slice(2);
if (!exe) {
  console.error('usage: packaged-start.mjs <executable> [args…]');
  process.exit(2);
}
const windows = process.platform === 'win32';
// Its own process group, so that the app and every process it started can be ended together.
const child = spawn(exe, args, { detached: !windows, stdio: ['ignore', 'pipe', 'pipe'] });
let out = '';
child.stdout.on('data', (d) => (out += d));
child.stderr.on('data', (d) => (out += d));
let exited = null;
child.on('exit', (code, signal) => (exited = `exit ${code ?? signal}`));
child.on('error', (e) => (exited = `could not start: ${e.message}`));

setTimeout(() => {
  if (exited) {
    console.error(`${exe} ended within 20 s (${exited}):\n${out.split('\n').slice(-30).join('\n')}`);
    process.exit(1);
  }
  console.log(`${exe} is running after 20 s`);
  if (windows) spawnSync('taskkill', ['/PID', String(child.pid), '/T', '/F']);
  else process.kill(-child.pid, 'SIGTERM');
  process.exit(0);
}, 20_000);
