// What the client costs while it is looked at: a real server, a few people, and one window that
// is taken through the same scenes every time (at rest, a card open on each kind of picture, the
// collection, items being fused, a case being opened, eight cameras). For each scene it notes what the processes of the browser
// used, how often the page was drawn, and what it holds in memory.
//
//   node e2e/perf.mjs                 in headless Chromium (drawn by the processor)
//   node e2e/perf.mjs --desktop       in the desktop app (desktop/, a window on this screen)
//   node e2e/perf.mjs --shots DIR     also save a picture of every scene to DIR
//   node e2e/perf.mjs --no-note       do not add the run to docs/perf/runs.jsonl
//   node e2e/perf.mjs --cameras       only the window at rest and the cameras of a call
//   node e2e/perf.mjs --rest          only the window at rest; with `--desktop` and SCHATTER_CLIENT=DIR
//                                     (another build's client/dist) for a build without cards
//
// Needs `pnpm --dir client build` and `cargo build`, like the other scripts here; `--desktop`
// also `npm ci` in desktop/. Linux only: the numbers of a process are read from /proc.
//
// Every run is added as a line to docs/perf/runs.jsonl and set beside the last run of the same
// kind on the same processor. It fails where a rule that holds on any machine is broken (RULES
// below): a window nobody touches draws nothing. The numbers themselves are no check: they
// differ from machine to machine, and are there to be read.
import { execFileSync } from 'node:child_process';
import { appendFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { createRequire } from 'node:module';
import { cpus, tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { FINISHES, TIERS, skinOf } from '../client/src/lib/skin.ts';
import { sentence } from '../client/scripts/sounds.mjs';
import { chromium, connected, enter, microphone, say, startServer, waitFor } from './common.mjs';

const root = join(import.meta.dirname, '..');
const flag = (name) => process.argv.includes(name);
const valueOf = (name) => (flag(name) ? process.argv[process.argv.indexOf(name) + 1] : undefined);
const desktop = flag('--desktop');
const shots = valueOf('--shots') && resolve(valueOf('--shots'));
const NOTES = join(root, 'docs/perf/runs.jsonl');
if (shots) mkdirSync(shots, { recursive: true });
if (process.platform !== 'linux') throw new Error('e2e/perf.mjs reads /proc and runs on Linux only');

/** Seconds a scene is left alone before it is measured, seconds it is measured for, and seconds its drawing is counted for. */
const SETTLE = 1.5;
const WATCH = 6;
const TRACE = 3;
const VIEW = { width: 1280, height: 800 };
const CROWD = ['Ada', 'Ben', 'Cleo', 'Dov', 'Edda', 'Finn', 'Greta', 'Hugo', 'Ines', 'Jona'];

// What holds on any machine. A scene named here fails the run where it draws more often than
// this in a second while nothing is touched. At rest the mark in the message box blinks, which
// is two pictures a second.
const RULES = { 'at rest': 3, 'at rest, afterwards': 3, 'card, grey (no item)': 1, 'settings, profile': 1, 'collection, the crucible full': 1 };

// ---------------------------------------------------------------- the processes

const TICK = 100; // USER_HZ: what /proc counts processor time in, on every Linux there is
const read = (file) => {
  try {
    return readFileSync(file, 'utf8');
  } catch {
    return '';
  }
};

/** `pid` and everything started by it: what each is (`--type=`), the processor time it has used and what it holds. */
function family(pid) {
  const parents = new Map();
  for (const entry of readdirSync('/proc')) {
    if (!/^\d+$/.test(entry)) continue;
    // The name may hold spaces and brackets; what follows the last bracket does not.
    const rest = read(`/proc/${entry}/stat`).split(') ').pop()?.split(' ');
    if (rest?.length) parents.set(Number(entry), { parent: Number(rest[1]), ticks: Number(rest[11]) + Number(rest[12]) });
  }
  const out = [];
  const walk = (id) => {
    // A child of Chromium writes its arguments as one line, so they are not told apart by the zero byte.
    const kind = read(`/proc/${id}/cmdline`).match(/--type=([a-z-]+)/)?.[1] ?? 'browser';
    const kb = Number(read(`/proc/${id}/smaps_rollup`).match(/^Pss:\s+(\d+)/m)?.[1] ?? 0);
    out.push({ id, kind, seconds: parents.get(id).ticks / TICK, mb: kb / 1024 });
    for (const [child, info] of parents) if (info.parent === id) walk(child);
  };
  if (parents.has(pid)) walk(pid);
  return out;
}

/** Processor time and memory by kind of process: the page (`renderer`), drawing (`gpu-process`) and everything together. */
function tally(processes) {
  const sum = (list, key) => list.reduce((n, p) => n + p[key], 0);
  const of = (kind) => processes.filter((p) => p.kind === kind);
  return {
    page: { seconds: sum(of('renderer'), 'seconds'), mb: sum(of('renderer'), 'mb') },
    gpu: { seconds: sum(of('gpu-process'), 'seconds'), mb: sum(of('gpu-process'), 'mb') },
    all: { seconds: sum(processes, 'seconds'), mb: sum(processes, 'mb') },
  };
}

// ---------------------------------------------------------------- measuring a scene

const results = [];
const round = (n, digits = 1) => Number(n.toFixed(digits));

async function measure(name, page, cdp, pid) {
  await page.mouse.move(VIEW.width / 2, VIEW.height - 6);
  await page.waitForTimeout(SETTLE * 1000);
  if (shots) await page.screenshot({ path: join(shots, `${String(results.length + 1).padStart(2, '0')}-${name.replace(/[^a-z0-9]+/gi, '-')}.png`) });

  // What the processes use, with nothing else looking on.
  const metrics = async () => Object.fromEntries((await cdp.send('Performance.getMetrics')).metrics.map((m) => [m.name, m.value]));
  const [before, was, start] = [tally(family(pid)), await metrics(), performance.now()];
  await page.waitForTimeout(WATCH * 1000);
  const [after, is, seconds] = [tally(family(pid)), await metrics(), (performance.now() - start) / 1000];
  // Never below nothing: a helper process that ended in between takes its time out of the sum.
  const share = (kind) => round(Math.max(0, ((after[kind].seconds - before[kind].seconds) / seconds) * 100));

  // How often it is drawn: counted in a recording of its own, which costs time itself.
  const events = [];
  const collect = (chunk) => events.push(...chunk.value);
  cdp.on('Tracing.dataCollected', collect);
  await cdp.send('Tracing.start', { transferMode: 'ReportEvents', traceConfig: { includedCategories: ['devtools.timeline', 'disabled-by-default-devtools.timeline.frame'] } });
  await page.waitForTimeout(TRACE * 1000);
  const done = new Promise((r) => cdp.once('Tracing.tracingComplete', r));
  await cdp.send('Tracing.end');
  await done;
  cdp.off('Tracing.dataCollected', collect);
  const named = (n) => events.filter((e) => e.name === n);
  const ms = (n) => named(n).reduce((sum, e) => sum + (e.dur ?? 0), 0) / 1000;

  const result = {
    scene: name,
    cpu: share('all'),
    cpuPage: share('page'),
    cpuGpu: share('gpu'),
    mainMs: round(((is.TaskDuration - was.TaskDuration) / seconds) * 1000),
    frames: round(named('DrawFrame').length / TRACE),
    paints: round(named('Paint').length / TRACE),
    paintMs: round(ms('Paint') / TRACE),
    mb: round(after.all.mb, 0),
    mbPage: round(after.page.mb, 0),
    heapMb: round(is.JSHeapUsedSize / 2 ** 20),
    nodes: is.Nodes,
  };
  results.push(result);
  console.log(
    `  ${name.padEnd(30)} cpu ${String(result.cpu).padStart(5)} % (page ${String(result.cpuPage).padStart(5)}, gpu ${String(result.cpuGpu).padStart(5)})` +
      `  drawn ${String(result.frames).padStart(5)}/s  ${String(result.mb).padStart(5)} MB (page ${String(result.mbPage).padStart(4)}, heap ${result.heapMb})`,
  );
  return result;
}

// ---------------------------------------------------------------- what is shown

/** The first seed whose picture of `tier` has `finish`, as a server would say it: a number. */
function seedFor(tier, finish) {
  for (let seed = 1; ; seed++) if (skinOf(seed.toString(16), tier, 0.7).finish === finish) return seed;
}

/** A GIF of `frames` pictures of moving stripes: 240 by 80, which a card takes as it is, and some 150 kB. */
function gif(frames = 12) {
  const [w, h] = [240, 80];
  const word = (n) => [n & 255, n >> 8];
  const parts = [Buffer.from('GIF89a'), Buffer.from([...word(w), ...word(h), 0xf3, 0, 0])];
  // Sixteen colours, from blue to amber.
  parts.push(Buffer.from(Array.from({ length: 16 }, (_, i) => [16 + i * 15, 60 + i * 8, 200 - i * 10]).flat()));
  parts.push(Buffer.from([0x21, 0xff, 11, ...Buffer.from('NETSCAPE2.0'), 3, 1, 0, 0, 0]));
  for (let f = 0; f < frames; f++) {
    parts.push(Buffer.from([0x21, 0xf9, 4, 0, ...word(8), 0, 0, 0x2c, 0, 0, 0, 0, ...word(w), ...word(h), 0, 4]));
    // Codes of five bits, with a clear before the table would grow: every pixel is its own code.
    const bits = [];
    const put = (code) => {
      for (let b = 0; b < 5; b++) bits.push((code >> b) & 1);
    };
    for (let i = 0; i < w * h; i++) {
      if (i % 14 === 0) put(16);
      put((f + Math.floor((i % w) / 15)) % 16);
    }
    put(17);
    const bytes = [];
    for (let i = 0; i < bits.length; i += 8) bytes.push(bits.slice(i, i + 8).reduce((n, bit, at) => n | (bit << at), 0));
    for (let i = 0; i < bytes.length; i += 255) parts.push(Buffer.from([Math.min(255, bytes.length - i), ...bytes.slice(i, i + 255)]));
    parts.push(Buffer.from([0]));
  }
  parts.push(Buffer.from([0x3b]));
  return Buffer.concat(parts);
}

/** A shelf of `count` items, by the odds, for the collection to show. Only this page knows of them. */
function shelf(count) {
  const items = [];
  for (let i = 0; i < count; i++) {
    const at = (i * 37) % 100;
    const tier = at < 60 ? 0 : at < 85 ? 1 : at < 95 ? 2 : at < 99 ? 3 : 4;
    items.push({ id: `perf${i}`, tier, seed: 1000 + i * 7919, heat: (i * 131) % 1001 });
  }
  return items;
}

/** How many people have their camera on in the scenes with cameras; with oneself that is a full stage. */
const FILMED = 8;

/**
 * People in a call with their cameras on, in a browser of their own, whose work is not measured:
 * 720 lines, 10 pictures a second (eight encoders run on this machine besides), a face that sways.
 */
async function filmed(invite) {
  const theirs = await chromium.launch({ args: speaking });
  const people = [];
  for (let i = 0; i < FILMED; i++) {
    const context = await theirs.newContext({ viewport: { width: 1000, height: 700 } });
    await context.addInitScript((hue) => {
      const real = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
      navigator.mediaDevices.getUserMedia = async (c) => {
        if (!c.video) return real(c);
        const canvas = document.createElement('canvas');
        [canvas.width, canvas.height] = [1280, 720];
        const g = canvas.getContext('2d');
        let n = 0;
        setInterval(() => {
          const x = 640 + 30 * Math.sin(n++ / 7);
          g.fillStyle = `hsl(${hue} 25% 55%)`;
          g.fillRect(0, 0, 1280, 720);
          g.fillStyle = `hsl(${hue + 150} 35% 30%)`;
          g.beginPath();
          g.ellipse(x, 800, 330, 330, 0, 0, 7);
          g.fill();
          g.fillStyle = '#c99a78';
          g.beginPath();
          g.ellipse(x, 330, 118, 150, 0, 0, 7);
          g.fill();
        }, 100);
        return canvas.captureStream(10);
      };
    }, i * 45);
    const page = await enter(context, `Filmed ${i + 1}`, invite);
    await page.getByTestId('channel-Lounge').dblclick();
    await connected(page);
    await page.evaluate(() => {
      const s = window.__schatter.settings;
      Object.assign(s.data, { cameraPreview: false, cameraRes: '720', cameraFps: 15 });
      s.save();
    });
    // Silent: what is measured is pictures, not the rings around who speaks.
    await page.getByTestId('voice-mute').click();
    await page.getByTestId('camera-button').click();
    people.push(await page.evaluate(() => window.__schatter.active.me.id));
  }
  return { people, close: () => theirs.close() };
}

// ---------------------------------------------------------------- the run

const speaking = microphone('speech.wav', sentence(-26, 1, 0.2).samples);

const server = startServer(['--name', 'Perf']);
let browser;
let app;
const userData = desktop ? mkdtempSync(join(tmpdir(), 'schatter-perf-desktop-')) : null;

try {
  const claimLink = await waitFor('the claim link', () => server.log.match(/https?:\/\/\S+#claim=\S+/)?.[0]);
  browser = await chromium.launch({ args: speaking });
  const context = () => browser.newContext({ viewport: VIEW, colorScheme: 'dark' });

  // The owner, an invite, and a crowd that says a line each and goes.
  const olivia = await enter(await context(), 'Olivia', claimLink);
  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-invite').click();
  await olivia.getByTestId('invite-create').click();
  const invite = await waitFor('an invite link', async () => {
    const value = await olivia.getByTestId('invite-link').inputValue();
    return value.includes('#invite=') ? value : null;
  });
  await olivia.keyboard.press('Escape');
  const ids = [];
  for (const name of CROWD) {
    const page = await enter(await context(), name, invite);
    ids.push(await page.evaluate(() => window.__schatter.active.me.id));
    await say(page, `${name} is here, and says a line so that the channel has something in it.`);
    await page.context().close();
  }
  for (let i = 0; i < 30; i++) await say(olivia, `Line ${i + 1} of thirty: what a channel looks like after an evening.`);

  // The window that is measured: a member in a browser, or the desktop app.
  let gus;
  let cdp;
  let pid;
  let runner;
  if (desktop) {
    const { _electron } = createRequire(import.meta.url)('playwright');
    // CI=1: the app then leaves the desktop's entry for Schatter alone. Its own data: never the identities of whoever runs this.
    app = await _electron.launch({
      executablePath: createRequire(join(root, 'desktop/'))('electron'),
      cwd: join(root, 'desktop'),
      args: ['.', `--user-data-dir=${userData}`, ...speaking],
      env: { ...process.env, CI: '1', SCHATTER_PERF: '1' },
    });
    gus = await app.firstWindow();
    await app.evaluate(({ BrowserWindow }, size) => BrowserWindow.getAllWindows()[0].setContentSize(size.width, size.height), VIEW);
    // As `enter` does for a browser: the handle on the app, and the guests in the member list unfolded.
    await gus.addInitScript(() => {
      window.__schatterTest = true;
      if (localStorage.getItem('schatter.guestsOpen') === null) localStorage.setItem('schatter.guestsOpen', '1');
    });
    await gus.reload();
    // The app asks for a name first, and then knows no server: the invite goes into its dialog.
    await gus.getByTestId('name-input').fill('Gus');
    await gus.getByTestId('name-submit').click();
    await gus.getByTestId('add-server').click();
    await gus.getByTestId('add-server-input').fill(invite);
    await gus.getByTestId('add-server-submit').click();
    await gus.getByTestId('composer').waitFor();
    cdp = await gus.context().newCDPSession(gus);
    pid = app.process().pid;
    runner = `desktop app, Electron ${await app.evaluate(() => process.versions.electron)}`;
  } else {
    gus = await enter(await context(), 'Gus', invite);
    cdp = await gus.context().newCDPSession(gus);
    const session = await browser.newBrowserCDPSession();
    pid = (await session.send('SystemInfo.getProcessInfo')).processInfo.find((p) => p.type === 'browser').id;
    runner = `headless Chromium ${browser.version()}`;
  }
  await cdp.send('Performance.enable');
  const gusId = await gus.evaluate(() => window.__schatter.active.me.id);

  // Ten cases for the one who is measured, then the owner goes: one page is left in the browser.
  await olivia.waitForFunction((id) => !!window.__schatter.active.members[id], gusId);
  if (!flag('--rest')) {
    // A new server has cases off.
    await olivia.evaluate(() => window.__schatter.active.setCases(true));
    await olivia.waitForFunction(() => window.__schatter.active.casesOn);
    if (!(await olivia.evaluate((id) => window.__schatter.active.giftCases(id, 10), gusId))) throw new Error('the owner could not give cases');
    await gus.waitForFunction(() => window.__schatter.active.cases.n === 10);
    // The news of them would lie over the window for the whole run.
    await gus.evaluate(() => (window.__schatter.active.caseGain = null));
  }
  await olivia.context().close();
  console.log(`\n${runner}, ${VIEW.width} by ${VIEW.height}, ${CROWD.length + 2} members, ${WATCH} s a scene\n`);

  const look = (page) => measure(page, gus, cdp, pid);
  const card = gus.getByTestId('person-card');
  const closeCard = async () => {
    if (await card.count()) await gus.keyboard.press('Escape');
    await card.waitFor({ state: 'detached' });
  };
  const openCard = async (id) => {
    await closeCard();
    await gus.getByTestId(`member-${id}`).click();
    await card.waitFor();
  };

  await look('at rest');
  // `--rest`: no more than that, for a build of the client that has no cards yet.
  if (!flag('--rest') && !flag('--cameras')) {

  // A card on someone who wears nothing, then on one of every finish there is.
  await openCard(ids[0]);
  await look('card, grey (no item)');
  for (const tier of TIERS) {
    for (const finish of FINISHES[tier]) {
      await closeCard();
      const worn = { tier: TIERS.indexOf(tier), seed: seedFor(tier, finish), heat: 700 };
      await gus.evaluate(([id, skin]) => {
        const conn = window.__schatter.active;
        conn.members[id] = { ...conn.members[id], skin };
      }, [ids[1], worn]);
      await openCard(ids[1]);
      await look(`card, ${tier}: ${finish}`);
    }
  }
  await closeCard();

  // The settings, where one's own card stands still, and a picture of one's own behind it.
  await gus.getByTestId('open-settings').click();
  await gus.getByTestId('settings-tab-profile').click();
  await look('settings, profile');
  const still = Buffer.from(
    await gus.evaluate(() => {
      const c = document.createElement('canvas');
      [c.width, c.height] = [900, 300];
      const g = c.getContext('2d');
      const fill = g.createLinearGradient(0, 0, 900, 300);
      fill.addColorStop(0, '#204060');
      fill.addColorStop(1, '#e0b040');
      g.fillStyle = fill;
      g.fillRect(0, 0, 900, 300);
      return c.toDataURL('image/png').split(',')[1];
    }),
    'base64',
  );
  const wear = async (file, type, buffer) => {
    if (!(await gus.getByTestId('settings-panel').count())) {
      await gus.getByTestId('open-settings').click();
      await gus.getByTestId('settings-tab-profile').click();
    }
    if (await gus.getByTestId('card-remove').count()) {
      await gus.getByTestId('card-remove').click();
      await gus.waitForFunction((id) => !window.__schatter.active.cardOf(id), gusId);
    }
    await gus.getByTestId('card-file').setInputFiles({ name: file, mimeType: type, buffer });
    await gus.waitForFunction((id) => !!window.__schatter.active.cardOf(id) || !!document.querySelector('[data-testid="card-error"]'), gusId);
    if (await gus.getByTestId('card-error').count()) throw new Error(`${file} was not taken: ${await gus.getByTestId('card-error').innerText()}`);
    await gus.keyboard.press('Escape');
    await openCard(gusId);
  };
  await wear('band.png', 'image/png', still);
  await look('card, own picture');
  await wear('band.gif', 'image/gif', gif());
  await look('card, own picture that moves');
  await closeCard();
  // Without it again, so that what follows shows the collection and not this picture in it.
  await gus.getByTestId('open-settings').click();
  await gus.getByTestId('settings-tab-profile').click();
  await gus.getByTestId('card-remove').click();
  await gus.waitForFunction((id) => !window.__schatter.active.cardOf(id), gusId);
  await gus.keyboard.press('Escape');

  // The collection: a full shelf at rest, one item picked and shown large, and a case opened.
  await gus.evaluate((items) => {
    const conn = window.__schatter.active;
    conn.cases = { ...conn.cases, items };
  }, shelf(200));
  await gus.getByTestId('open-collection').click();
  await gus.getByTestId('collection').waitFor();
  await look('collection, shelf of 200');
  await gus.locator('[data-testid="item"][data-tier="grey"]').first().click();
  await gus.getByTestId('item-picked').waitFor();
  await look('collection, grey item picked');
  await gus.getByTestId('items-tier').selectOption('purple');
  await gus.locator('[data-testid="item"][data-tier="purple"]').first().click();
  await gus.locator('[data-testid="item-picked"] .moving').waitFor();
  await look('collection, purple item picked');
  // The crucible: full and at rest, where nothing moves; then purple fused into gold, the largest
  // of these scenes, one time after another for as long as it is looked at. The shelf is known to
  // this page alone, so the answer is made up here too.
  await gus.evaluate(() => {
    const conn = window.__schatter.active;
    conn.cases = { ...conn.cases, worn: undefined, items: conn.cases.items.map((i) => ({ ...i, tier: 3 })) };
    conn.fuse = () => {
      conn.fused = conn.fuseRefused = null;
      setTimeout(() => (conn.fused = { id: 'made', tier: 4, seed: 3735928559, heat: 700 }), 40);
      return true;
    };
  });
  await gus.getByTestId('fuse-start').click();
  await gus.getByTestId('fuse-fill').click();
  await gus.locator('[data-testid="crucible"][data-filled="10"]').waitFor();
  await look('collection, the crucible full');
  await gus.evaluate(() => {
    const press = (id) => document.querySelector(`[data-testid="${id}"]:not(:disabled)`)?.click();
    press('fuse-do');
    window.__again = setInterval(() => {
      press('fuse-more');
      // Not at once: the second press of a double one means nothing.
      setTimeout(() => press('fuse-fill'), 350);
      setTimeout(() => press('fuse-do'), 1400);
    }, 5000);
  });
  await look('collection, items being fused');
  await gus.evaluate(() => clearInterval(window.__again));
  // A press in the first moment is taken for one that was meant for "Skip".
  await gus.getByTestId('fuse-done').waitFor();
  await gus.waitForTimeout(500);
  await gus.getByTestId('fuse-done').click();
  await gus.getByTestId('case-open').click();
  await look('collection, a case opening');
  await gus.keyboard.press('Escape');
  await gus.getByTestId('collection').waitFor({ state: 'detached' });
  await look('at rest, afterwards');
  }

  // A call with eight cameras: their stills, one live and so large, all of them live in the size
  // of their tiles, and as they would come if each were sent in one size.
  if (!flag('--rest')) {
    const call = await filmed(invite);
    await gus.getByTestId('channel-Lounge').dblclick();
    await connected(gus);
    await gus.getByTestId('voice-mute').click();
    for (const id of call.people) await gus.getByTestId(`camera-still-${id}`).waitFor({ timeout: 40000 });
    const heights = () => gus.evaluate(() => [...document.querySelectorAll('[data-testid^="camera-tile-"][data-live="true"] video')].map((v) => v.videoHeight));
    const all = (n) => waitFor('the cameras', async () => (await heights()).filter((h) => h > 0).length === n, 60000);
    // How many lines they came with is noted too: a machine that is short of time sends fewer.
    const lines = async (scene) => {
      // Until the sizes have settled: one nobody looks at any more is made for ten seconds longer.
      await gus.waitForTimeout(12000);
      const result = await look(scene);
      result.lines = await heights();
      console.log(`      ${result.lines.join(', ')} lines`);
    };
    await look('cameras, 8 stills');
    await gus.getByTestId(`camera-watch-${call.people[0]}`).click();
    await all(1);
    await lines('cameras, 1 live');
    for (const id of call.people.slice(1)) await gus.getByTestId(`camera-watch-${id}`).click();
    await all(FILMED);
    await lines('cameras, 8 live');
    await gus.evaluate((people) => people.forEach((id) => window.__schatter.voice.sizes.choose('camera', id, 'large')), call.people);
    await lines('cameras, 8 live, all large');
    await gus.getByTestId('voice-leave').click();
    await call.close();
  }

  // ------------------------------------------------------------ what is noted, and the rules
  const commit = execFileSync('git', ['-C', root, 'rev-parse', '--short', 'HEAD'], { encoding: 'utf8' }).trim();
  const dirty = execFileSync('git', ['-C', root, 'status', '--porcelain', '--', 'client', 'desktop'], { encoding: 'utf8' }).trim() !== '';
  const note = { at: new Date().toISOString().slice(0, 16) + 'Z', commit: commit + (dirty ? '+' : ''), runner, cpu: `${cpus()[0].model.trim()} x${cpus().length}`, watch: WATCH, scenes: results };
  const earlier = existsSync(NOTES)
    ? readFileSync(NOTES, 'utf8').split('\n').filter(Boolean).map((line) => JSON.parse(line)).filter((n) => n.cpu === note.cpu && n.runner.split(' ')[0] === runner.split(' ')[0]).pop()
    : undefined;
  if (earlier) {
    console.log(`\nBeside the run of ${earlier.at} at ${earlier.commit} (cpu in % of one core, then drawn per second):`);
    for (const now of results) {
      const then = earlier.scenes.find((s) => s.scene === now.scene);
      if (!then) continue;
      const more = now.cpu > then.cpu * 1.5 + 2 || now.frames > then.frames * 1.5 + 2;
      console.log(`  ${now.scene.padEnd(30)} ${String(then.cpu).padStart(6)} -> ${String(now.cpu).padStart(6)}   ${String(then.frames).padStart(5)} -> ${String(now.frames).padStart(5)}${more ? '   MORE' : ''}`);
    }
  }
  if (!flag('--no-note')) {
    mkdirSync(join(root, 'docs/perf'), { recursive: true });
    appendFileSync(NOTES, JSON.stringify(note) + '\n');
    console.log(`\nNoted in docs/perf/runs.jsonl.`);
  }
  const broken = results.filter((r) => RULES[r.scene] !== undefined && r.frames > RULES[r.scene]);
  if (broken.length) {
    throw new Error(`drawn while nothing moves: ${broken.map((r) => `${r.scene} (${r.frames} a second, at most ${RULES[r.scene]})`).join(', ')}`);
  }
  console.log('\nThe rules hold: what stands still is not drawn again.');
} finally {
  await app?.close().catch(() => {});
  await browser?.close();
  server.stop();
  if (userData) rmSync(userData, { recursive: true, force: true });
}
