import { spawn } from 'node:child_process';
import { app, BrowserWindow, ipcMain, net, protocol, session, shell } from 'electron';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const ORIGIN = 'app://schatter';
const auto = process.argv.includes('--auto');
const probe = process.argv.includes('--probe-lock');
const root = path.resolve(
  process.env.SCHATTER_CLIENT ??
    (app.isPackaged ? path.join(import.meta.dirname, 'client') : path.join(import.meta.dirname, '../client/dist')),
);
// Same string as `CSP` in server/src/web.rs; desktop/check.mjs compares the two.
const CSP =
  "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; " +
  "img-src 'self' data: blob: https: http:; media-src 'self' blob: https: http:; connect-src *; " +
  "base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

protocol.registerSchemesAsPrivileged([
  { scheme: 'app', privileges: { standard: true, secure: true, supportFetchAPI: true, stream: true } },
]);

const isOurs = (url) => {
  try {
    return new URL(url).origin === ORIGIN;
  } catch {
    return false;
  }
};

// A second instance only asks for the lock; it never opens a window.
if (probe) {
  app.whenReady().then(() => {
    console.log(`PROBE ${app.requestSingleInstanceLock()}`);
    app.exit(0);
  });
} else if (!app.requestSingleInstanceLock()) {
  app.exit(0);
} else {
  start();
}

function start() {
  let win;
  app.on('second-instance', () => {
    win.show();
    win.focus();
  });

  app.whenReady().then(() => {
    const ses = session.defaultSession;

    protocol.handle('app', async (req) => {
      const { pathname } = new URL(req.url);
      const file = path.resolve(root, '.' + (pathname === '/' ? '/index.html' : decodeURIComponent(pathname)));
      if (!file.startsWith(root + path.sep)) return new Response('forbidden', { status: 403 });
      try {
        const r = await net.fetch(pathToFileURL(file).toString());
        const headers = new Headers(r.headers);
        headers.set('content-security-policy', CSP);
        return new Response(r.body, { status: r.status, headers });
      } catch {
        return new Response('not found', { status: 404 });
      }
    });

    const allowed = new Set(['media', 'display-capture', 'notifications']);
    ses.setPermissionRequestHandler((_wc, permission, cb, details) =>
      cb(allowed.has(permission) && isOurs(details.requestingUrl)),
    );
    ses.setPermissionCheckHandler((_wc, permission, origin) => allowed.has(permission) && isOurs(origin));
    // Empty callback = refuse, if the system picker is not available.
    ses.setDisplayMediaRequestHandler((_req, cb) => cb({}), { useSystemPicker: true });

    // Later tasks fill these in; until then the page's messages are dropped.
    ipcMain.on('version', (e) => (e.returnValue = app.getVersion()));
    ipcMain.handle('keys', () => []);

    win = new BrowserWindow({
      width: 1100,
      height: 760,
      autoHideMenuBar: true,
      webPreferences: {
        preload: path.join(import.meta.dirname, 'preload.js'),
        nodeIntegration: false,
        contextIsolation: true,
        sandbox: true,
      },
    });
    const external = (url) => {
      if (/^https?:/i.test(url) && !auto) shell.openExternal(url);
    };
    win.webContents.on('will-navigate', (e, url) => {
      if (isOurs(url)) return;
      e.preventDefault();
      external(url);
    });
    win.webContents.setWindowOpenHandler(({ url }) => {
      external(url);
      return { action: 'deny' };
    });
    win.loadURL(ORIGIN + '/');
    if (auto) win.webContents.once('did-finish-load', () => runChecks(win));
  });
}

async function runChecks(win) {
  const wc = win.webContents;
  const results = {};
  const run = (js) => wc.executeJavaScript(js);
  const check = async (name, fn) => {
    try {
      const why = await fn();
      results[name] = why ? `FAIL ${why}` : 'ok';
    } catch (e) {
      results[name] = `FAIL ${e.message}`;
    }
  };

  await check('origin', async () => {
    const o = await run('location.origin');
    return o === ORIGIN ? '' : `origin is ${o}`;
  });
  await check('bridge', async () => {
    const r = await run(`[typeof window.schatterDesktop?.setVoiceState, typeof window.require]`);
    return r[0] === 'function' && r[1] === 'undefined' ? '' : `got ${r}`;
  });
  await check('navigation', async () => {
    await run(`location.href = 'https://example.org'`);
    await new Promise((r) => setTimeout(r, 1000));
    const o = await run('location.origin');
    return o === ORIGIN ? '' : `origin is ${o}`;
  });
  await check('csp', async () => {
    const got = await run(`fetch('/').then((r) => r.headers.get('content-security-policy'))`);
    const want = process.env.SCHATTER_CSP;
    if (!want) return 'SCHATTER_CSP not set';
    return got === want ? '' : `header ${got}`;
  });
  await check('single', () => {
    const child = spawn(process.execPath, [import.meta.dirname, '--probe-lock', ...process.argv.filter((a) => a.startsWith('--ozone'))]);
    return new Promise((resolve) => {
      let out = '';
      child.stdout.on('data', (d) => (out += d));
      child.on('close', () => resolve(out.includes('PROBE false') ? '' : `child said ${out.trim() || 'nothing'}`));
    });
  });

  for (const [name, r] of Object.entries(results)) console.log(`CHECK ${name} ${r}`);
  app.exit(Object.values(results).every((r) => r === 'ok') ? 0 : 1);
}
