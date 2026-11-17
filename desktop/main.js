import { spawn } from 'node:child_process';
import { app, BrowserWindow, desktopCapturer, globalShortcut, ipcMain, Menu, net, Notification, protocol, session, shell, Tray } from 'electron';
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

// Node's URL gives origin "null" for custom schemes, so compare scheme and host.
const isOurs = (url) => {
  try {
    const u = new URL(url);
    return u.protocol === 'app:' && u.host === 'schatter';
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
  if (auto) console.log('CHECK lock FAIL another instance is running');
  app.exit(auto ? 1 : 0);
} else {
  start();
}

const TOOLTIPS = { off: 'not in voice', live: 'in voice', muted: 'muted', deaf: 'deafened' };
let quitting = false;
const trayLines = [];
app.on('before-quit', () => (quitting = true));

// The tray shows the voice state; a dot on it means unread messages that ping us.
function setupTray(win) {
  const tray = new Tray(path.join(import.meta.dirname, 'icons/off.png'));
  let state = 'off';
  let unread = 0;
  let shown = '';
  const show = () => {
    win.show();
    win.focus();
  };
  const render = () => {
    const dot = unread > 0 ? 'dot' : 'nodot';
    if (shown === `${state} ${dot}`) return;
    shown = `${state} ${dot}`;
    tray.setImage(path.join(import.meta.dirname, `icons/${state}${dot === 'dot' ? '-dot' : ''}.png`));
    tray.setToolTip(`Schatter: ${TOOLTIPS[state]}`);
    if (auto) {
      trayLines.push(shown);
    }
  };
  const key = (k) => () => win.webContents.send('key', k);
  tray.setContextMenu(
    Menu.buildFromTemplate([
      { label: 'Show', click: show },
      { label: 'Mute', click: key('mute') },
      { label: 'Deafen', click: key('deafen') },
      { label: 'Leave voice', click: key('leave') },
      { type: 'separator' },
      { label: 'Quit', click: () => app.quit() },
    ]),
  );
  tray.on('click', () => (win.isVisible() ? win.hide() : show()));
  render();

  ipcMain.on('voice-state', (_e, s) => {
    if (s in TOOLTIPS) state = s;
    render();
  });
  ipcMain.on('unread', (_e, n) => {
    unread = Number(n) || 0;
    render();
  });

  let told = false;
  win.on('close', (e) => {
    if (quitting) return;
    e.preventDefault();
    win.hide();
    if (told) return;
    told = true;
    if (Notification.isSupported() && !auto)
      new Notification({ title: 'Schatter', body: 'Schatter keeps running in the tray. Quit from the tray menu.' }).show();
  });
  win.webContents.on('before-input-event', (e, input) => {
    if (input.type === 'keyDown' && input.control && input.key.toLowerCase() === 'q') {
      e.preventDefault();
      app.quit();
    }
  });
}

function start() {
  let win;
  app.on('second-instance', () => {
    if (!win) return;
    if (win.isMinimized()) win.restore();
    win.show();
    win.focus();
  });

  app.whenReady().then(() => {
    const ses = session.defaultSession;

    protocol.handle('app', async (req) => {
      try {
        const { pathname } = new URL(req.url);
        const file = path.resolve(root, '.' + (pathname === '/' ? '/index.html' : decodeURIComponent(pathname)));
        if (!file.startsWith(root + path.sep)) return new Response('forbidden', { status: 403 });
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
    ses.setDisplayMediaRequestHandler(async (req, cb) => {
      if (!isOurs(req.frame?.url)) return cb({});
      // On Wayland this call shows the portal's picker.
      // ponytail: on Windows and X11 this shares the first screen without a picker; add a picker window later.
      try {
        const [video] = await desktopCapturer.getSources({ types: ['screen', 'window'] });
        cb(video ? { video } : {});
      } catch {
        cb({});
      }
    });

    // Later tasks fill these in; until then the page's messages are dropped.
    ipcMain.on('version', (e) => (e.returnValue = app.getVersion()));
    // Global keys: the new accelerator is tried first, the old one is dropped only if that worked.
    const held = { mute: null, deafen: null };
    // Same rule as the settings: Control, Alt or Super in the combination, or F1 to F24 alone. Shift or a bare letter would block typing.
    const keyOk = (a) =>
      a.length <= 40 &&
      (/^F([1-9]|1\d|2[0-4])$/.test(a) || a.split('+').slice(0, -1).some((m) => ['Control', 'Alt', 'Super'].includes(m)));
    ipcMain.handle('keys', (_e, keys) => {
      const refused = [];
      for (const name of Object.keys(held)) {
        const want = typeof keys?.[name] === 'string' && keys[name] ? keys[name] : null;
        if (want === held[name]) continue;
        if (want) {
          let ok = false;
          try {
            ok = keyOk(want) && globalShortcut.register(want, () => win.webContents.send('key', name));
          } catch {} // an accelerator Electron cannot parse throws
          if (!ok) {
            refused.push(name);
            continue;
          }
        }
        if (held[name]) globalShortcut.unregister(held[name]);
        held[name] = want;
      }
      return refused;
    });
    app.on('will-quit', () => globalShortcut.unregisterAll());

    // What the page sends is untrusted: strings only, cut short; a later notification with the same tag replaces the earlier one.
    const shown = new Map();
    const str = (v, n) => (typeof v === 'string' ? v.slice(0, n) : '');
    ipcMain.on('notify', (_e, n) => {
      const title = str(n?.title, 200);
      const body = str(n?.body, 500);
      const tag = str(n?.tag, 100);
      const open = { server: str(n?.server, 500), channel: str(n?.channel, 100) };
      const click = () => {
        win.show();
        win.focus();
        win.webContents.send('open', open);
      };
      if (auto) return click();
      if (!Notification.isSupported()) return;
      shown.get(tag)?.close();
      const note = new Notification({ title, body });
      note.on('click', click);
      note.on('close', () => shown.get(tag) === note && shown.delete(tag));
      shown.set(tag, note);
      note.show();
    });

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
    setupTray(win);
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
    if (r[0] !== 'function' || r[1] !== 'undefined') return `got ${r}`;
    const p = wc.getLastWebPreferences();
    return !p.nodeIntegration && p.contextIsolation && p.sandbox ? '' : `webPreferences ${JSON.stringify(p)}`;
  });
  await check('permission', async () => {
    const s = await run(`navigator.permissions.query({ name: 'microphone' }).then((p) => p.state)`);
    return s === 'granted' ? '' : `microphone is ${s}`;
  });
  await check('navigation', async () => {
    const seen = (ms) =>
      new Promise((resolve) => {
        const t = setTimeout(() => resolve('nothing'), ms);
        wc.once('will-navigate', (e) => (clearTimeout(t), resolve(e.defaultPrevented ? 'blocked' : 'allowed')));
      });
    // Foreign: the handler must have prevented it, and the page stays.
    const seenP = seen(3000);
    await run(`location.href = 'https://example.org'`);
    const foreign = await seenP;
    if (foreign !== 'blocked') return `foreign navigation: ${foreign}`;
    // Ours: must go through.
    const done = new Promise((resolve) => wc.once('did-navigate', (_e, url) => resolve(url)));
    run(`location.href = '/?x'`);
    const url = await Promise.race([done, new Promise((r) => setTimeout(() => r('nothing'), 3000))]);
    return url === ORIGIN + '/?x' ? '' : `in-origin navigation went to ${url}`;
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

  await check('tray', async () => {
    await run(`schatterDesktop.setVoiceState('muted')`);
    await new Promise((r) => setTimeout(r, 300));
    await run(`schatterDesktop.setUnread(2)`);
    await new Promise((r) => setTimeout(r, 300));
    return trayLines.includes('muted nodot') && trayLines.includes('muted dot') ? '' : `saw ${trayLines}`;
  });
  await check('keys', async () => {
    const r = await run(`schatterDesktop.setKeys({ mute: 'Control+Alt+F11', deafen: null })`);
    return r.length === 0 && globalShortcut.isRegistered('Control+Alt+F11') ? '' : `refused ${r}`;
  });
  await check('keys-refused', async () => {
    const r = await run(`schatterDesktop.setKeys({ mute: 'not a key', deafen: null })`);
    return r.join() === 'mute' && globalShortcut.isRegistered('Control+Alt+F11') ? '' : `got ${r}`;
  });
  await check('key-event', async () => {
    await run(`window.gotKeys = []; schatterDesktop.onKey((k) => gotKeys.push(k))`);
    wc.send('key', 'mute');
    await new Promise((r) => setTimeout(r, 300));
    const got = await run('gotKeys');
    return got.join() === 'mute' ? '' : `page got ${got}`;
  });
  await check('keys-rule', async () => {
    // Not `isRegistered`: once any key is held it answers true for every accelerator (Electron 44, Linux).
    const tried = [];
    const register = globalShortcut.register;
    globalShortcut.register = (a, f) => (tried.push(a), register.call(globalShortcut, a, f));
    let a, b;
    try {
      a = await run(`schatterDesktop.setKeys({ mute: 'A', deafen: null })`);
      b = await run(`schatterDesktop.setKeys({ mute: 'Shift+A', deafen: null })`);
    } finally {
      globalShortcut.register = register;
    }
    return a.join() === 'mute' && b.join() === 'mute' && !tried.length ? '' : `got ${a} / ${b}, tried to register ${tried}`;
  });
  await check('notify', async () => {
    await run(`window.gotOpen = []; schatterDesktop.onOpen((o) => gotOpen.push(o))`);
    win.hide();
    await run(`schatterDesktop.notify({ title: 'a', body: 'b', tag: 't', server: 'https://s.example', channel: 'c1' })`);
    await new Promise((r) => setTimeout(r, 500));
    const got = await run('gotOpen');
    return got.length === 1 && got[0].server === 'https://s.example' && got[0].channel === 'c1' && win.isVisible()
      ? ''
      : `page got ${JSON.stringify(got)}, visible ${win.isVisible()}`;
  });
  await check('close', async () => {
    win.show();
    win.close();
    if (win.isDestroyed() || win.isVisible()) return 'close did not just hide the window';
    app.emit('before-quit'); // what the tray's Quit does through app.quit()
    const closed = new Promise((r) => win.once('closed', () => r('')));
    win.close();
    return Promise.race([closed, new Promise((r) => setTimeout(() => r('window survived quitting'), 2000))]);
  });

  for (const [name, r] of Object.entries(results)) console.log(`CHECK ${name} ${r}`);
  app.exit(Object.values(results).every((r) => r === 'ok') ? 0 : 1);
}
