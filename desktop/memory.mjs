// How much memory the desktop app holds, by process and by what it is doing.
//
//   node memory.mjs seed DIR            a server with a history and the app signed in to it, kept in DIR
//   node memory.mjs run DIR [options]   the app on a copy of DIR, measured in each state
//     --runs N        starts to measure; the table shows the median of them (default 3)
//     --hidden S      seconds the window stays in the tray before it is measured (default 60)
//     --json FILE     every number of every run, for comparing two builds
//     --app DIR       another copy of this directory to measure, with its client beside it as here
//     --heap          also what the page's JavaScript holds after a collection (changes the other numbers)
//     -- ARG...       further switches for Electron
//
// Needs what the browser tests need (a built client, a built server, `pnpm --dir e2e install`
// with its Chromium for the second person in the call) and a display (xvfb-run). Linux only: the
// numbers are PSS from /proc/<pid>/smaps_rollup, which counts a page shared by n processes as
// 1/n in each, so the processes add up to what the app costs. The app is driven through
// Playwright, which starts it with an inspector; a start without one measured the same to
// within 2 MB. Under xvfb Chromium draws without a graphics card: the GPU process there is
// its software renderer, and says little about the one on a real desktop.
//
// The states: started on a short channel and left alone; a channel with 400 messages and 24
// pictures scrolled to its beginning; the window hidden; a call with a second person whose
// shared screen is watched; the call over; the window hidden again.
import { spawn } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { deflateSync } from 'node:zlib';

const here = import.meta.dirname;
const { _electron, chromium } = createRequire(join(here, '../e2e/'))('playwright');
const [mode, dirArg, ...rest] = process.argv.slice(2);
if (!['seed', 'run'].includes(mode) || !dirArg) {
  console.error('usage: node memory.mjs seed DIR | node memory.mjs run DIR [--runs N] [--hidden S] [--json FILE] [--app DIR] [--heap] [-- ARG...]');
  process.exit(2);
}
const fixture = resolve(dirArg);
const dashes = rest.indexOf('--');
const own = dashes < 0 ? rest : rest.slice(0, dashes);
const extra = dashes < 0 ? [] : rest.slice(dashes + 1);
const option = (name, otherwise) => (own.includes(name) ? own[own.indexOf(name) + 1] : otherwise);
const runs = Number(option('--runs', 3));
const hiddenFor = Number(option('--hidden', 60));
const jsonFile = option('--json', null);
const heap = own.includes('--heap');
const shell = resolve(option('--app', here));

// The app remembers its server by address, so the port is the same in every run.
const PORT = 24747;
const MESSAGES = 400;
const PICTURES = 24;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const binary = ['release', 'debug'].map((p) => join(here, '../target', p, 'schatter')).find(existsSync);
if (!binary) throw new Error('No server binary found. Run `cargo build` first.');

function startServer(dataDir) {
  const child = spawn(binary, ['--listen', `127.0.0.1:${PORT}`, '--data-dir', dataDir, '--name', 'Still Water', '--guest-mode', 'off'], {
    stdio: ['ignore', 'pipe', 'pipe'],
    env: { ...process.env, NO_COLOR: '1' },
  });
  const server = { log: '', stop: () => new Promise((r) => (child.once('exit', r), child.kill())) };
  child.stdout.on('data', (d) => (server.log += d));
  child.stderr.on('data', (d) => (server.log += d));
  return server;
}

async function startApp(profile) {
  const app = await _electron.launch({
    executablePath: join(here, 'node_modules/electron/dist/electron'),
    cwd: here,
    // A microphone that is no person's, and no question before it is opened.
    args: [shell, `--user-data-dir=${profile}`, '--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream', ...(process.env.CI ? ['--no-sandbox'] : []), ...extra],
    // The desktop entry the app writes for itself goes to the profile, not to the home directory.
    env: { ...process.env, XDG_DATA_HOME: join(profile, 'share') },
  });
  const page = await app.firstWindow();
  return { app, page };
}

// A picture that does not compress to nothing: a gradient with noise in it.
function picture(seed, width = 1280, height = 720) {
  const raw = Buffer.alloc((width * 3 + 1) * height);
  let x = seed * 2654435761;
  for (let row = 0; row < height; row++) {
    const at = row * (width * 3 + 1);
    for (let col = 0; col < width; col++) {
      x = (x * 1103515245 + 12345) >>> 0;
      const noise = (x >>> 16) & 31;
      raw[at + 1 + col * 3] = ((col * 255) / width + noise) & 255;
      raw[at + 2 + col * 3] = ((row * 255) / height + noise + seed * 40) & 255;
      raw[at + 3 + col * 3] = (seed * 30 + noise) & 255;
    }
  }
  const table = Array.from({ length: 256 }, (_, n) => {
    for (let k = 0; k < 8; k++) n = n & 1 ? 0xedb88320 ^ (n >>> 1) : n >>> 1;
    return n >>> 0;
  });
  const chunk = (type, data) => {
    const body = Buffer.concat([Buffer.from(type), data]);
    let c = 0xffffffff;
    for (const b of body) c = table[(c ^ b) & 255] ^ (c >>> 8);
    const out = Buffer.alloc(body.length + 8);
    out.writeUInt32BE(data.length, 0);
    body.copy(out, 4);
    out.writeUInt32BE((c ^ 0xffffffff) >>> 0, body.length + 4);
    return out;
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(width, 0), head.writeUInt32BE(height, 4), head.writeUInt8(8, 8), head.writeUInt8(2, 9);
  return Buffer.concat([Buffer.from('\x89PNG\r\n\x1a\n', 'latin1'), chunk('IHDR', head), chunk('IDAT', deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]);
}

const WORDS = 'the water was still that morning and nobody on the pier said much about the boat that had not come back yet though everyone kept looking'.split(' ');
function sentence(i) {
  const n = 8 + ((i * 7) % 25);
  const words = Array.from({ length: n }, (_, k) => WORDS[(i * 13 + k * 5) % WORDS.length]);
  if (i % 9 === 0) words.push('🌊');
  if (i % 14 === 0) words.push('https://example.org/harbour/' + i);
  if (i % 11 === 0) words[2] = `**${words[2]}**`;
  return `${i}: ${words.join(' ')}`;
}

async function seed() {
  rmSync(fixture, { recursive: true, force: true });
  mkdirSync(join(fixture, 'server'), { recursive: true });
  const server = startServer(join(fixture, 'server'));
  let app;
  try {
    let claim;
    while (!(claim = server.log.match(/https?:\/\/\S+#claim=\S+/)?.[0])) await sleep(100);
    let page;
    ({ app, page } = await startApp(join(fixture, 'profile')));
    await page.getByTestId('name-input').fill('Olivia');
    await page.getByTestId('name-submit').click();
    await page.getByTestId('add-server').click();
    await page.getByTestId('add-server-input').fill(claim);
    await page.getByTestId('add-server-submit').click();
    await page.getByTestId('composer').waitFor();
    for (const [item, name] of [['menu-new-text', 'long'], ['menu-new-voice', 'call']]) {
      await page.getByTestId('server-menu').click();
      await page.getByTestId(item).click();
      await page.getByTestId('channel-name-input').fill(name);
      await page.getByTestId('channel-create-submit').click();
      await page.getByTestId(`channel-${name}`).waitFor();
    }
    // Someone else to talk to in the call: an invite that lasts, kept beside the data.
    await page.getByTestId('server-menu').click();
    await page.getByTestId('menu-invite').click();
    await page.getByTestId('invite-uses').selectOption('0');
    if (await page.getByTestId('invite-create').isVisible()) await page.getByTestId('invite-create').click();
    let invite;
    while (!(invite = await page.getByTestId('invite-link').inputValue()).includes('#invite=')) await sleep(100);
    writeFileSync(join(fixture, 'invite.txt'), invite);
    await page.keyboard.press('Escape');

    await page.getByTestId('channel-long').click();
    await page.getByTestId('channel-title').filter({ hasText: 'long' }).waitFor();
    const composer = page.getByTestId('composer');
    const every = Math.floor(MESSAGES / PICTURES);
    for (let i = 1; i <= MESSAGES; i++) {
      if (i % every === 0) {
        await page.getByTestId('attach-file').setInputFiles({ name: `harbour-${i}.png`, mimeType: 'image/png', buffer: picture(i / every) });
        await page.locator('[data-testid="chip"][data-state="done"]').waitFor();
      }
      await composer.fill(sentence(i));
      await composer.press('Enter');
      // The server takes two messages a second from one member.
      await sleep(520);
      if (i % 50 === 0) console.log(`  ${i} messages`);
    }
    await page.locator('[data-testid="message"]', { hasText: `${MESSAGES}: ` }).last().waitFor();
    await page.locator('[data-testid="message"][data-pending="true"]').first().waitFor({ state: 'detached' }).catch(() => {});
    // The next start opens where this one stopped: on the short channel.
    await page.getByTestId('channel-general').click();
    await composer.fill('Good morning.');
    await composer.press('Enter');
    await sleep(2000);
  } finally {
    await app?.close().catch(() => {});
    await server.stop();
  }
  console.log(`seeded ${fixture}`);
}

// Every process of the app: the main one and whatever descends from it.
function processes(root) {
  const all = new Map();
  for (const name of readdirSync('/proc')) {
    if (!/^\d+$/.test(name)) continue;
    try {
      const stat = readFileSync(`/proc/${name}/stat`, 'utf8');
      const parent = Number(stat.slice(stat.lastIndexOf(')') + 2).split(' ')[1]);
      all.set(Number(name), parent);
    } catch {
      // gone again
    }
  }
  const mine = [root];
  for (let grew = true; grew; ) {
    grew = false;
    for (const [pid, parent] of all) if (mine.includes(parent) && !mine.includes(pid)) (mine.push(pid), (grew = true));
  }
  return mine;
}

function kindOf(pid, root) {
  if (pid === root) return 'main';
  // Chromium writes its arguments over the ones it was started with, joined by spaces.
  const args = readFileSync(`/proc/${pid}/cmdline`, 'utf8');
  const type = args.match(/--type=([\w-]+)/)?.[1] ?? 'other';
  if (type === 'gpu-process') return 'gpu';
  if (type !== 'utility') return type;
  const sub = args.match(/--utility-sub-type=([\w.]+)/)?.[1] ?? '';
  return sub.split('.').at(-1).replace(/Service$/, '').toLowerCase() || 'utility';
}

/** PSS and private memory in MB, by kind of process. */
function measure(root) {
  const out = {};
  for (const pid of processes(root)) {
    try {
      const kind = kindOf(pid, root);
      const roll = readFileSync(`/proc/${pid}/smaps_rollup`, 'utf8');
      const kb = (field) => Number(roll.match(new RegExp(`^${field}:\\s+(\\d+)`, 'm'))?.[1] ?? 0);
      const into = (out[kind] ??= { pss: 0, private: 0, count: 0 });
      into.pss += kb('Pss') / 1024;
      into.private += (kb('Private_Clean') + kb('Private_Dirty')) / 1024;
      into.count++;
    } catch {
      // gone again, or not ours to read
    }
  }
  return out;
}

async function pageHeap(page) {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('HeapProfiler.collectGarbage');
  await cdp.send('Performance.enable');
  const { metrics } = await cdp.send('Performance.getMetrics');
  await cdp.detach();
  const of = (name) => metrics.find((m) => m.name === name)?.value ?? 0;
  return { heapMB: of('JSHeapUsedSize') / 2 ** 20, nodes: of('Nodes'), listeners: of('JSEventListeners') };
}

async function oneRun(n) {
  const dir = mkdtempSync(join(tmpdir(), 'schatter-memory-'));
  cpSync(fixture, dir, { recursive: true });
  const server = startServer(join(dir, 'server'));
  const states = {};
  let app;
  let browser;
  try {
    while (!server.log.includes(String(PORT))) await sleep(100);
    let page;
    ({ app, page } = await startApp(join(dir, 'profile')));
    const root = app.process().pid;
    const take = async (name, settle) => {
      await sleep(settle * 1000);
      states[name] = measure(root);
      if (heap) states[name].page = await pageHeap(page);
      console.log(`  run ${n}: ${name}`);
    };

    await page.getByTestId('composer').waitFor();
    await page.locator('[data-testid="message"]', { hasText: 'Good morning.' }).waitFor();
    await take('started, signed in, idle', 30);

    // The whole history of the long channel, a page at a time, as someone scrolling up gets it.
    await page.getByTestId('channel-long').click();
    await page.locator('[data-testid="message"]', { hasText: `${MESSAGES}: ` }).last().waitFor();
    const rows = () => page.locator('[data-testid="message"]').count();
    for (let had = 0, same = 0; same < 8; ) {
      await page.locator('.messages').evaluate((el) => (el.scrollTop = 0));
      await sleep(400);
      const now = await rows();
      same = now === had ? same + 1 : 0;
      had = now;
    }
    states.rows = await rows();
    await take('long history open', 20);

    const hide = (on) => app.evaluate(({ BrowserWindow }, on) => BrowserWindow.getAllWindows()[0][on ? 'hide' : 'show'](), on);
    await hide(true);
    await take('hidden to tray', hiddenFor);
    await hide(false);

    // A call with one other person, who shares a screen that we watch; then everyone leaves.
    browser = await chromium.launch({ args: ['--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream'] });
    const other = await (await browser.newContext()).newPage();
    await other.addInitScript(fakeScreen);
    await other.goto(readFileSync(join(dir, 'invite.txt'), 'utf8'));
    await other.getByTestId('name-input').fill('Gus');
    await other.getByTestId('name-submit').click();
    await other.getByTestId('composer').waitFor();
    for (const p of [page, other]) {
      await p.getByTestId('channel-call').click();
      await p.getByTestId('stage-join').click();
      await p.locator('[data-testid="voice-panel"][data-status="connected"]').waitFor();
    }
    await other.getByTestId('screen-share').click();
    await other.getByTestId('screen-share-motion').click();
    const watch = page.locator('[data-testid^="screen-watch-"]').first();
    states.watched = await watch.waitFor({ timeout: 15000 }).then(() => watch.click()).then(() => true, () => false);
    await take('in a call, watching a screen', 30);
    await page.getByTestId('voice-leave').click();
    await other.getByTestId('voice-leave').click().catch(() => {});
    await browser.close();
    browser = null;
    await take('after the call', 60);
    await hide(true);
    await take('hidden to tray after the call', hiddenFor);
  } finally {
    await browser?.close().catch(() => {});
    await app?.close().catch(() => {});
    await server.stop();
    rmSync(dir, { recursive: true, force: true });
  }
  return states;
}

// A headless browser has no screen to hand over: a moving picture stands in for it.
function fakeScreen() {
  navigator.mediaDevices.getDisplayMedia = async () => {
    const canvas = document.createElement('canvas');
    canvas.width = 1920;
    canvas.height = 1080;
    const g = canvas.getContext('2d');
    let frame = 0;
    setInterval(() => {
      frame++;
      g.fillStyle = '#2b3a36';
      g.fillRect(0, 0, 1920, 1080);
      g.fillStyle = '#d9d2bf';
      g.beginPath();
      g.arc(960 + 400 * Math.cos(frame / 40), 500 + 150 * Math.sin(frame / 40), 100, 0, 7);
      g.fill();
    }, 33);
    return canvas.captureStream(30);
  };
}

const median = (xs) => xs.toSorted((a, b) => a - b)[Math.floor(xs.length / 2)];

if (mode === 'seed') {
  await seed();
} else {
  if (!existsSync(join(fixture, 'profile'))) throw new Error(`${fixture} holds no seeded app: run \`node memory.mjs seed ${dirArg}\` first`);
  const all = [];
  for (let n = 1; n <= runs; n++) all.push(await oneRun(n));
  if (jsonFile) writeFileSync(jsonFile, JSON.stringify(all, null, 1));
  const names = Object.keys(all[0]).filter((k) => typeof all[0][k] === 'object');
  const kinds = [...new Set(all.flatMap((run) => names.flatMap((s) => Object.keys(run[s]).filter((k) => k !== 'page'))))].sort();
  const cell = (s, pick) => median(all.map((run) => pick(run[s]))).toFixed(1).padStart(7);
  console.log(`\nPSS in MB, median of ${runs} (rows of history: ${all.map((r) => r.rows)}; screen watched: ${all.map((r) => r.watched)})`);
  console.log(`${'state'.padEnd(30)}${kinds.map((k) => k.padStart(16)).join('')}${'total'.padStart(9)}`);
  for (const s of names) {
    const total = cell(s, (st) => kinds.reduce((sum, k) => sum + (st[k]?.pss ?? 0), 0));
    console.log(`${s.padEnd(30)}${kinds.map((k) => cell(s, (st) => st[k]?.pss ?? 0).padStart(16)).join('')}${total.padStart(9)}`);
  }
  if (heap) {
    console.log('\nthe page after a collection: JavaScript heap in MB, DOM nodes, listeners');
    for (const s of names) console.log(`${s.padEnd(30)}${cell(s, (st) => st.page.heapMB)}${cell(s, (st) => st.page.nodes)}${cell(s, (st) => st.page.listeners)}`);
  }
}
