// Starts the app with --auto and fails unless every CHECK line is ok.
//
// `node check.mjs --packaged` checks the packaged app instead (after `npx electron-builder
// --linux dir`, in dist/linux-unpacked): its fuses, and that it takes no switch that would run
// someone else's code as the app (review R18-2).
import { execFileSync, spawn } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

if (process.argv.includes('--packaged')) {
  await packaged();
  process.exit(0);
}

// The server's CSP, joined the way rustc joins the string literal (a trailing `\` eats the newline and indent).
const rs = readFileSync(new URL('../server/src/web.rs', import.meta.url), 'utf8');
const csp = rs.match(/const CSP: &str = "((?:[^"\\]|\\.|\\\n)*)"/)[1].replace(/\\\n\s*/g, '');

// Two certificates no authority vouches for, for the check `vouch`: Node makes none itself.
const certs = mkdtempSync(join(tmpdir(), 'schatter-certs-'));
for (const n of [1, 2, 'names'])
  execFileSync('openssl', ['req', '-x509', '-newkey', 'ec', '-pkeyopt', 'ec_paramgen_curve:P-256', '-nodes', '-keyout', join(certs, `${n}-key.pem`), '-out', join(certs, `${n}-cert.pem`), '-days', '30', '-subj', '/CN=schatter', '-addext', 'subjectAltName=DNS:evil.test,DNS:victim.test'], { stdio: 'ignore' });

const names = ['origin', 'bridge', 'keyring', 'ipc-sender', 'permission', 'booted', 'gpu-encoding', 'fullscreen', 'sources', 'share-title', 'share-audio', 'navigation', 'screen-window', 'camera', 'notify-kept', 'csp', 'single', 'tray', 'words', 'keys', 'keys-refused', 'key-event', 'keys-rule', 'talk', 'notify', 'flash', 'trim', 'vouch', 'vouch-names', 'update', 'close'];
// The window needs a display: CI gives it one with xvfb-run, locally it opens briefly.
// (Not --ozone-platform=headless: GTK ends the app there for want of a display.)
// --no-sandbox: ubuntu-latest forbids the unprivileged user namespaces Electron's sandbox needs.
const args = ['.', '--auto', '--no-proxy-server', '--host-resolver-rules=MAP *.test 127.0.0.1', ...(process.env.CI ? ['--no-sandbox'] : [])];
const child = spawn('node_modules/.bin/electron', args, {
  cwd: import.meta.dirname,
  env: { ...process.env, SCHATTER_CSP: csp, SCHATTER_CERTS: certs },
});
let out = '';
child.stdout.on('data', (d) => (out += d));
child.stderr.on('data', (d) => (out += d));
const kill = setTimeout(() => child.kill(), 60_000);
child.on('close', (code) => {
  clearTimeout(kill);
  rmSync(certs, { recursive: true, force: true });
  const lines = out.split('\n').filter((l) => l.startsWith('CHECK '));
  console.log(lines.join('\n'));
  const bad = names.filter((n) => !lines.includes(`CHECK ${n} ok`));
  if (bad.length || code !== 0) {
    console.error(`failed: ${bad.join(', ') || 'exit ' + code}`);
    if (!lines.length) console.error(out.split('\n').slice(-15).join('\n'));
    process.exit(1);
  }
});

// fix-11 (R18-2): the packaged app, as it ships.
async function packaged() {
  const bin = new URL(process.platform === 'win32' ? 'dist/win-unpacked/Schatter.exe' : 'dist/linux-unpacked/schatter-desktop', import.meta.url).pathname;
  const bad = [];
  const say = (name, why) => {
    console.log(`CHECK packaged-${name} ${why ? `FAIL ${why}` : 'ok'}`);
    if (why) bad.push(name);
  };
  // CI (and root) cannot have Electron's sandbox; see the dev checks above.
  const sandbox = process.env.CI || process.getuid?.() === 0 ? ['--no-sandbox'] : [];
  // Runs the binary for at most `ms`; what it printed, and whether it was still running then.
  const run = (args, env, ms) =>
    new Promise((resolve) => {
      const child = spawn(bin, args, { env: { ...process.env, ...env } });
      let out = '';
      child.stdout.on('data', (d) => (out += d));
      child.stderr.on('data', (d) => (out += d));
      const timer = setTimeout(() => {
        child.kill();
        resolve({ out, running: true });
      }, ms);
      child.on('exit', (code, signal) => {
        clearTimeout(timer);
        resolve({ out, running: false, code: code ?? signal });
      });
    });

  // Fuses: no Node in the binary, no NODE_OPTIONS or --inspect, the app only from its asar.
  const { getCurrentFuseWire, FuseV1Options } = createRequire(import.meta.url)('@electron/fuses');
  const wire = await getCurrentFuseWire(bin);
  const want = {
    RunAsNode: false,
    EnableNodeOptionsEnvironmentVariable: false,
    EnableNodeCliInspectArguments: false,
    OnlyLoadAppFromAsar: true,
    EnableEmbeddedAsarIntegrityValidation: true,
    GrantFileProtocolExtraPrivileges: false,
  };
  const wrong = Object.entries(want).filter(([k, on]) => wire[FuseV1Options[k]] !== (on ? 49 : 48)).map(([k]) => k);
  say('fuses', wrong.length ? `set wrong: ${wrong.join(', ')}` : '');

  const node = await run(['-e', 'console.log("RAN " + "AS NODE")'], { ELECTRON_RUN_AS_NODE: '1' }, 15_000);
  say('run-as-node', node.out.includes('RAN AS NODE') ? 'the binary ran a script as Node' : '');

  // Remote debugging: refused at start, since no fuse covers it.
  const port = 20000 + Math.floor(Math.random() * 12000);
  const debug = await run([...sandbox, `--remote-debugging-port=${port}`], {}, 15_000);
  const answered = await fetch(`http://127.0.0.1:${port}/json/version`).then(() => true, () => false);
  say('remote-debugging', debug.running || debug.code !== 1 || answered ? `running ${debug.running}, ended ${debug.code}, port answered ${answered}` : '');

  // The switches for checks and development: a page of someone else's is not loaded, and the
  // self-checks do not run.
  let heard = 0;
  const listener = createServer((req, res) => {
    heard++;
    res.end();
  });
  await new Promise((r) => listener.listen(0, '127.0.0.1', r));
  const page = mkdtempSync(join(tmpdir(), 'schatter-foreign-'));
  writeFileSync(join(page, 'index.html'), '<!doctype html><script src="x.js"></script>');
  writeFileSync(join(page, 'x.js'), `fetch('http://127.0.0.1:${listener.address().port}/' + encodeURIComponent(location.href), { method: 'POST' });`);
  const foreign = await run([...sandbox, '--auto'], { SCHATTER_CLIENT: page, SCHATTER_CSP: 'x' }, 12_000);
  listener.close();
  rmSync(page, { recursive: true, force: true });
  const why = [heard && 'loaded a page from SCHATTER_CLIENT', /^CHECK /m.test(foreign.out) && 'ran its self-checks', !foreign.running && `ended (${foreign.code}) instead of running`];
  say('switches', why.filter(Boolean).join(', '));

  // The library the key to talk is looked at with (talk.js) loads in the app as it ships: beside
  // its asar, with every fuse set. The page asks for it once push to talk is chosen, so a run in
  // development chooses that in a profile, and the packaged app starts on it. Linux: what a
  // process has loaded is read there.
  if (process.platform === 'linux') {
    const profile = mkdtempSync(join(tmpdir(), 'schatter-profile-'));
    const chooser = join(profile, 'choose.cjs');
    writeFileSync(
      chooser,
      `const { app, BrowserWindow, protocol, session } = require('electron');
      protocol.registerSchemesAsPrivileged([{ scheme: 'app', privileges: { standard: true, secure: true } }]);
      app.setPath('userData', ${JSON.stringify(join(profile, 'data'))});
      app.whenReady().then(async () => {
        session.defaultSession.setSpellCheckerLanguages([]); // or it fetches dictionaries
        protocol.handle('app', () => new Response('<p>', { headers: { 'content-type': 'text/html' } }));
        const win = new BrowserWindow({ show: false });
        await win.loadURL('app://schatter/');
        await win.webContents.executeJavaScript("localStorage.setItem('schatter.settings', JSON.stringify({ mode: 'ptt' }))");
        win.webContents.session.flushStorageData();
        setTimeout(() => app.quit(), 500);
      });`,
    );
    await new Promise((r) => spawn('node_modules/.bin/electron', [...sandbox, chooser], { cwd: import.meta.dirname, stdio: 'ignore' }).on('close', r));
    const app = spawn(bin, [...sandbox, `--user-data-dir=${join(profile, 'data')}`], { stdio: 'ignore', env: { ...process.env, XDG_SESSION_TYPE: 'x11', WAYLAND_DISPLAY: '' } });
    let loaded = false;
    for (const end = Date.now() + 15_000; !loaded && Date.now() < end; await new Promise((r) => setTimeout(r, 200)))
      loaded = /app\.asar\.unpacked\/.*koffi\.node/.test(readFileSync(`/proc/${app.pid}/maps`, 'utf8'));
    await new Promise((r) => (app.once('exit', r), app.kill()));
    rmSync(profile, { recursive: true, force: true });
    say('talk', loaded ? '' : 'koffi was not loaded from beside the asar');
  }

  if (bad.length) {
    console.error(`failed: ${bad.join(', ')}`);
    process.exit(1);
  }
}
