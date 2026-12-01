// Starts the app with --auto and fails unless every CHECK line is ok.
import { spawn } from 'node:child_process';
import { readFileSync } from 'node:fs';

// The server's CSP, joined the way rustc joins the string literal (a trailing `\` eats the newline and indent).
const rs = readFileSync(new URL('../server/src/web.rs', import.meta.url), 'utf8');
const csp = rs.match(/const CSP: &str = "((?:[^"\\]|\\.|\\\n)*)"/)[1].replace(/\\\n\s*/g, '');

const names = ['origin', 'bridge', 'ipc-sender', 'permission', 'booted', 'gpu-encoding', 'fullscreen', 'sources', 'share-audio', 'navigation', 'csp', 'single', 'tray', 'words', 'keys', 'keys-refused', 'key-event', 'keys-rule', 'notify', 'flash', 'update', 'close'];
// The window needs a display: CI gives it one with xvfb-run, locally it opens briefly.
// (Not --ozone-platform=headless: GTK ends the app there for want of a display.)
// --no-sandbox: ubuntu-latest forbids the unprivileged user namespaces Electron's sandbox needs.
const args = ['.', '--auto', ...(process.env.CI ? ['--no-sandbox'] : [])];
const child = spawn('node_modules/.bin/electron', args, {
  cwd: import.meta.dirname,
  env: { ...process.env, SCHATTER_CSP: csp },
});
let out = '';
child.stdout.on('data', (d) => (out += d));
child.stderr.on('data', (d) => (out += d));
const kill = setTimeout(() => child.kill(), 60_000);
child.on('close', (code) => {
  clearTimeout(kill);
  const lines = out.split('\n').filter((l) => l.startsWith('CHECK '));
  console.log(lines.join('\n'));
  const bad = names.filter((n) => !lines.includes(`CHECK ${n} ok`));
  if (bad.length || code !== 0) {
    console.error(`failed: ${bad.join(', ') || 'exit ' + code}`);
    if (!lines.length) console.error(out.split('\n').slice(-15).join('\n'));
    process.exit(1);
  }
});
