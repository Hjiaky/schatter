import { execFile, execFileSync, spawn } from 'node:child_process';
import { promisify } from 'node:util';
import { app, BrowserWindow, desktopCapturer, globalShortcut, ipcMain, Menu, net, Notification, powerMonitor, protocol, safeStorage, session, shell, Tray } from 'electron';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { keyring, since } from './keyring.js';
import { keyOf, talkKey } from './talk.js';
import { download, intact, newer, offerOk, placeAppImage, signedText } from './update.js';
import { tlsPayload, Vouched } from './vouch.js';

const ORIGIN = 'app://schatter';
// What a run in development takes from outside: `--auto` and `--probe-lock` for this
// directory's own check (check.mjs starts Electron on it, never the packaged app), and
// SCHATTER_CLIENT for another build of the page. The packaged app takes none of them. It shows
// the page it was packed with: a variable in someone's environment, or an argument in a
// shortcut, would otherwise put any page in a window that holds their identities.
const dev = !app.isPackaged;
// No fuse covers Chromium's remote debugging, so a packaged app asked for it does not start
// (review R18-2): it would hand the page, its storage and the bridge to whoever connects.
if (!dev && ['remote-debugging-port', 'remote-debugging-pipe'].some((s) => app.commandLine.hasSwitch(s))) {
  console.error('Schatter does not start with remote debugging.');
  process.exit(1);
}
const vouched = new Vouched();
// One connection, one host: in HTTP/2 and QUIC Chromium sends what is for another host over a
// connection it has, asking nobody about the certificate again (`vouch-names` in the checks). Our
// servers speak HTTP/1.1; pictures from elsewhere come by that too.
app.commandLine.appendSwitch('disable-http2');
app.commandLine.appendSwitch('disable-quic');
const auto = dev && process.argv.includes('--auto');
const probe = dev && process.argv.includes('--probe-lock');
const root = path.resolve(
  (dev && process.env.SCHATTER_CLIENT) || path.join(import.meta.dirname, dev ? '../client/dist' : 'client'),
);
// Linux: the desktop's portal (global keys on Wayland) only serves an app it can find a
// .desktop file for, under the name in package.json's `desktopName`. An AppImage installs none,
// so the app writes its own. Without it `globalShortcut.register` still answers true and no key
// ever arrives. Must be there before Electron registers with the portal, so: now, synchronously.
const DESKTOP_FILE = 'schatter-desktop.desktop';
const ICON = path.join(import.meta.dirname, 'icons/app.png');
const desktopEntry = (exec, icon) =>
  `[Desktop Entry]\nType=Application\nName=Schatter\nComment=Voice and text chat\nExec=${exec}\nIcon=${icon}\nTerminal=false\nCategories=Network;Chat;\nStartupWMClass=schatter-desktop\n`;
if (process.platform === 'linux' && !probe && !process.env.CI) {
  // Packaged: the AppImage's own path, not the mount it runs from. In development: Electron plus this
  // directory (APPIMAGE may be set there by whatever started us, so it is not looked at).
  const quote = (p) => `"${p.replace(/(["\\`$])/g, '\\$1')}"`;
  const exec = !app.isPackaged ? `${quote(process.execPath)} ${quote(import.meta.dirname)}` : quote(process.env.APPIMAGE || process.execPath);
  const data = process.env.XDG_DATA_HOME || path.join(os.homedir(), '.local/share');
  const dir = path.join(data, 'applications');
  const file = path.join(dir, DESKTOP_FILE);
  // On Wayland the window's icon is the one the desktop entry names. A copy outside the package:
  // an AppImage is mounted at a new path on every start.
  const icon = path.join(data, 'icons', 'schatter-desktop.png');
  const want = desktopEntry(exec, icon);
  try {
    if (fs.readFileSync(file, 'utf8') !== want || !fs.existsSync(icon)) throw 0;
  } catch {
    try {
      fs.mkdirSync(dir, { recursive: true });
      fs.mkdirSync(path.dirname(icon), { recursive: true });
      fs.writeFileSync(icon, fs.readFileSync(ICON));
      fs.writeFileSync(file, want);
    } catch (e) {
      console.error(`could not write ${file}: keys outside the window will not work (${e.message})`);
    }
  }
}

// Linux: Chromium encodes video on the graphics card only when asked to (VA-API, which it calls
// unsupported: chromium.googlesource.com/chromium/src/+/HEAD/docs/gpu/vaapi.md). With it a screen
// share stops competing with a game for the processor. Off unless the settings switched it on; kept
// in a file because Chromium takes the switch only before it starts.
const ENCODING_FILE = path.join(app.getPath('userData'), 'encoding.json');
let gpuEncoding = false;
if (process.platform === 'linux') {
  try {
    gpuEncoding = JSON.parse(fs.readFileSync(ENCODING_FILE, 'utf8')).gpu === true;
  } catch {
    // never switched on
  }
  // Added to the features the app was started with: appendSwitch alone would replace them.
  if (gpuEncoding) {
    const had = app.commandLine.getSwitchValue('enable-features');
    app.commandLine.appendSwitch('enable-features', [had, 'AcceleratedVideoEncoder'].filter(Boolean).join(','));
  }
}

// Linux, PipeWire: sound for a screen share. Electron cannot capture system sound here, so the
// app makes a virtual microphone ("Schatter-share") and links the sound of every other program
// into it; the page then opens that microphone. Our own output is left out, or the people
// watching would hear themselves. The page says on or off and, if not every program is to be
// heard, which: names it was given by `shareSources`, which are compared with the names of what
// is playing and never reach a command.
const exec = promisify(execFile);
const SHARE = 'schatter_share';
const SHARE_LABEL = 'Schatter-share';
let shareTimer = null;
/** The programs that are heard, by name; null for every program. */
let sharePick = null;
/** Brings the links in line with `sharePick` and with what is playing now; null while off. */
let shareSweep = null;
/** What the sound system held at the last sweep; null while off. */
let shareDump = null;
const pickOk = (pick) => pick === null || (Array.isArray(pick) && pick.length <= 64 && pick.every((n) => typeof n === 'string' && n.length <= 80));
/** What a program that plays sound is called: as it told the sound system, else by its file. */
const programOf = (props) => String(props['application.name'] || props['application.process.binary'] || props['node.name'] || '').slice(0, 80);
/** The programs playing sound now, each once, with what one of its streams says it plays. */
function shareSources(dump, ourPids) {
  const found = new Map();
  for (const o of dump) {
    const props = o.info?.props ?? {};
    if (o.type !== 'PipeWire:Interface:Node' || props['media.class'] !== 'Stream/Output/Audio' || ourPids.has(props['application.process.id'])) continue;
    const name = programOf(props);
    // A player names the file it plays, with the way to it; the name is enough.
    const title = String(props['media.name'] ?? '').split('/').pop().slice(0, 80);
    if (name && !found.get(name)) found.set(name, title === name ? '' : title);
  }
  return [...found].map(([name, title]) => ({ name, title })).sort((a, b) => a.name.localeCompare(b.name));
}
const shareModules = (list) =>
  list
    .split('\n')
    .filter((l) => l.includes(`sink_name=${SHARE}`))
    .map((l) => l.split('\t')[0]);
/**
 * Pairs of port ids to link: each other program's output to the same channel of ours, mono to
 * both. With `pick`, only the programs of those names.
 */
function shareLinks(dump, ourPids, pick = null) {
  const props = (o) => o.info?.props ?? {};
  const nodes = dump.filter((o) => o.type === 'PipeWire:Interface:Node');
  const ports = dump.filter((o) => o.type === 'PipeWire:Interface:Port');
  const of = (node, dir) => ports.filter((p) => props(p)['node.id'] === node.id && p.info?.direction === dir);
  const me = nodes.find((n) => props(n)['node.name'] === SHARE);
  if (!me) return [];
  const links = [];
  for (const n of nodes) {
    if (props(n)['media.class'] !== 'Stream/Output/Audio' || ourPids.has(props(n)['application.process.id'])) continue;
    if (pick && !pick.includes(programOf(props(n)))) continue;
    // ponytail: surround channels (centre, rear, LFE) are not mixed down, only left, right and mono.
    for (const out of of(n, 'output'))
      for (const inp of of(me, 'input')) {
        const c = props(out)['audio.channel'];
        if (c === 'MONO' || c === props(inp)['audio.channel']) links.push([out.id, inp.id]);
      }
  }
  return links;
}
const pwDump = async () => JSON.parse((await exec('pw-dump', [], { maxBuffer: 64 << 20 })).stdout);
const ourPids = () => new Set(app.getAppMetrics().map((m) => m.pid));
async function shareAudio(on, pick = null) {
  if (process.platform !== 'linux') return null;
  clearInterval(shareTimer);
  shareTimer = null;
  shareSweep = null;
  shareDump = null;
  sharePick = pick;
  try {
    // Also removes what a crashed run left behind.
    for (const id of shareModules((await exec('pactl', ['list', 'short', 'modules'])).stdout)) await exec('pactl', ['unload-module', id]);
    if (!on) return null;
    await exec('pactl', [
      'load-module',
      'module-null-sink',
      'media.class=Audio/Source/Virtual',
      `sink_name=${SHARE}`,
      'channel_map=front-left,front-right',
      `sink_properties=device.description=${SHARE_LABEL}`,
    ]);
    const done = new Set();
    const link = async () => {
      const dump = await pwDump();
      shareDump = dump;
      const want = new Set(shareLinks(dump, ourPids(), sharePick).map((l) => l.join('>')));
      for (const l of want) {
        if (done.has(l)) continue;
        done.add(l);
        await exec('pw-link', l.split('>')).catch(() => {}); // linked already, or gone again
      }
      // No longer picked, or no longer there.
      for (const l of [...done]) {
        if (want.has(l)) continue;
        done.delete(l);
        await exec('pw-link', ['-d', ...l.split('>')]).catch(() => {});
      }
    };
    // One at a time: the timer and a new pick must not link and cut the same ports at once.
    let last = Promise.resolve();
    const sweep = () => (last = last.then(link).catch(() => {}));
    await link();
    shareSweep = sweep;
    // Programs that start to play later are picked up here.
    shareTimer = setInterval(sweep, 2000);
    return SHARE_LABEL;
  } catch {
    return null; // no PipeWire, no pactl: the share goes on without sound
  }
}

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

// Only the app's own page speaks to the main process: the main frame of its window, at the
// app's own origin. No other frame has the bridge today (the page frames nothing, and the
// preload is not run in frames); this holds every message to that, should one ever have it.
// `senderFrame` is null once the frame that sent the message is gone.
const fromApp = (e) => {
  const frame = e.senderFrame;
  return !!frame && frame.parent === null && isOurs(frame.url);
};
// What is not from there is dropped; an answer that is waited for is null, or a refusal.
const ipc = {
  on: (channel, fn) => ipcMain.on(channel, (e, ...args) => void (fromApp(e) && fn(e, ...args))),
  sync: (channel, fn) => ipcMain.on(channel, (e, ...args) => (e.returnValue = fromApp(e) ? fn(...args) : null)),
  handle: (channel, fn) =>
    ipcMain.handle(channel, (e, ...args) => {
      if (!fromApp(e)) throw new Error('refused');
      return fn(e, ...args);
    }),
};

const allowed = new Set(['media', 'display-capture', 'notifications', 'fullscreen', 'clipboard-sanitized-write']);
// `media` is the microphone (and, with no device named, a screen the display handler picks). A
// camera only where the page said beforehand that it is going to open one, which it can only
// while its user presses something (`allowCamera` in preload.js): a press opens it once, within
// ten seconds, and never together with the microphone, which the client asks for apart (review
// R18-5). A request lists what it wants in `mediaTypes`, a check names one `mediaType`: that one
// only tells the page whether it may know the names of the cameras, and it may once one was opened.
const LENS_MS = 10_000;
const lens = { until: 0, opened: false };
const camera = (details) => details?.mediaType === 'video' || (Array.isArray(details?.mediaTypes) && details.mediaTypes.includes('video'));
function permitCamera(details) {
  if (!Array.isArray(details?.mediaTypes)) return lens.opened;
  if (details.mediaTypes.length !== 1 || Date.now() >= lens.until) return false;
  lens.until = 0;
  lens.opened = true;
  return true;
}
const permit = (permission, url, details) =>
  allowed.has(permission) && isOurs(url) && (permission !== 'media' || !camera(details) || permitCamera(details));
// A watched screen's window (`isScreenWindow`) is an empty page, whose address says nothing of
// whose it is: which window asks does, and full screen is all one of them may have.
const screenWindows = new WeakSet();
const permitIn = (wc, permission, url, details) =>
  screenWindows.has(wc) ? permission === 'fullscreen' : permit(permission, url, details);

// Notifications kept for their click and to replace one with the same tag. `close` is not
// emitted in every case (Windows' Action Center), so the oldest go past this many (review R18-8).
const SHOWN_MAX = 50;
function keepShown(shown, tag, note) {
  shown.delete(tag);
  shown.set(tag, note);
  while (shown.size > SHOWN_MAX) shown.delete(shown.keys().next().value);
}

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

// The app's own words: the tray's menu, its tooltip, and the one notification. English until the
// page says them in its user's language (`setWords`); the translations live in the client
// (locales/*/core.ts, `core.desktop.*`), so the app needs none of its own.
const STATES = ['off', 'live', 'muted', 'deaf'];
const words = {
  show: 'Show',
  mute: 'Mute',
  deafen: 'Deafen',
  leave: 'Leave voice',
  quit: 'Quit',
  off: 'not in voice',
  live: 'in voice',
  muted: 'muted',
  deaf: 'deafened',
  tray: 'Schatter keeps running in the tray. Quit from the tray menu.',
};
// What the page sends is untrusted: only the names above, strings only, no control characters,
// cut short. A word that is not one keeps what was there. True when something changed.
const MAX_WORD = { tray: 200 };
function takeWords(given) {
  if (typeof given !== 'object' || given === null) return false;
  let changed = false;
  for (const name of Object.keys(words)) {
    const raw = Object.hasOwn(given, name) ? given[name] : undefined;
    if (typeof raw !== 'string') continue;
    // eslint-disable-next-line no-control-regex
    const word = raw.replace(/[\u0000-\u001f\u007f]/g, ' ').trim().slice(0, MAX_WORD[name] ?? 40);
    if (!word || word === words[name]) continue;
    words[name] = word;
    changed = true;
  }
  return changed;
}
// Updating itself, when the user asks for it. Windows: the installer is loaded and run without
// its windows; it replaces the files and starts the app again. Linux: only an AppImage in a
// directory we may write to, which is then replaced by the new one. Anything else (development,
// an unpacked copy) cannot, and the page shows the link to the download instead.
const UPDATE_DIR = path.join(app.getPath('userData'), 'update');
const appImage = process.platform === 'linux' && app.isPackaged ? process.env.APPIMAGE || null : null;
/** Where the package is loaded to: beside the AppImage, because a rename must not leave the file system. */
const updateFile = (name) => (appImage ? path.join(path.dirname(appImage), '.schatter-update') : path.join(UPDATE_DIR, name));
function canUpdate() {
  if (!app.isPackaged) return false;
  if (process.platform === 'win32') return true;
  if (!appImage) return false;
  try {
    fs.accessSync(path.dirname(appImage), fs.constants.W_OK);
    return true;
  } catch {
    return false;
  }
}
/** Removes what an earlier download left behind. */
function sweepUpdate() {
  try {
    fs.rmSync(UPDATE_DIR, { recursive: true, force: true });
    if (appImage) fs.rmSync(updateFile(''), { force: true });
  } catch {
    // still held by the installer that just started us: gone before the next download, or that one fails
  }
}
/** The download in progress or done: `{ offer, file, ready }`; null for none. */
let update = null;
/** 'ready' when the package of the offer is loaded and is what was said; 'refused' or 'failed' otherwise. */
async function loadUpdate(given, can, fetchFn, progress, key) {
  const offer = can ? offerOk(given, process.platform, app.getVersion(), key) : null;
  if (!offer) return 'refused';
  if (update) return update.ready && update.offer.sha256 === offer.sha256 ? 'ready' : 'refused';
  const file = updateFile(offer.file);
  update = { offer, file, ready: false };
  sweepUpdate();
  let ok = false;
  try {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    ok = await download(offer, file, fetchFn, progress);
  } catch {
    // no place to put it
  }
  if (ok) update.ready = true;
  else update = null;
  return ok ? 'ready' : 'failed';
}
/** Puts the loaded package in place and starts it; the app quits. False when there is none or it will not start. */
async function installUpdate() {
  if (!update?.ready) return false;
  const { offer, file } = update;
  // It lay in a directory of the user's since it was checked: once more, right before it is run.
  if (!(await intact(offer, file))) {
    update = null;
    sweepUpdate();
    return false;
  }
  try {
    if (process.platform === 'win32') {
      // The installer's own switches (electron-builder, NSIS): an update, no windows, start the app when done.
      const child = spawn(file, ['--updated', '/S', '--force-run'], { detached: true, stdio: 'ignore' });
      await new Promise((resolve, reject) => (child.once('spawn', resolve), child.once('error', reject)));
      child.unref();
    } else {
      app.relaunch({ execPath: placeAppImage(file, appImage, app.getVersion(), offer.version), args: process.argv.slice(1) });
    }
  } catch {
    update = null;
    return false;
  }
  app.quit();
  return true;
}

let quitting = false;
// How many dictionaries Chromium set out to fetch in this run. See where the session is set up.
let dictionariesAsked = 0;
const trayLines = [];
app.on('before-quit', () => (quitting = true));

// The tray shows the voice state; a dot on it means unread messages that ping us.
// Screens first, then windows.
const orderSources = (sources) => [...sources.filter((s) => s.id.startsWith('screen:')), ...sources.filter((s) => !s.id.startsWith('screen:'))];

// What the window that was just picked is called, for the page to offer as the share's title.
// Only a window has a name that says what is shown: a screen is "Screen 1", and what the portal
// hands over on Wayland is the portal's word for a stream, not a title, so there is none.
// A window's title is whatever a program or a web page set: text, cut short here, and held to
// the rule for a title by the page and then by the server.
const TITLE_MAX = 128;
function sourceTitle(video, wayland) {
  if (wayland || typeof video?.id !== 'string' || !video.id.startsWith('window:') || typeof video.name !== 'string') return null;
  return [...video.name.slice(0, TITLE_MAX * 2)].slice(0, TITLE_MAX).join('').trim() || null;
}
// Kept from the pick until the page takes it, once; the next request for a screen forgets it.
let shareTitle = null;

// A native menu of the sources; undefined when it closes without a choice.
function choose(win, sources) {
  return new Promise((resolve) => {
    const items = sources.map((video) => ({ label: (video.name || video.id).slice(0, 80), click: () => resolve(video) }));
    // The click may arrive after the menu's own close callback.
    Menu.buildFromTemplate(items).popup({ window: win, callback: () => setTimeout(resolve, 200) });
  });
}

// How long the window is out of sight before the page is told to trim what it holds: long enough
// that a window closed and opened again in passing costs nothing. (The check does not wait that long.)
const TRIM_AFTER_MS = auto ? 300 : 30_000;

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
    tray.setToolTip(`Schatter: ${words[state]}`);
    if (auto) {
      trayLines.push(shown);
    }
  };
  const key = (k) => () => win.webContents.send('key', k);
  const menu = () =>
    tray.setContextMenu(
      Menu.buildFromTemplate([
        { label: words.show, click: show },
        { label: words.mute, click: key('mute') },
        { label: words.deafen, click: key('deafen') },
        { label: words.leave, click: key('leave') },
        { type: 'separator' },
        { label: words.quit, click: () => app.quit() },
      ]),
    );
  tray.on('click', () => (win.isVisible() ? win.hide() : show()));
  menu();
  render();

  // Out of sight and not in voice: after a while the page is told to let go of what it only keeps
  // to be quick (preload.js, 'trim'). Chromium frees that by itself only when the whole machine
  // runs short, and a chat that sits in the tray all day would hold on to its busiest moment.
  // Not during a call: a collection there is work beside the sound. Once for each time away.
  let trimTimer = null;
  const away = () => !win.isDestroyed() && (!win.isVisible() || win.isMinimized()) && state === 'off';
  const trimLater = () => {
    clearTimeout(trimTimer);
    trimTimer = null;
    if (!away()) return;
    trimTimer = setTimeout(() => {
      trimTimer = null;
      if (away()) win.webContents.send('trim');
    }, TRIM_AFTER_MS);
  };
  for (const event of ['hide', 'show', 'minimize', 'restore']) win.on(event, trimLater);

  ipc.on('voice-state', (_e, s) => {
    const was = state;
    if (STATES.includes(s)) state = s;
    render();
    if ((was === 'off') !== (state === 'off')) trimLater();
  });
  // The page's language changed, or it has just loaded: the menu and the tooltip follow.
  ipc.on('words', (_e, given) => {
    if (!takeWords(given)) return;
    menu();
    tray.setToolTip(`Schatter: ${words[state]}`);
  });
  ipc.on('unread', (_e, n) => {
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
      new Notification({ title: 'Schatter', body: words.tray }).show();
  });
  win.webContents.on('before-input-event', (e, input) => {
    if (input.type !== 'keyDown' || !input.control) return;
    const wc = win.webContents;
    const key = input.key.toLowerCase();
    // The packaged app has no menu, so the menu's keys for quitting and zooming are done here.
    if (key === 'q') app.quit();
    else if (key === '+' || key === '=') wc.setZoomLevel(Math.min(wc.getZoomLevel() + 0.5, 4));
    else if (key === '-') wc.setZoomLevel(Math.max(wc.getZoomLevel() - 0.5, -3));
    else if (key === '0') wc.setZoomLevel(0);
    else return;
    e.preventDefault();
  });
}

/** Whether the page asks for one of the windows it draws a watched screen in: empty, by its name. */
const isScreenWindow = (url, name) => (url === '' || url === 'about:blank') && /^schatter-screen-\d{1,9}$/.test(name);

function start() {
  let win;
  app.on('second-instance', () => {
    if (!win) return;
    if (win.isMinimized()) win.restore();
    win.show();
    win.focus();
  });

  app.whenReady().then(() => {
    // The default menu has DevTools, Reload and Help links; keep it only in development.
    if (app.isPackaged) Menu.setApplicationMenu(null);
    const ses = session.defaultSession;
    // Chromium checks spelling with dictionaries it fetches from a server of Google's on Linux
    // and Windows: one for each language of the session, as soon as the session is there and
    // whatever a window's `spellcheck` says. Nothing here asks anyone but the servers its user
    // joined, so the session has no language; the price is no spell check. Each start: a list
    // left empty is filled again from the system's language the next time.
    ses.on('spellcheck-dictionary-download-begin', () => dictionariesAsked++);
    ses.setSpellCheckerLanguages([]);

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

    // Servers no authority vouches for, for all that goes over this session (`net.fetch` too).
    ses.setCertificateVerifyProc((request, answer) => void vouched.judge(request, answer));
    ipc.handle('server-look', (_e, base, id, byKey, look) => vouched.lookAt(base, id ?? null, byKey, look));
    ipc.handle('server-took-key', (_e, base) => vouched.tookKey(base));

    ses.setPermissionRequestHandler((wc, permission, cb, details) => cb(permitIn(wc, permission, details.requestingUrl, details)));
    ses.setPermissionCheckHandler((wc, permission, origin, details) => permitIn(wc, permission, origin, details));
    const wayland = process.platform === 'linux' && process.env.XDG_SESSION_TYPE === 'wayland';
    ses.setDisplayMediaRequestHandler(async (req, cb) => {
      if (!isOurs(req.frame?.url)) return cb({});
      shareTitle = null;
      try {
        // On Wayland this call shows the portal's picker, so the first source is the one picked.
        const found = await desktopCapturer.getSources({ types: ['screen', 'window'], thumbnailSize: { width: 0, height: 0 } });
        const sources = wayland ? found.slice(0, 1) : orderSources(found);
        if (!sources.length) return cb({});
        const video = wayland ? sources[0] : await choose(win, sources);
        // Windows: the sound of the whole system. The page asks Chromium to leave the app's own
        // sound out of it (`restrictOwnAudio`), or the people watching would hear themselves;
        // Electron passes that on since 44. Linux has `shareAudio` above instead.
        const audio = process.platform === 'win32' && req.audioRequested ? { audio: 'loopback' } : {};
        shareTitle = video ? sourceTitle(video, wayland) : null;
        cb(video ? { video, ...audio } : {});
      } catch {
        cb({});
      }
    });
    ipc.sync('share-title-can', () => !wayland);
    ipc.handle('allow-camera', () => {
      lens.until = Date.now() + LENS_MS;
      return true;
    });
    // Asked by the page once its share has a stream; what is not taken is gone with the next pick.
    ipc.handle('share-title', () => {
      const title = shareTitle;
      shareTitle = null;
      return title;
    });
    // Later tasks fill these in; until then the page's messages are dropped.
    ipc.sync('version', () => app.getVersion());
    // The app updating itself: only on the user's word, which the page brings. See `loadUpdate`.
    sweepUpdate();
    ipc.sync('update-can', () => canUpdate());
    // The page tells of an offer only if this is true: what the release key did not sign is not shown.
    ipc.sync('update-signed', (offer) => offerOk(offer, process.platform, app.getVersion()) !== null);
    ipc.handle('update', (_e, offer) => loadUpdate(offer, canUpdate(), (url, init) => net.fetch(url, init), (part) => win?.webContents.send('update-progress', part)));
    ipc.handle('update-restart', () => installUpdate());
    // Whether video is encoded on the graphics card: as asked for (from the next start on) and as
    // this run does it. Null where there is nothing to ask: elsewhere Chromium does it by itself.
    let gpuWanted = gpuEncoding;
    ipc.sync('gpu-encoding', () => (process.platform === 'linux' ? { on: gpuWanted, running: gpuEncoding } : null));
    ipc.handle('gpu-encoding-set', (_e, on) => {
      if (process.platform !== 'linux') return false;
      try {
        fs.writeFileSync(ENCODING_FILE, JSON.stringify({ gpu: on === true }));
        gpuWanted = on === true;
        return true;
      } catch {
        return false;
      }
    });
    // Global keys: the new accelerator is tried first, the old one is dropped only if that worked.
    const held = { mute: null, deafen: null };
    // Same rule as the settings: a letter, digit or F1 to F24 with Control, Alt or Super, or F1 to F24 alone. Shift or a bare letter would block typing.
    const keyOk = (a) =>
      a.length <= 40 &&
      (/^F([1-9]|1\d|2[0-4])$/.test(a) ||
        (/^([A-Z0-9]|F([1-9]|1\d|2[0-4]))$/.test(a.split('+').at(-1)) &&
          a.split('+').slice(0, -1).some((m) => ['Control', 'Alt', 'Super'].includes(m))));
    ipc.handle('keys', (_e, keys) => {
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
    // The identity's key, sealed with the system's keyring (keyring.js). The page keeps what was sealed.
    const ring = keyring({
      crypt: safeStorage,
      restart: () => {
        app.relaunch({ execPath: appImage ?? process.execPath, args: process.argv.slice(1) });
        app.quit();
      },
    });
    const keyringSince = since();
    ipc.sync('keyring-since', () => keyringSince);
    ipc.handle('keyring-seal', (_e, text, ask) => ring.seal(text, ask));
    ipc.handle('keyring-unseal', (_e, sealed, how) => ring.unseal(sealed, how ?? {}));
    // Chromium writes the page's storage by adding to a file, and what was written over stays in
    // it: the plain key too, after it was sealed. Emptying the storage makes a new file. The page
    // hands over all of it first, which is kept beside it until a later start has it back.
    const STORAGE_FILE = path.join(app.getPath('userData'), 'storage.json');
    ipc.handle('storage-renew', async (_e, all) => {
      if (!all || typeof all !== 'object' || !Object.values(all).every((v) => typeof v === 'string')) return false;
      const text = JSON.stringify(all);
      const beside = `${STORAGE_FILE}.new`;
      try {
        fs.writeFileSync(beside, text, { mode: 0o600, flush: true });
        fs.renameSync(beside, STORAGE_FILE);
        if (fs.readFileSync(STORAGE_FILE, 'utf8') !== text) throw new Error('not kept');
      } catch {
        fs.rmSync(STORAGE_FILE, { force: true });
        return false;
      }
      // The page writes everything again, whatever comes of it; with a no it asks again next time.
      return ses.clearStorageData({ storages: ['localstorage'] }).then(
        () => true,
        () => false,
      );
    });
    ipc.sync('storage-left', () => {
      try {
        return JSON.parse(fs.readFileSync(STORAGE_FILE, 'utf8'));
      } catch (e) {
        // There is none, or nothing in it. One that is there and could not be read just now, held by
        // a virus scanner say, is not the same: the page would take it for gone.
        return e.code === 'ENOENT' || e instanceof SyntaxError ? null : false;
      }
    });
    ipc.handle('storage-kept', () => {
      // What the page wrote may still be on its way to the disk.
      ses.flushStorageData();
      fs.rmSync(STORAGE_FILE, { force: true });
    });
    // The key to talk while another program is in front (talk.js). The page says which key and
    // when it is needed; it is told what the key does.
    const talk = talkKey({
      front: () => win.isDestroyed() || win.isFocused(),
      tell: (t) => win.isDestroyed() || win.webContents.send('talk', t),
      appId: DESKTOP_FILE.replace('.desktop', ''),
    });
    ipc.handle('talk-way', () => talk.way());
    ipc.on('talk-key', (_e, key) => void talk.set(keyOf(key)));
    // Windows says it here; on Linux the desktop says it over D-Bus (talk.js).
    powerMonitor.on('lock-screen', () => talk.lock(true));
    powerMonitor.on('unlock-screen', () => talk.lock(false));
    app.on('will-quit', () => talk.stop());
    // A pick that cannot be read is no reason to share every program: then no sound.
    ipc.handle('share-audio', (_e, on, pick = null) => (on === true && !pickOk(pick) ? null : shareAudio(on === true, pickOk(pick) ? pick : null)));
    // Null where sound cannot be picked by program: not Linux, or no PipeWire.
    ipc.handle('share-sources', async () => {
      if (process.platform !== 'linux') return null;
      // While a share runs the sweep asks the sound system every two seconds anyway.
      return shareSources((shareTimer && shareDump) || (await pwDump()), ourPids());
    });
    ipc.handle('share-pick', async (_e, pick = null) => {
      if (!pickOk(pick)) return false;
      sharePick = pick;
      await shareSweep?.();
      return true;
    });
    app.on('will-quit', () => {
      if (process.platform !== 'linux') return;
      try {
        for (const id of shareModules(execFileSync('pactl', ['list', 'short', 'modules'], { encoding: 'utf8' })))
          execFileSync('pactl', ['unload-module', id]);
      } catch {} // no pactl
    });

    // What the page sends is untrusted: strings only, cut short; a later notification with the same tag replaces the earlier one.
    const shown = new Map();
    const str = (v, n) => (typeof v === 'string' ? v.slice(0, n) : '');
    ipc.on('notify', (_e, n) => {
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
      keepShown(shown, tag, note);
      note.show();
    });

    // The taskbar icon blinks while the window is away; it stops when the window is focused. The
    // page can only start or stop it, and cannot start it on a window that is in front.
    ipc.on('flash', (_e, on) => {
      if (win.isDestroyed()) return;
      win.flashFrame(on === true && !win.isFocused());
    });

    // The window wears the theme's ground before the page has loaded, so it does not
    // start white. The page says which colour that is (lib/themes.ts); it is kept for next time.
    const lookFile = path.join(app.getPath('userData'), 'look.json');
    const colourOk = (c) => typeof c === 'string' && /^#[0-9a-f]{6}$/i.test(c);
    let background = '#262421'; // Moss, dark: what a first start shows
    try {
      const kept = JSON.parse(fs.readFileSync(lookFile, 'utf8')).background;
      if (colourOk(kept)) background = kept;
    } catch {
      // first start, or a file somebody edited: the default
    }
    ipc.on('background', (_e, colour) => {
      if (!colourOk(colour) || colour === background) return;
      background = colour;
      win.setBackgroundColor(colour);
      try {
        fs.writeFileSync(lookFile, JSON.stringify({ background }));
      } catch {
        // not kept: the next start shows the default until the page has loaded
      }
    });

    win = new BrowserWindow({
      width: 1100,
      height: 760,
      backgroundColor: background,
      autoHideMenuBar: true,
      icon: ICON, // X11 and Windows; Wayland takes it from the desktop entry
      webPreferences: {
        preload: path.join(import.meta.dirname, 'preload.js'),
        nodeIntegration: false,
        contextIsolation: true,
        sandbox: true,
        // No spell check: its dictionaries would come from a server of Google's. What keeps
        // them from being fetched is the session's empty list of languages, not this.
        spellcheck: false,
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
    win.webContents.setWindowOpenHandler(({ url, frameName }) => {
      // An empty window for a watched screen (`client/src/lib/apart.svelte.ts`), and nothing else:
      // it is drawn in by the page, and loads nothing itself.
      if (isScreenWindow(url, frameName))
        return {
          action: 'allow',
          overrideBrowserWindowOptions: {
            backgroundColor: '#000000',
            autoHideMenuBar: true,
            icon: ICON,
            minWidth: 200,
            minHeight: 120,
          },
        };
      external(url);
      return { action: 'deny' };
    });
    win.webContents.on('did-create-window', (screen) => {
      screenWindows.add(screen.webContents);
      screen.webContents.on('will-navigate', (e) => e.preventDefault());
      screen.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
      // It goes with the program's window.
      const close = () => screen.isDestroyed() || screen.destroy();
      win.once('closed', close);
      screen.once('closed', () => win.isDestroyed() || win.removeListener('closed', close));
    });
    win.on('focus', () => win.flashFrame(false));
    for (const event of ['focus', 'blur', 'show', 'hide', 'minimize', 'restore']) win.on(event, () => talk.turned());
    win.on('closed', () => talk.stop());
    // A page that is gone, or loaded anew, asked for nothing.
    win.webContents.on('render-process-gone', () => talk.stop());
    win.webContents.on('did-navigate', () => talk.stop());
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

  // Stand-in for globalShortcut.register / unregister while `fn` runs. Not `isRegistered`: once any key is held it answers true for every accelerator (Electron 44, Linux).
  const register = globalShortcut.register;
  const unregister = globalShortcut.unregister;
  const withKeys = async (reg, fn, unreg = []) => {
    globalShortcut.register = reg;
    globalShortcut.unregister = (a) => (unreg.push(a), unregister.call(globalShortcut, a));
    try {
      return await fn();
    } finally {
      globalShortcut.register = register;
      globalShortcut.unregister = unregister;
    }
  };

  await check('origin', async () => {
    const o = await run('location.origin');
    return o === ORIGIN ? '' : `origin is ${o}`;
  });
  await check('bridge', async () => {
    const r = await run(`[typeof window.schatterDesktop?.setVoiceState, typeof window.require, typeof window.schatterDesktop?.setBackground, window.schatterDesktop?.version]`);
    if (r[0] !== 'function' || r[1] !== 'undefined' || r[2] !== 'function') return `got ${r}`;
    // Asked while the page loads: the main process must know the page as its own by then.
    if (r[3] !== app.getVersion()) return `version is ${r[3]}`;
    const p = wc.getLastWebPreferences();
    if (p.nodeIntegration || !p.contextIsolation || !p.sandbox) return `webPreferences ${JSON.stringify(p)}`;
    // Not `p.spellcheck`, which Electron does not report: what counts is that no dictionary was asked for.
    const languages = wc.session.getSpellCheckerLanguages();
    return languages.length || dictionariesAsked ? `spell check in ${JSON.stringify(languages)}, ${dictionariesAsked} dictionaries asked for` : '';
  });
  await check('keyring', async () => {
    // Sealed and opened again where this system has a keyring, and said why where it has none. The
    // rules are keyring.check.mjs's, and starts with one that is locked or gone ../e2e/keyring.mjs's.
    const key = '5a'.repeat(32);
    const [bad, made] = await run(`Promise.all([schatterDesktop.seal('not a key'), schatterDesktop.seal('${key}')])`);
    if (bad.why !== 'wrong') return `sealed what is no key: ${JSON.stringify(bad)}`;
    if ('why' in made) return ['none', 'locked', 'late', 'asks'].includes(made.why) ? '' : `not sealed: ${made.why}`;
    const back = await run(`schatterDesktop.unseal(${JSON.stringify(made.sealed)})`);
    return back.text === key && !made.sealed.includes(key) ? '' : `came back as ${JSON.stringify(back)}`;
  });
  await check('ipc-sender', () => {
    // The page's own frame is heard; a frame inside it, a page from elsewhere and a frame that is gone are not.
    const ours = { parent: null, url: ORIGIN + '/' };
    const cases = [
      [{ senderFrame: wc.mainFrame }, true],
      [{ senderFrame: ours }, true],
      [{ senderFrame: { ...ours, parent: ours } }, false],
      [{ senderFrame: { ...ours, url: 'https://example.org/' } }, false],
      [{ senderFrame: { ...ours, url: 'app://schatter.example.org/' } }, false],
      [{ senderFrame: null }, false],
      [{}, false],
    ];
    const wrong = cases.findIndex(([e, want]) => fromApp(e) !== want);
    return wrong < 0 ? '' : `case ${wrong} is ${!cases[wrong][1]}`;
  });
  await check('permission', async () => {
    const s = await run(`navigator.permissions.query({ name: 'microphone' }).then((p) => p.state)`);
    return s === 'granted' ? '' : `microphone is ${s}`;
  });
  await check('booted', async () => {
    // The page is there before the client is: that loads once it is known who one is (main.ts).
    for (let i = 0; i < 50; i++) {
      if ((await run(`document.querySelector('#app')?.children.length`)) > 0) return '';
      await new Promise((r) => setTimeout(r, 100));
    }
    return 'the client did not render';
  });
  await check('gpu-encoding', async () => {
    if (process.platform !== 'linux') return (await run(`schatterDesktop.gpuEncoding()`)) === null ? '' : 'offered where there is nothing to switch';
    // Asked for now, in effect from the next start; and back, so that the check leaves nothing behind.
    const before = await run(`schatterDesktop.gpuEncoding()`);
    const kept = (await run(`schatterDesktop.setGpuEncoding(true)`)) && JSON.parse(fs.readFileSync(ENCODING_FILE, 'utf8')).gpu === true;
    const during = await run(`schatterDesktop.gpuEncoding()`);
    await run(`schatterDesktop.setGpuEncoding(${before?.on === true})`);
    const after = await run(`schatterDesktop.gpuEncoding()`);
    const ok = kept && during.on === true && during.running === before.running && after.on === before.on;
    return ok ? '' : `before ${JSON.stringify(before)}, kept ${kept}, during ${JSON.stringify(during)}, after ${JSON.stringify(after)}`;
  });
  await check('camera', async () => {
    const ours = ORIGIN + '/';
    const mic = permit('media', ours, { mediaTypes: ['audio'] }) && permit('media', ours, { mediaType: 'audio' });
    const screen = permit('media', ours, { mediaTypes: [] });
    // Nobody pressed anything: no camera, however it is asked for, and the page cannot say so.
    const forms = [{ mediaTypes: ['video'] }, { mediaTypes: ['audio', 'video'] }, { mediaType: 'video' }];
    const cam = forms.filter((d) => permit('media', ours, d));
    const open = `navigator.mediaDevices.getUserMedia({ video: true }).then((s) => (s.getTracks().forEach((t) => t.stop()), 'granted'), (e) => e.name)`;
    const asked = await run(open);
    const unpressed = await run(`new Promise((r) => setTimeout(r, 6000)).then(() => schatterDesktop.allowCamera())`);
    if (!mic || !screen || cam.length || asked === 'granted' || unpressed !== false || lens.until) {
      return `microphone ${mic}, screen ${screen}, camera granted for ${JSON.stringify(cam)}, asked: ${asked}, without a press: ${unpressed}`;
    }
    // A press opens it once: not with the microphone, not for another page, not a second time, not late.
    const pressed = await wc.executeJavaScript(`schatterDesktop.allowCamera()`, true);
    const left = lens.until - Date.now();
    const both = permit('media', ours, forms[1]);
    const foreign = permit('media', 'https://example.org/', forms[0]);
    const once = permit('media', ours, forms[0]);
    const twice = permit('media', ours, forms[0]);
    lens.until = Date.now() - 1;
    const late = permit('media', ours, forms[0]);
    const named = permit('media', ours, forms[2]);
    lens.until = 0;
    // And asked for as the page does it: a machine without a camera has none to open, and says so.
    const real = await wc.executeJavaScript(`schatterDesktop.allowCamera().then(() => ${open})`, true);
    const again = await run(open);
    const ok = pressed === true && left > 0 && left <= LENS_MS && !both && !foreign && once && !twice && !late && named && real !== 'NotAllowedError' && again !== 'granted';
    return ok ? '' : `pressed ${pressed}, opened ${real}, then ${again}, ${left} ms, with the microphone ${both}, foreign ${foreign}, once ${once}, twice ${twice}, late ${late}, names ${named}`;
  });
  await check('notify-kept', () => {
    const shown = new Map();
    for (let i = 0; i < 1000; i++) keepShown(shown, `tag ${i}`, { i });
    keepShown(shown, 'tag 990', { again: true });
    const ok = shown.size === SHOWN_MAX && shown.has('tag 999') && !shown.has('tag 949') && [...shown.keys()].at(-1) === 'tag 990';
    return ok ? '' : `${shown.size} kept, newest ${[...shown.keys()].at(-1)}`;
  });
  await check('fullscreen', () => {
    const ok = permit('fullscreen', ORIGIN + '/') && permit('clipboard-sanitized-write', ORIGIN + '/');
    const foreign = permit('fullscreen', 'https://example.org/');
    return ok && !foreign ? '' : `ours ${ok}, foreign ${foreign}`;
  });
  await check('sources', () => {
    const ids = orderSources([{ id: 'window:1' }, { id: 'screen:0' }, { id: 'window:2' }, { id: 'screen:1' }]).map((s) => s.id);
    return ids.join() === 'screen:0,screen:1,window:1,window:2' ? '' : `order ${ids}`;
  });
  await check('share-title', async () => {
    // A window's own name and nothing else: no screen, nothing of the portal's, nothing that is not text.
    const cases = [
      [{ id: 'window:7:0', name: '  Factorio  ' }, false, 'Factorio'],
      [{ id: 'screen:0:0', name: 'Screen 1' }, false, null],
      [{ id: 'window:7:0', name: 'Factorio' }, true, null],
      [{ id: 'window:7:0', name: '   ' }, false, null],
      [{ id: 'window:7:0', name: 7 }, false, null],
      [{ id: 'window:7:0' }, false, null],
      [{ name: 'Factorio' }, false, null],
      [undefined, false, null],
      [{ id: 'window:7:0', name: 'x'.repeat(1 << 20) }, false, 'x'.repeat(TITLE_MAX)],
      [{ id: 'window:7:0', name: '\u{1f980}'.repeat(500) }, false, '\u{1f980}'.repeat(TITLE_MAX)],
    ];
    const wrong = cases.findIndex(([video, wayland, want]) => sourceTitle(video, wayland) !== want);
    if (wrong >= 0) return `case ${wrong} is ${JSON.stringify(sourceTitle(cases[wrong][0], cases[wrong][1]))?.slice(0, 40)}`;
    // Where windows have no names the page has nothing to ask, and shows no setting for it.
    if (process.platform === 'linux' && process.env.XDG_SESSION_TYPE === 'wayland')
      return (await run(`typeof schatterDesktop.shareTitle`)) === 'undefined' ? '' : 'offered on Wayland';
    // Handed to the page once, and then forgotten.
    shareTitle = 'bank statement – Firefox';
    const taken = [await run(`schatterDesktop.shareTitle()`), await run(`schatterDesktop.shareTitle()`)];
    return taken[0] === 'bank statement – Firefox' && taken[1] === null && shareTitle === null ? '' : `taken ${JSON.stringify(taken)}, kept ${shareTitle}`;
  });
  await check('share-audio', async () => {
    // Which ports get linked: ours left out, mono to both sides, left to left.
    const node = (id, cls, pid, name) => ({ id, type: 'PipeWire:Interface:Node', info: { props: { 'media.class': cls, 'application.process.id': pid, 'node.name': name } } });
    const port = (id, of, direction, ch) => ({ id, type: 'PipeWire:Interface:Port', info: { direction, props: { 'node.id': of, 'audio.channel': ch } } });
    const dump = [
      node(1, 'Audio/Source/Virtual', 0, SHARE), port(10, 1, 'input', 'FL'), port(11, 1, 'input', 'FR'), port(12, 1, 'output', 'FL'),
      node(2, 'Stream/Output/Audio', 500, 'game'), port(20, 2, 'output', 'FL'), port(21, 2, 'output', 'FR'),
      node(3, 'Stream/Output/Audio', 600, 'mono'), port(30, 3, 'output', 'MONO'),
      node(4, 'Stream/Output/Audio', 700, 'us'), port(40, 4, 'output', 'FL'),
      node(5, 'Stream/Input/Audio', 800, 'recorder'), port(50, 5, 'output', 'FL'),
    ];
    const linked = (pick) => shareLinks(dump, new Set([700]), pick).map((l) => l.join('>')).join();
    if (linked(null) !== '20>10,21>11,30>10,30>11') return `links ${linked(null)}`;
    // Picked by name: only that program, and nobody when nobody is picked.
    if (linked(['mono', 'us']) !== '30>10,30>11' || linked([]) !== '') return `picked links ${linked(['mono', 'us'])}; none: ${linked([])}`;
    // What can be picked: every other program once, under the name it gave rather than its file.
    const named = [
      ...dump,
      { id: 6, type: 'PipeWire:Interface:Node', info: { props: { 'media.class': 'Stream/Output/Audio', 'application.process.id': 900, 'application.name': 'Player', 'application.process.binary': 'player-bin', 'node.name': 'x', 'media.name': '/home/me/A song' } } },
      { id: 7, type: 'PipeWire:Interface:Node', info: { props: { 'media.class': 'Stream/Output/Audio', 'application.process.id': 900, 'application.name': 'Player', 'media.name': 'Another' } } },
    ];
    const offered = shareSources(named, new Set([700])).map((x) => `${x.name}:${x.title}`).join();
    if (offered !== 'game:,mono:,Player:A song') return `sources ${offered}`;
    if (pickOk(null) !== true || pickOk(['a']) !== true || pickOk('a') || pickOk([1]) || pickOk(['x'.repeat(81)])) return 'a pick that is no list of names was taken';
    // The real thing, where there is PipeWire: the microphone appears, the page can open it, and it goes away again.
    const sources = async () => (await exec('pactl', ['list', 'short', 'sources'])).stdout;
    const before = await exec('pactl', ['get-default-source']).then((r) => r.stdout, () => null);
    if (before === null) return ''; // no PipeWire here (CI)
    const label = await run(`schatterDesktop.shareAudio(true)`);
    if (label !== SHARE_LABEL || !(await sources()).includes(SHARE)) return `no source, label ${label}`;
    const opened = await run(`(async () => {
      for (let i = 0; i < 10; i++) {
        const d = (await navigator.mediaDevices.enumerateDevices()).find((x) => x.kind === 'audioinput' && x.label.includes(${JSON.stringify(SHARE_LABEL)}));
        if (d) { const s = await navigator.mediaDevices.getUserMedia({ audio: { deviceId: { exact: d.deviceId } } }); const n = s.getAudioTracks().length; s.getTracks().forEach((t) => t.stop()); return n; }
        await new Promise((r) => setTimeout(r, 200));
      }
      return 'not listed';
    })()`);
    const during = (await exec('pactl', ['get-default-source'])).stdout;
    // SCHATTER_TONE=1: play some quiet seconds of a tone as another program and listen for it in
    // the page: with every program heard, with none, with another one picked, and with this one.
    let heard = '';
    if (process.env.SCHATTER_TONE) {
      const wav = path.join(app.getPath('temp'), 'schatter-tone.wav');
      const n = 48000 * 40;
      const head = Buffer.alloc(44);
      head.write('RIFF', 0), head.writeUInt32LE(36 + n * 2, 4), head.write('WAVEfmt ', 8), head.writeUInt32LE(16, 16);
      head.writeUInt16LE(1, 20), head.writeUInt16LE(1, 22), head.writeUInt32LE(48000, 24), head.writeUInt32LE(96000, 28);
      head.writeUInt16LE(2, 32), head.writeUInt16LE(16, 34), head.write('data', 36), head.writeUInt32LE(n * 2, 40);
      const pcm = Buffer.alloc(n * 2);
      for (let i = 0; i < n; i++) pcm.writeInt16LE(Math.round(Math.sin((i * 2 * Math.PI * 440) / 48000) * 16000), i * 2);
      fs.writeFileSync(wav, Buffer.concat([head, pcm]));
      const player = spawn('pw-play', ['--volume', '0.05', wav]);
      // The page opens the microphone once, as a share does, and says how loud the loudest moment
      // within `tenths` of a second was, after whatever was still on its way.
      await run(`(async () => {
        const d = (await navigator.mediaDevices.enumerateDevices()).find((x) => x.kind === 'audioinput' && x.label.includes(${JSON.stringify(SHARE_LABEL)}));
        const s = await navigator.mediaDevices.getUserMedia({ audio: { deviceId: { exact: d.deviceId }, echoCancellation: false, noiseSuppression: false, autoGainControl: false } });
        const ctx = new AudioContext(); const a = ctx.createAnalyser(); ctx.createMediaStreamSource(s).connect(a);
        window.__ear = { s, ctx, a };
      })()`);
      const listen = (tenths) =>
        run(`(async () => {
        const { a } = window.__ear; const buf = new Float32Array(a.fftSize); let peak = 0;
        await new Promise((r) => setTimeout(r, 500));
        for (let i = 0; i < ${tenths}; i++) { await new Promise((r) => setTimeout(r, 100)); a.getFloatTimeDomainData(buf); for (const v of buf) peak = Math.max(peak, Math.abs(v)); }
        return peak;
      })()`);
      const peak = await listen(40);
      console.log(`TONE peak ${peak.toFixed(4)}`);
      if (!(peak > 0.005)) heard = `tone not heard, peak ${peak}`;
      const offered = (await run(`schatterDesktop.shareSources()`))?.map((x) => x.name) ?? [];
      const peaks = [];
      for (const pick of [[], ['some other program'], ['pw-play'], null]) {
        await run(`schatterDesktop.sharePick(${JSON.stringify(pick)})`);
        peaks.push(await listen(10));
      }
      console.log(`TONE picked: none ${peaks[0].toFixed(4)}, another ${peaks[1].toFixed(4)}, this one ${peaks[2].toFixed(4)}, all ${peaks[3].toFixed(4)}; offered ${offered}`);
      if (!heard && !offered.includes('pw-play')) heard = `the player is not offered: ${offered}`;
      if (!heard && !(peaks[0] < 0.001 && peaks[1] < 0.001 && peaks[2] > 0.005 && peaks[3] > 0.005)) heard = `picking programs: ${peaks}`;
      await run(`window.__ear.s.getTracks().forEach((t) => t.stop()), window.__ear.ctx.close()`);
      player.kill();
      fs.rmSync(wav, { force: true });
    }
    await run(`schatterDesktop.shareAudio(false)`);
    if (heard) return heard;
    const left = (await sources()).includes(SHARE);
    return opened === 1 && during === before && !left ? '' : `opened ${opened}, default microphone changed ${during !== before}, left behind ${left}`;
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
  await check('screen-window', async () => {
    // An empty window by the name the page gives a watched screen's, which it draws in; by no
    // other name and with no address, and that window opens none itself.
    const within = (what, promise) =>
      Promise.race([promise, new Promise((_, no) => setTimeout(() => no(new Error(`${what}: no answer`)), 3000))]);
    const pressed = (js) => wc.executeJavaScript(js, true);
    const made = new Promise((resolve) => wc.once('did-create-window', resolve));
    const opened = await within(
      'opening',
      pressed(`window.__screen = window.open('', 'schatter-screen-1', 'popup,width=320,height=180'); !!window.__screen`),
    );
    if (!opened) return 'refused';
    const screen = await within('the window', made);
    const inside = await within(
      'drawing',
      run(`(() => {
        const d = window.__screen.document;
        d.body.textContent = 'drawn';
        return [d.location.href, d.body.textContent, window.__screen.open('', 'schatter-screen-2') === null].join();
      })()`),
    );
    const others = await within(
      'other windows',
      pressed(
        `['x', 'schatter-screen-', 'schatter-screen-1x'].map((n) => window.open('', n)).concat(window.open('/', 'schatter-screen-3')).some((w) => w)`,
      ),
    );
    // Full screen as its button asks for it, and nothing else that has to be asked for.
    const inIt = (js) => screen.webContents.executeJavaScript(js, true);
    const full = await within('full screen', inIt(`document.body.requestFullscreen().then(() => 'full', (e) => String(e))`));
    const notes = await within('notifications', inIt(`Notification.requestPermission()`));
    const closed = new Promise((resolve) => screen.once('closed', resolve));
    await within('closing', run('window.__screen.close()'));
    await within('the end', closed);
    if (inside !== 'about:blank,drawn,true') return `inside: ${inside}`;
    if (full !== 'full') return `full screen: ${full}`;
    if (notes === 'granted') return 'it may show notifications';
    return others ? 'another window was opened' : '';
  });
  await check('csp', async () => {
    const got = await run(`fetch('/').then((r) => r.headers.get('content-security-policy'))`);
    const want = process.env.SCHATTER_CSP;
    if (!want) return 'SCHATTER_CSP not set';
    return got === want ? '' : `header ${got}`;
  });
  await check('single', () => {
    const child = spawn(process.execPath, [import.meta.dirname, '--probe-lock', ...process.argv.filter((a) => /^--(ozone|no-sandbox)/.test(a))]);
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
    if (!trayLines.includes('muted nodot') || !trayLines.includes('muted dot')) return `saw ${trayLines}`;
    // A name that is only inherited ('toString') is not a state.
    const before = trayLines.length;
    await run(`schatterDesktop.setVoiceState('toString')`);
    await new Promise((r) => setTimeout(r, 300));
    if (trayLines.length !== before) return `'toString' changed the tray: ${trayLines.slice(before)}`;
    await run(`schatterDesktop.setVoiceState('deaf')`);
    await new Promise((r) => setTimeout(r, 300));
    return trayLines.at(-1) === 'deaf dot' ? '' : `tray stopped answering: ${trayLines.slice(before)}`;
  });
  await check('words', async () => {
    // The page names the tray's words. Only known names, only text, cut short, nothing a menu cannot show.
    const before = { ...words };
    await run(`schatterDesktop.setWords({ mute: 'Stummschalten', quit: 7, deaf: '', toString: 'x', nope: 'y', leave: 'a\\u0000b', show: 'x'.repeat(500) })`);
    await new Promise((r) => setTimeout(r, 300));
    const got = { ...words };
    for (const bad of [null, 'text', 3, [], { mute: { toString: () => 'x' } }]) await run(`schatterDesktop.setWords(${JSON.stringify(bad)})`);
    await new Promise((r) => setTimeout(r, 300));
    const want = { ...before, mute: 'Stummschalten', leave: 'a b', show: 'x'.repeat(40) };
    const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
    Object.assign(words, before);
    return same(got, want) && same(Object.keys(got), Object.keys(before)) ? '' : `words became ${JSON.stringify(got)}`;
  });
  await check('keys', async () => {
    const log = [];
    const spy = (a, f) => (log.push([a, register.call(globalShortcut, a, f)]), log.at(-1)[1]);
    const r = await withKeys(spy, () => run(`schatterDesktop.setKeys({ mute: 'Control+Alt+F11', deafen: null })`));
    return r?.length === 0 && log.length === 1 && log[0][0] === 'Control+Alt+F11' && log[0][1] === true
      ? ''
      : `refused ${r}, register calls ${JSON.stringify(log)}`;
  });
  await check('keys-refused', async () => {
    const unreg = [];
    let r;
    await withKeys(() => false, async () => (r = await run(`schatterDesktop.setKeys({ mute: 'Control+Alt+F10', deafen: null })`)), unreg);
    return r.join() === 'mute' && !unreg.includes('Control+Alt+F11') ? '' : `refused ${r}, unregistered ${unreg}`;
  });
  await check('key-event', async () => {
    await run(`window.gotKeys = []; schatterDesktop.onKey((k) => gotKeys.push(k))`);
    wc.send('key', 'mute');
    await new Promise((r) => setTimeout(r, 300));
    const got = await run('gotKeys');
    return got.join() === 'mute' ? '' : `page got ${got}`;
  });
  await check('keys-rule', async () => {
    const tried = [];
    let got;
    await withKeys((a) => (tried.push(a), false), async () => {
      got = [];
      for (const k of ['A', 'Shift+A', 'Control+Tab', 'Control+Space', 'Alt+Tab'])
        got.push((await run(`schatterDesktop.setKeys({ mute: '${k}', deafen: null })`)).join());
    });
    return got.every((g) => g === 'mute') && !tried.length ? '' : `got ${got}, tried to register ${tried}`;
  });
  await check('talk', async () => {
    // How the key to talk can be heard here; that needs the system's library in this process. The
    // rules are talk.check.mjs's, and the key held in another program is ../e2e/talk.mjs's.
    const way = await run(`schatterDesktop.talkWay()`);
    const here = process.platform === 'win32' || (process.platform === 'linux' && process.env.XDG_SESSION_TYPE !== 'wayland' && !process.env.WAYLAND_DISPLAY);
    if (here ? way !== 'look' : !['portal', 'none', null].includes(way)) return `the way is ${way}`;
    await run(`window.gotTalk = []; schatterDesktop.onTalk((t) => gotTalk.push(t.state)), 0`);
    for (const bad of ['7', '"F8"', '{ code: "../x", call: true }', '[]']) await run(`schatterDesktop.setTalkKey(${bad})`);
    await new Promise((r) => setTimeout(r, 200));
    if (way !== 'look') return '';
    // A key this keyboard does not have is said to be none; one it has is not looked at with no call.
    await run(`schatterDesktop.setTalkKey({ code: 'Nonsense', types: null, call: false, words: '' })`);
    await new Promise((r) => setTimeout(r, 200));
    await run(`schatterDesktop.setTalkKey({ code: 'F8', types: null, call: false, words: '' })`);
    await new Promise((r) => setTimeout(r, 200));
    await run(`schatterDesktop.setTalkKey(null)`);
    const got = await run('gotTalk');
    return got.join() === 'refused,off' ? '' : `the page was told ${got}`;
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
  await check('flash', async () => {
    const calls = [];
    const flashFrame = win.flashFrame;
    let focused = false;
    const isFocused = win.isFocused;
    win.flashFrame = (on) => calls.push(on);
    win.isFocused = () => focused;
    try {
      // Only a boolean true starts it, and never on a window in front; focus stops it.
      for (const v of [true, 'yes', 1, {}, false]) await run(`schatterDesktop.flash(${JSON.stringify(v)})`);
      await new Promise((r) => setTimeout(r, 300));
      focused = true;
      await run(`schatterDesktop.flash(true)`);
      await new Promise((r) => setTimeout(r, 300));
      win.emit('focus');
    } finally {
      win.flashFrame = flashFrame;
      win.isFocused = isFocused;
    }
    // The page itself stops it too when it sees the focus, which may add more of the same.
    return calls.length >= 7 && calls[0] === true && calls.slice(1).every((c) => c === false) ? '' : `flashFrame calls ${calls}`;
  });
  await check('trim', async () => {
    // Out of sight and not in voice, the page is told to trim, once; not in a call, and not when the window is back in time.
    const told = [];
    const send = wc.send;
    wc.send = (channel, ...args) => (told.push(channel), send.call(wc, channel, ...args));
    const wait = () => new Promise((r) => setTimeout(r, TRIM_AFTER_MS * 3));
    const trims = () => told.filter((c) => c === 'trim').length;
    const seen = [];
    try {
      await run(`schatterDesktop.setVoiceState('off')`);
      win.hide();
      await wait();
      seen.push(trims()); // 1: away
      await wait();
      seen.push(trims()); // 1: and only once
      await run(`schatterDesktop.setVoiceState('live')`);
      await wait();
      seen.push(trims()); // 1: a call began while away
      await run(`schatterDesktop.setVoiceState('off')`);
      await wait();
      seen.push(trims()); // 2: it ended while away
      win.show();
      win.hide();
      win.show();
      await wait();
      seen.push(trims()); // 2: back before the time was up
      await run(`schatterDesktop.setVoiceState('muted')`);
      win.hide();
      await wait();
      seen.push(trims()); // 2: away in a call
    } finally {
      wc.send = send;
      win.show();
    }
    // The page is still the page: what it kept is there, and it answers.
    const alive = await run(`[document.querySelector('#app')?.children.length > 0, typeof schatterDesktop.setVoiceState]`);
    return seen.join() === '1,1,1,2,2,2' && alive[0] && alive[1] === 'function' ? '' : `trims ${seen}, page ${alive}`;
  });
  // Chromium takes a server's certificate on its key's word, for the page's connections and the
  // app's own, and another's for none (what is taken for a word: vouch.check.mjs).
  await check('vouch', async () => {
    const { createHash, generateKeyPairSync, sign, X509Certificate } = await import('node:crypto');
    const https = await import('node:https');
    const person = () => {
      const { publicKey, privateKey } = generateKeyPairSync('ed25519');
      return { id: publicKey.export({ type: 'spki', format: 'der' }).subarray(-32).toString('hex'), privateKey };
    };
    const [its, other] = [person(), person()];
    const pair = (n) => ({ key: fs.readFileSync(path.join(process.env.SCHATTER_CERTS, `${n}-key.pem`)), cert: fs.readFileSync(path.join(process.env.SCHATTER_CERTS, `${n}-cert.pem`)) });
    const heard = [];
    let show;
    const server = https.createServer(pair(1), (req, res) => {
      const nonce = new URL(req.url, 'https://x').searchParams.get('nonce');
      if (!req.url.startsWith('/api/tls?')) heard.push(req.url);
      const text = tlsPayload(nonce, createHash('sha256').update(new X509Certificate(show.cert).raw).digest('hex'));
      res.writeHead(200, { 'access-control-allow-origin': '*', connection: 'close' });
      res.end(JSON.stringify({ server: show.who.id, sig: sign(null, Buffer.from(text), show.who.privateKey).toString('hex') }));
    });
    server.on('upgrade', (req, socket) => {
      const accept = createHash('sha1').update(`${req.headers['sec-websocket-key']}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`).digest('base64');
      socket.write(`HTTP/1.1 101 x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`);
    });
    const now = (n, who) => server.setSecureContext((show = { ...pair(n), who }));
    now(1, its);
    await new Promise((r) => server.listen(0, '127.0.0.1', r));
    const base = `https://127.0.0.1:${server.address().port}`;
    const page = (js) => run(`(async () => { try { return await (${js}); } catch { return 'no'; } })()`);
    const look = async (id, byKey) => JSON.stringify(await page(`schatterDesktop.lookAt('${base}', ${JSON.stringify(id)}, ${byKey}, false)`));
    const got = (to) => page(`fetch('${base}/${to}', { signal: AbortSignal.timeout(1500) }).then((r) => r.status)`);
    try {
      if ((await look(null, false)) !== `{"state":"new","id":"${its.id}"}`) return 'a new server was not asked about';
      if ((await got('early')) !== 'no') return 'reached before its key was taken';
      if ((await look(its.id, true)) !== '{"state":"go"}') return 'its key was not taken';
      if ((await got('f')) !== 200) return 'the page does not reach it';
      const socket = await page(`new Promise((ok, no) => { const ws = new WebSocket('${base.replace('https', 'wss')}/ws'); ws.onopen = () => (ws.close(), ok('open')); ws.onerror = no; })`);
      if (socket !== 'open') return 'no WebSocket to it';
      if ((await net.fetch(`${base}/desktop/x`)).status !== 200) return 'the app itself does not reach it';
      if (!(await page(`schatterDesktop.tookKey('${base}')`))) return 'it is not said whose word it was';
      heard.length = 0;
      // Someone else there, who passes for nobody: not for the page, not for the app.
      now(2, other);
      if ((await got('secret')) !== 'no') return 'another server was reached by the page';
      if ((await net.fetch(`${base}/desktop/x`, { signal: AbortSignal.timeout(1500) }).catch(() => 'no')) !== 'no') return 'another server was reached by the app';
      if (heard.length) return `another server heard ${heard}`;
      if ((await look(its.id, true)) !== '{"state":"changed"}') return 'another server is not said to be one';
      // A refusal is not remembered against a server the person takes after all.
      if ((await look(other.id, true)) !== '{"state":"go"}' || (await got('f')) !== 200) return 'a server taken later stays refused';
      return '';
    } finally {
      server.closeAllConnections();
      server.close();
    }
  });
  // A certificate taken for one host stays that host's: HTTP/2 would send what is for another
  // over the connection it was taken on, if it names that one too and the way there leads to the
  // same place, as whoever holds the network can have it (docs/ARCHITECTURE.md, same section).
  await check('vouch-names', async () => {
    const { createHash, generateKeyPairSync, sign, X509Certificate } = await import('node:crypto');
    const { createSecureServer } = await import('node:http2');
    const { publicKey, privateKey } = generateKeyPairSync('ed25519');
    const id = publicKey.export({ type: 'spki', format: 'der' }).subarray(-32).toString('hex');
    const [key, cert] = ['key', 'cert'].map((f) => fs.readFileSync(path.join(process.env.SCHATTER_CERTS, `names-${f}.pem`)));
    const hash = createHash('sha256').update(new X509Certificate(cert).raw).digest('hex');
    const heard = [];
    const server = createSecureServer({ key, cert, allowHTTP1: true, settings: { enableConnectProtocol: true } }, (req, res) => {
      heard.push(`${req.authority || req.headers.host} ${req.method} ${req.httpVersion}`);
      const nonce = new URL(req.url || '/', 'https://x').searchParams.get('nonce');
      res.writeHead(200, { 'access-control-allow-origin': '*', 'content-type': nonce ? 'application/json' : 'image/svg+xml' });
      res.end(nonce ? JSON.stringify({ server: id, sig: sign(null, Buffer.from(tlsPayload(nonce, hash)), privateKey).toString('hex') }) : '<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>');
    });
    // A WebSocket in HTTP/2 is a CONNECT, which the handler above is not given.
    server.on('connect', (req, res) => {
      heard.push(`${req.authority} CONNECT ${req.httpVersion}`);
      res.writeHead(200);
    });
    await new Promise((r) => server.listen(0, '127.0.0.1', r));
    const { port } = server.address();
    const [evil, victim] = ['evil', 'victim'].map((n) => `https://${n}.test:${port}`);
    // Chromium is sent to this computer for both (`--host-resolver-rules` in check.mjs); so is this.
    const { askAt } = vouched;
    vouched.askAt = (base) => askAt(base.replace(/[a-z]+\.test/, '127.0.0.1'));
    try {
      await vouched.lookAt(evil, id, true, false);
      await vouched.lookAt(victim, 'ab'.repeat(32), false, false);
      heard.length = 0;
      const picture = await run(`new Promise((done) => { const i = new Image(); i.onload = () => done('shown'); i.onerror = () => done('not shown'); i.src = '${evil}/x.svg'; })`);
      if (picture !== 'shown') return 'the picture of the server itself did not come';
      await run(`new Promise((done) => { const ws = new WebSocket('${victim.replace('https', 'wss')}/ws'); ws.onopen = ws.onerror = () => done(); setTimeout(done, 1500); })`);
      await run(`fetch('${victim}/f', { credentials: 'include', signal: AbortSignal.timeout(1500) }).catch(() => {}).then(() => 0)`);
      const arrived = heard.filter((h) => h.startsWith('victim'));
      return arrived.length ? `what was for another host arrived: ${arrived}` : '';
    } finally {
      vouched.askAt = askAt;
      server.closeAllConnections?.();
      server.close();
    }
  });
  await check('update', async () => {
    const { createHash, generateKeyPairSync, sign } = await import('node:crypto');
    // A release key of this check's own, and another that the app does not know.
    const [ours, theirs] = [generateKeyPairSync('ed25519'), generateKeyPairSync('ed25519')];
    const KEY = ours.publicKey.export({ type: 'spki', format: 'der' }).subarray(-32).toString('hex');
    const signed = (o, by = ours) => ({ ...o, sig: sign(null, signedText({ ...o, file: String(o.url).split('/').pop() }), by.privateKey).toString('hex') });
    const body = Buffer.from('a package '.repeat(5000));
    const sha256 = createHash('sha256').update(body).digest('hex');
    const good = signed({ url: 'https://chat.example/desktop/Schatter-9.0.0.AppImage', sha256, size: body.length, version: '9.0.0' });
    const setup = signed({ ...good, url: 'https://chat.example/desktop/Schatter-9.0.0-setup.exe' });
    // What a server may say about a package, and all it may not.
    if (offerOk(good, 'linux', '0.1.0', KEY)?.host !== 'chat.example') return 'a sound offer was refused';
    const bad = [
      null, 'text', [], {},
      { ...good, url: 'http://chat.example/desktop/Schatter-9.0.0.AppImage' },
      { ...good, url: 'file:///desktop/Schatter-9.0.0.AppImage' },
      { ...good, url: 'https://chat.example/desktop/Schatter-9.0.0-setup.exe' },
      { ...good, url: 'https://chat.example/desktop/../desktop/x/Schatter-9.0.0.AppImage?x' },
      { ...good, url: 'https://chat.example/files/Schatter-9.0.0.AppImage' },
      { ...good, url: 'https://me:secret@chat.example/desktop/Schatter-9.0.0.AppImage' },
      { ...good, url: 'https://chat.example/desktop/Schatter-9.0.0.AppImage#x' },
      { ...good, url: 7 },
      { ...good, version: '9.0' }, { ...good, version: '0.1.0' }, { ...good, version: '0.0.9' }, { ...good, version: 9 },
      { ...good, sha256: sha256.slice(1) }, { ...good, sha256: 'z'.repeat(64) }, { ...good, sha256: null },
      { ...good, size: 0 }, { ...good, size: -1 }, { ...good, size: 1.5 }, { ...good, size: 2 ** 31 }, { ...good, size: '5' },
    ];
    // Signed as they stand, so that each is refused for what is wrong with it and not for want of a signature.
    const taken = bad.findIndex((o) => offerOk(o?.url ? signed(o) : o, 'linux', '0.1.0', KEY) !== null);
    if (taken >= 0) return `took offer ${JSON.stringify(bad[taken])}`;
    // What the release key did not sign: no signature, one of another key, one of another package.
    const unsigned = [
      { ...good, sig: undefined }, { ...good, sig: null }, { ...good, sig: '' }, { ...good, sig: 7 }, { ...good, sig: [good.sig] },
      { ...good, sig: good.sig.slice(2) }, { ...good, sig: '0'.repeat(128) }, signed(good, theirs),
      { ...good, sha256: 'b'.repeat(64) }, { ...good, size: good.size + 1 }, { ...good, sig: setup.sig },
      { ...good, version: '9.0.1', url: 'https://chat.example/desktop/Schatter-9.0.1.AppImage' },
    ];
    const forged = unsigned.findIndex((o) => offerOk(o, 'linux', '0.1.0', KEY) !== null);
    if (forged >= 0) return `took what is not signed: ${JSON.stringify(unsigned[forged])}`;
    // Another server may pass the same package on; without a release key nothing is taken, and the app's own does not know this check's.
    if (!offerOk({ ...good, url: good.url.replace('chat.example', 'other.example') }, 'linux', '0.1.0', KEY)) return 'a signed package from another server was refused';
    if (['', null, 'zz', KEY.slice(2)].some((k) => offerOk(good, 'linux', '0.1.0', k)) || offerOk(good, 'linux', '0.1.0')) return 'took an offer without the right release key';
    if (offerOk(good, 'win32', '0.1.0', KEY) || !offerOk(setup, 'win32', '0.1.0', KEY)) return 'the package of another system';
    if (!newer('0.10.0', '0.9.0') || newer('1.0.0', '1.0.0') || newer('1.0', '0.1.0')) return 'versions are compared wrongly';
    // The page: a copy that is not installed cannot update itself, whatever it is handed.
    const page = await run(`(async () => [schatterDesktop.canUpdate, await schatterDesktop.update(${JSON.stringify(good)}), await schatterDesktop.update(null), await schatterDesktop.restartToUpdate(), schatterDesktop.offerSigned(${JSON.stringify(process.platform === 'win32' ? setup : good)}), schatterDesktop.offerSigned(null)])()`);
    if (page.join() !== 'false,refused,refused,false,false,false') return `the page got ${page}`;
    // The download, from senders that keep their word and ones that do not.
    const dir = fs.mkdtempSync(path.join(app.getPath('temp'), 'schatter-update-check-'));
    try {
      const o = offerOk(good, 'linux', '0.1.0', KEY);
      const sends = (chunks, status = 200) => async () => new Response(new ReadableStream({ start: (c) => (chunks.forEach((x) => c.enqueue(x)), c.close()) }), { status });
      const file = path.join(dir, 'loaded');
      const parts = [];
      if (!(await download(o, file, sends([body.subarray(0, 100), body.subarray(100)]), (p) => parts.push(p))) || !(await intact(o, file))) return 'a sound package was not loaded';
      if (parts.at(-1) !== 100 || parts.length > 101) return `progress ${parts}`;
      // A file that is there is neither written over nor removed.
      if ((await download(o, file, sends([body]))) || !fs.existsSync(file)) return 'wrote over a file that was there';
      fs.rmSync(file);
      const other = Buffer.from(body);
      other[7] ^= 1;
      const cases = {
        'another content': sends([other]),
        'too short': sends([body.subarray(1)]),
        'too long': sends([body, Buffer.from('x')]),
        'not there': sends([body], 404),
        'no answer': () => Promise.reject(new Error('down')),
        'a sender that falls silent': async () => new Response(new ReadableStream({ start: (c) => c.enqueue(body.subarray(0, 10)) })),
      };
      for (const [name, fetchFn] of Object.entries(cases)) {
        if ((await download(o, file, fetchFn, () => {}, 300)) || fs.existsSync(file)) return `${name}: taken, or something was left behind`;
      }
      // The whole way but the restart: loaded once, a second offer meanwhile is refused.
      update = null;
      const mine = process.platform === 'win32' ? setup : good;
      const first = await loadUpdate(mine, true, sends([body]), () => {}, KEY);
      const again = await loadUpdate(mine, true, sends([other]), () => {}, KEY);
      const second = await loadUpdate(signed({ ...mine, sha256: 'b'.repeat(64) }), true, sends([body]), () => {}, KEY);
      const kept = update && (await intact(update.offer, update.file));
      const cannot = await loadUpdate(mine, false, sends([body]), () => {}, KEY);
      update = null;
      const stranger = await loadUpdate(signed(mine, theirs), true, sends([body]), () => {}, KEY);
      update = null;
      sweepUpdate();
      if (first !== 'ready' || again !== 'ready' || second !== 'refused' || !kept || cannot !== 'refused' || stranger !== 'refused' || fs.existsSync(UPDATE_DIR)) return `loaded ${first}, again ${again}, another ${second}, kept ${kept}, cannot ${cannot}, a stranger's ${stranger}`;
      // Linux: the new package takes the place of the old one, under the new version's name if the old one had its own.
      for (const [name, want] of [['Schatter-0.1.0.AppImage', 'Schatter-9.0.0.AppImage'], ['chat.AppImage', 'chat.AppImage']]) {
        const current = path.join(dir, name);
        fs.writeFileSync(current, 'old');
        fs.writeFileSync(file, body);
        const dest = placeAppImage(file, current, '0.1.0', '9.0.0');
        const left = fs.readdirSync(dir);
        if (dest !== path.join(dir, want) || left.join() !== want || !(await intact(o, dest)) || (process.platform !== 'win32' && !(fs.statSync(dest).mode & 0o100))) return `placed ${name} as ${dest}, directory holds ${left}`;
        fs.rmSync(dest);
      }
      return '';
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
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
