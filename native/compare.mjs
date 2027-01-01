// The web client and this program side by side, on one server with the
// same things in it: Gus in Chromium, Mo here, screen by screen. The server
// has three text and two voice channels, people with each role, messages
// with markup, a reply, reactions, a picture and a file, and three people
// in a voice channel. The scenes, in order: the first start, the chat, a
// message pointed at, the emoji picker, the line to write in (replying,
// mentioning, editing), deleting, a member's card and menu, the server's
// menu and each dialog behind it (invite, a new channel, the server's
// settings, groups, notifications, moderation), a channel's settings,
// adding a server, a server in the rail pointed at, every page of the
// settings and a word explained in them, a call, the share menu, the
// soundboard, the games, the file browser. For each scene
// NN-<scene>-web.png and NN-<scene>-native.png. Nothing is compared: a
// person looks. Run by compare.sh, which gives it a display.
//
// The program has no names for what is in it, so it is clicked where
// things are in a window of W × H; NATIVE_AT='{"olivia":[x,y],...}'
// moves a click (the names are those of `at` below). What the program
// says (`--trace`) tells whether a click opened what it should: a scene
// where it did not is said, and still photographed.
//
//   SHOTS=dir [SCHEME=dark|light] [THEME=id] [ONLY=scene,scene] node compare.mjs
//
// THEME is a theme's id (client/src/lib/themes.ts), worn by both from the
// start; without it, Moss in the scheme.
import { execFileSync, spawn } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { deflateSync } from 'node:zlib';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..');
const { chromium } = createRequire(join(root, 'e2e/package.json'))('playwright');
const pick = (...paths) => paths.find(existsSync) ?? paths[paths.length - 1];
const serverBin = process.env.SCHATTER_BIN ?? pick(join(root, 'target/release/schatter'), join(root, 'target/debug/schatter'));
const nativeBin = process.env.SCHATTER_NATIVE_BIN ?? join(here, 'target/debug/schatter-native');

const shots = resolve(process.env.SHOTS ?? 'compare-shots');
const scheme = process.env.SCHEME ?? 'dark';
const only = process.env.ONLY?.split(',');
const theme = process.env.THEME ?? `moss-${scheme}`;
const W = 1280;
const H = 800;
mkdirSync(shots, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const waitFor = async (fn, t = 30000) => {
  const s = Date.now();
  for (;;) {
    const v = await fn();
    if (v) return v;
    if (Date.now() - s > t) throw new Error('timeout');
    await sleep(100);
  }
};
// The whole run has an end, whatever hangs.
setTimeout(() => {
  console.log('compare: out of time');
  process.exit(1);
}, 15 * 60 * 1000).unref();

// A server of its own, with an empty directory. Harbour is the one everything happens on; two
// called Lighthouse are claimed by Gus and by Mo, since only an owner has the server's settings.
const servers = [];
const dirs = [];
function start(name) {
  const port = 20000 + Math.floor(Math.random() * 20000);
  const dir = mkdtempSync(join(tmpdir(), 'compare-'));
  dirs.push(dir);
  const s = spawn(serverBin, ['--listen', `127.0.0.1:${port}`, '--data-dir', dir, '--name', name, '--guest-mode', 'off'], { stdio: ['ignore', 'pipe', 'pipe'] });
  servers.push(s);
  const it = { port, dir, log: '' };
  s.stdout.on('data', (d) => (it.log += d));
  s.stderr.on('data', (d) => (it.log += d));
  return it;
}
let app;
let appDir;
let appLog = '';
const cleanup = () => {
  // What the program said, to tell where a click went.
  writeFileSync(join(shots, 'app.log'), appLog);
  for (const s of servers) s.kill();
  app?.kill();
  for (const d of [...dirs, appDir]) if (d) rmSync(d, { recursive: true, force: true });
};
process.on('exit', cleanup);
const claimOf = (it) => waitFor(() => it.log.match(/https?:\/\/\S+#claim=\S+/)?.[0]);

const harbour = start('Harbour');
const { port } = harbour;
const dataDir = harbour.dir;
const claim = await claimOf(harbour);
const forGus = await claimOf(start('Lighthouse'));
const forMo = await claimOf(start('Lighthouse'));
// The browsers' made-up microphone is silent (a second of nothing, played over and over): its
// beeps would mark someone as speaking in one picture and not in the other, by chance.
const silence = join(dataDir, 'silence.wav');
{
  const rate = 48000;
  const wav = Buffer.alloc(44 + rate * 2);
  wav.write('RIFF', 0);
  wav.writeUInt32LE(36 + rate * 2, 4);
  wav.write('WAVEfmt ', 8);
  wav.writeUInt32LE(16, 16);
  wav.writeUInt16LE(1, 20);
  wav.writeUInt16LE(1, 22);
  wav.writeUInt32LE(rate, 24);
  wav.writeUInt32LE(rate * 2, 28);
  wav.writeUInt16LE(2, 32);
  wav.writeUInt16LE(16, 34);
  wav.write('data', 36);
  wav.writeUInt32LE(rate * 2, 40);
  writeFileSync(silence, wav);
}
// A picture to attach: evening over water, 480 × 270, as a PNG made here.
function picture() {
  const w = 480;
  const h = 270;
  const raw = Buffer.alloc((w * 3 + 1) * h);
  for (let y = 0; y < h; y++) {
    raw[y * (w * 3 + 1)] = 0;
    for (let x = 0; x < w; x++) {
      const i = y * (w * 3 + 1) + 1 + x * 3;
      const sea = y > h * 0.6;
      const sun = (x - 330) ** 2 + (y - 140) ** 2 < 900;
      const [r, g, b] = sun ? [250, 210, 140] : sea ? [30, 70 + (y % 9), 90] : [200 - y / 2, 120 - y / 4, 140];
      raw[i] = r;
      raw[i + 1] = g;
      raw[i + 2] = b;
    }
  }
  const crcTable = Array.from({ length: 256 }, (_, n) => {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
  });
  const crc = (buf) => {
    let c = 0xffffffff;
    for (const b of buf) c = crcTable[(c ^ b) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const chunk = (type, data) => {
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length);
    const body = Buffer.concat([Buffer.from(type), data]);
    const sum = Buffer.alloc(4);
    sum.writeUInt32BE(crc(body));
    return Buffer.concat([len, body, sum]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr[8] = 8;
  ihdr[9] = 2;
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('IDAT', deflateSync(raw)),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

const browser = await chromium.launch({
  args: ['--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream', `--use-file-for-fake-audio-capture=${silence}`],
});
async function open(url, viewport = { width: 1200, height: 800 }) {
  const context = await browser.newContext({ viewport, colorScheme: scheme, reducedMotion: 'reduce', locale: 'en-US' });
  // The theme, as the web client keeps it, before its first paint.
  await context.addInitScript((id) => {
    const key = 'schatter.settings';
    let kept = {};
    try {
      kept = JSON.parse(localStorage.getItem(key) || '{}') || {};
    } catch {}
    if (kept.theme !== id) localStorage.setItem(key, JSON.stringify({ ...kept, theme: id }));
  }, theme);
  // Guests sit folded at the foot of the members; Olivia reaches for them there.
  if (viewport.width !== W) await context.addInitScript(() => localStorage.setItem('schatter.guestsOpen', '1'));
  const page = await context.newPage();
  await page.goto(url);
  await page.getByTestId('name-input').waitFor();
  return page;
}
async function named(page, name) {
  await page.getByTestId('name-input').fill(name);
  await page.getByTestId('name-submit').click();
  await page.getByTestId('composer').waitFor();
  return page;
}
const enter = async (name, url, viewport) => named(await open(url, viewport), name);
const say = async (p, text) => {
  await p.getByTestId('composer').fill(text);
  await p.getByTestId('composer').press('Enter');
  await sleep(300);
};
const row = (p, text) => p.locator('[data-testid="message"]', { hasText: text }).first();
const member = (p, name) => p.locator('[data-testid^="member-"]').filter({ has: p.getByText(name, { exact: true }) }).first();
// A voice channel opens on its own page, with a button to join.
async function joinVoice(p) {
  await p.getByTestId('channel-Lounge').click();
  await p.getByTestId('stage-join').click();
  await p.locator('[data-testid="voice-panel"][data-status="connected"]').waitFor();
}
async function role(name, which) {
  await member(olivia, name).click({ button: 'right' });
  await olivia.getByTestId(`make-${which}`).click();
  await sleep(300);
  await olivia.keyboard.press('Escape');
}

// Olivia owns the server and writes; Gus is the one the web side shows, Mo the one shown here.
const olivia = await enter('Olivia', claim);
await olivia.getByTestId('server-menu').click();
await olivia.getByTestId('menu-invite').click();
await olivia.getByTestId('invite-create').click();
const invite = await waitFor(async () => {
  const v = await olivia.getByTestId('invite-link').inputValue();
  return v.includes('#invite=') ? v : null;
});
await olivia.keyboard.press('Escape');
for (const [kind, name] of [
  ['text', 'announcements'],
  ['text', 'design'],
  ['voice', 'Studio'],
]) {
  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId(`menu-new-${kind}`).click();
  await olivia.getByTestId('channel-name-input').fill(name);
  await olivia.getByTestId('channel-create-submit').click();
  await olivia.getByTestId(`channel-${name}`).waitFor();
}
await olivia.getByTestId('server-menu').click();
await olivia.getByTestId('menu-groups').click();
await olivia.getByTestId('group-name').fill('crew');
await olivia.getByTestId('group-create').click();
await sleep(300);
await olivia.keyboard.press('Escape');
await olivia.getByTestId('channel-general').click();

await say(olivia, 'Welcome to **Harbour**. Read the `rules` first, and *be kind*.\n> A quote, as it stands\nThe answer is ||forty-two||; more at https://example.org/about.');
await say(olivia, '```rust\nfn main() {\n    println!("hello");\n}\n```');
const pia = await enter('Pia', invite);
const theo = await enter('Theo', invite);
const rafa = await enter('Rafa', invite);
await say(pia, 'The ferry is late again, @everyone.');
await olivia.getByTestId('attach').waitFor();
await olivia.getByTestId('attach-file').setInputFiles({ name: 'evening.png', mimeType: 'image/png', buffer: picture() });
await olivia.locator('[data-testid="chip"][data-state="done"]').waitFor();
await say(olivia, 'The bay last night.');
await olivia.getByTestId('attach-file').setInputFiles({ name: 'tides.txt', mimeType: 'text/plain', buffer: Buffer.from('high 06:12\nlow 12:30\n') });
await olivia.locator('[data-testid="chip"][data-state="done"]').waitFor();
await say(olivia, 'And the tides for the week.');
await role('Theo', 'mod');
await role('Pia', 'regular');

// Both start at an invitation, before they have a name.
const gus = await open(invite, { width: W, height: H });
appDir = mkdtempSync(join(tmpdir(), 'compare-app-'));
writeFileSync(join(appDir, 'settings.json'), JSON.stringify({ theme, language: 'en' }));
const code = invite.split('#invite=')[1];
app = spawn(nativeBin, ['--address', `http://127.0.0.1:${port}`, '--invite', code, '--trace'], {
  env: { ...process.env, SCHATTER_NATIVE_DIR: appDir, SCHATTER_AUDIO: 'null', LANG: 'C.UTF-8', LANGUAGE: 'en' },
  stdio: ['ignore', 'pipe', 'inherit'],
});
app.stdout.on('data', (d) => (appLog += d));
const x = (...args) => execFileSync('xdotool', args.map(String));
const win = execFileSync('xdotool', ['search', '--sync', '--name', '^Schatter$']).toString().trim().split('\n')[0];
x('windowsize', win, W, H);
x('windowmove', win, 0, 0);
x('windowactivate', '--sync', win);
await sleep(3000);
// Native coordinates are of the window's inside; where that stands on the screen is learnt
// from the program itself once it is in, by a click on an empty place.
let ox = 0;
let oy = 0;
const nmove = async (px, py) => {
  x('mousemove', ox + px, oy + py);
  await sleep(500);
};
const nclick = async (px, py, button = 1) => {
  x('mousemove', ox + px, oy + py);
  await sleep(150);
  x('click', button);
  // A frame can take a second here: what the click opens has to stand before the next one.
  await sleep(1200);
};
const nkey = async (...keys) => {
  x('key', ...keys);
  await sleep(500);
};
const ntype = async (text) => {
  x('type', '--delay', 30, text);
  await sleep(300);
};
// Whether the program says `what` after `mark` (an index into its log), and if not, says so.
const said = async (mark, what, scene) => {
  try {
    await waitFor(() => appLog.slice(mark).includes(what), 3000);
  } catch {
    console.log(`native ${scene}: never said "${what}"`);
  }
};

let n = 0;
// Waits until the window stands still: on a CPU's Vulkan and a busy machine a frame can take a
// second, and a picture taken too soon shows what was there before, or a dialog half faded in.
// A blinking caret is not a change.
async function settle() {
  const grab = () => execFileSync('import', ['-window', win, '-depth', '8', 'gray:-'], { timeout: 20000, maxBuffer: 64 << 20 });
  let last = grab();
  for (let i = 0; i < 20; i++) {
    await sleep(700);
    const now = grab();
    let changed = 0;
    for (let j = 0; j < now.length && changed <= 600; j++) if (now[j] !== last[j]) changed++;
    if (now.length === last.length && changed <= 600) return;
    last = now;
  }
  console.log('native: the window never stood still');
}

async function shoot(name) {
  n += 1;
  const nn = String(n).padStart(2, '0');
  await gus.screenshot({ path: join(shots, `${nn}-${name}-web.png`) });
  // A window that has nothing to do may keep an unfinished frame (a dialog
  // half faded in); a pixel's move asks it to draw again, and keeps a hover.
  await sleep(1500);
  execFileSync('xdotool', ['mousemove_relative', '--', '1', '0']);
  await sleep(300);
  execFileSync('xdotool', ['mousemove_relative', '--', '-1', '0']);
  await settle();
  // Under load the last click's frame can still be on its way: once more.
  await sleep(1500);
  execFileSync('xdotool', ['mousemove_relative', '--', '1', '0']);
  await sleep(300);
  execFileSync('xdotool', ['mousemove_relative', '--', '-1', '0']);
  await settle();
  execFileSync('import', ['-window', win, join(shots, `${nn}-${name}-native.png`)], { timeout: 20000 });
  console.log('shot', `${nn}-${name}`);
}

await sleep(2000);
await shoot('start');
await named(gus, 'Gus');
// The field has the keys from the start.
await ntype('Mo');
await nkey('Return');
await waitFor(() => appLog.includes('TRACE ready'));
{
  const mark = appLog.length;
  await nclick(W - 60, H - 200);
  const [, cx, cy] = await waitFor(() => appLog.slice(mark).match(/TRACE click (-?[\d.]+) (-?[\d.]+)/));
  ox = W - 60 - Math.round(Number(cx));
  oy = H - 200 - Math.round(Number(cy));
}
await member(olivia, 'Mo').waitFor();
await member(olivia, 'Gus').waitFor();
await role('Gus', 'admin');
await role('Mo', 'admin');
await say(gus, 'Morning. The water is calm today.');
await say(olivia, 'Then let us not disturb it.');
// Olivia and Pia react and Olivia replies to herself, so that neither Gus (on the web) nor Mo
// (here) is the one who reacted or was answered: the two pictures then show the same message
// the same way.
for (const [p, emoji] of [
  [olivia, 'thumbs up'],
  [pia, 'thumbs up'],
  [pia, 'red heart'],
]) {
  const welcome = row(p, 'Welcome to');
  await welcome.hover();
  await welcome.getByTestId('message-react').evaluate((b) => b.click());
  await p.getByTestId('emoji-search').fill(emoji);
  await p.getByTestId('emoji-picker').getByRole('button', { name: emoji, exact: true }).first().click();
  await sleep(300);
}
const calm = row(olivia, 'not disturb');
await calm.hover();
// The toolbar may stand under the message above it: pressed, not clicked where it is.
await calm.getByTestId('message-reply').evaluate((b) => b.click());
await say(olivia, 'Noted, and welcome aboard.');
// Three in the lounge; Rafa stays a guest without voice.
for (const p of [olivia, pia, theo]) await joinVoice(p);
await gus.getByTestId('composer').focus();
await gus.mouse.move(W - 2, H - 2);
await sleep(1500);
void rafa;

// Where things are in the native window, at W × H, found from its pictures. Every one can be
// moved with NATIVE_AT.
const at = {
  rest: [W - 2, H - 2],
  composer: [620, 750],
  // Olivia's "Then let us not disturb it.", and the toolbar over it.
  message: [620, 653],
  react: [984, 616],
  reply: [1016, 616],
  // Mo's own last message, and the toolbar over it.
  own: [620, 699],
  edit: [984, 662],
  remove: [1016, 662],
  olivia: [1150, 64],
  pia: [1150, 224],
  menu: [160, 28],
  invite: [160, 74],
  files: [160, 110],
  groups: [160, 146],
  notifications: [160, 182],
  moderation: [160, 218],
  newText: [160, 254],
  serverSettings: [160, 326],
  channel: [140, 114],
  // In the menu of the channel, below its name to copy and its files.
  channelSettings: [196, 212],
  add: [32, 133],
  server: [32, 85],
  term: [560, 470],
  share: [239, 707],
  soundboard: [191, 707],
  games: [977, 28],
  lounge: [140, 270],
  // A voice channel opens on its own page here too, with its button to join.
  join: [686, 304],
  ...JSON.parse(process.env.NATIVE_AT ?? '{}'),
};
const settingsTab = (i) => [380, 132 + 32 * i];

// Closes what is open on the side a scene is being set on (`side`), never on the other: the
// other already stands as it is to be photographed.
let side = 'web';
const escape = async () => {
  if (side === 'web') {
    await gus.keyboard.press('Escape');
    await gus.keyboard.press('Escape');
    await gus.mouse.move(W - 2, H - 2);
  } else {
    await nkey('Escape');
    await nkey('Escape');
    // And a click on the veil, for a dialog whose field kept the key.
    await nclick(W - 4, H - 4);
  }
};
const dialog = (name, pressWeb, native) => [
  name,
  async () => {
    await escape();
    for (const id of pressWeb) await gus.getByTestId(id).click();
  },
  async () => {
    await escape();
    await native();
  },
  `dialog ${name}`,
];

const scenes = [
  ['chat', async () => {}, async () => nmove(...at.rest)],
  ['hover', async () => row(gus, 'not disturb').hover(), async () => nmove(...at.message)],
  ['emoji', async () => {
    await row(gus, 'not disturb').hover();
    await row(gus, 'not disturb').getByTestId('message-react').evaluate((b) => b.click());
  }, async () => {
    await nmove(...at.message);
    await nclick(...at.react);
  }, 'dialog emoji'],
  ['composer-text', async () => {
    await escape();
    await gus.getByTestId('composer').fill('Half a thought, **still** being written');
  }, async () => {
    await escape();
    await nclick(...at.composer);
    await ntype('Half a thought, **still** being written');
  }],
  ['composer-reply', async () => {
    await gus.getByTestId('composer').fill('');
    await row(gus, 'not disturb').hover();
    await row(gus, 'not disturb').getByTestId('message-reply').evaluate((b) => b.click());
  }, async () => {
    await nkey('ctrl+a');
    await nkey('BackSpace');
    await nmove(...at.message);
    await nclick(...at.reply);
  }],
  ['composer-mention', async () => {
    await gus.keyboard.press('Escape');
    await gus.getByTestId('composer').fill('@');
  }, async () => {
    await nkey('Escape');
    await nclick(...at.composer);
    await ntype('@');
  }],
  ['composer-edit', async () => {
    await gus.getByTestId('composer').fill('');
    await gus.keyboard.press('Escape');
    await say(gus, 'Same here, on the far shore.');
    await gus.getByTestId('composer').press('ArrowUp');
  }, async () => {
    await nkey('BackSpace');
    await nkey('Escape');
    await nclick(...at.composer);
    await ntype('Same here, on the far shore.');
    await nkey('Return');
    await sleep(500);
    await nkey('Up');
  }],
  ['own-hover', async () => {
    await gus.keyboard.press('Escape');
    await gus.getByTestId('composer').fill('');
    await row(gus, 'far shore').hover();
  }, async () => {
    await nkey('Escape');
    await nmove(...at.own);
  }],
  ['delete', async () => {
    await row(gus, 'far shore').hover();
    await row(gus, 'far shore').getByTestId('message-delete').evaluate((b) => b.click());
  }, async () => {
    await nmove(...at.own);
    await nclick(...at.remove);
  }, 'dialog confirm'],
  ['card', async () => {
    await escape();
    await member(gus, 'Olivia').click();
  }, async () => {
    await escape();
    await nclick(...at.olivia);
  }],
  ['person-menu', async () => {
    await escape();
    await member(gus, 'Pia').click({ button: 'right' });
  }, async () => {
    await escape();
    await nclick(...at.pia, 3);
  }],
  ['menu', async () => {
    await escape();
    await gus.getByTestId('server-menu').click();
  }, async () => {
    await escape();
    await nclick(...at.menu);
  }],
  dialog('invite', ['server-menu', 'menu-invite'], async () => {
    await nclick(...at.menu);
    await nclick(...at.invite);
  }),
  dialog('create-channel', ['server-menu', 'menu-new-text'], async () => {
    await nclick(...at.menu);
    await nclick(...at.newText);
  }),
  dialog('groups', ['server-menu', 'menu-groups'], async () => {
    await nclick(...at.menu);
    await nclick(...at.groups);
  }),
  dialog('notifications', ['server-menu', 'menu-notifications'], async () => {
    await nclick(...at.menu);
    await nclick(...at.notifications);
  }),
  dialog('moderation', ['server-menu', 'menu-moderation'], async () => {
    await nclick(...at.menu);
    await nclick(...at.moderation);
  }),
  ['channel-settings', async () => {
    await escape();
    await gus.getByTestId('channel-general').click({ button: 'right' });
    await gus.getByTestId('cm-settings').click();
  }, async () => {
    await escape();
    await nclick(...at.channel, 3);
    await nclick(...at.channelSettings);
  }, 'dialog channel-settings'],
  ['add-server', async () => {
    await escape();
    await gus.getByTestId('add-server').click();
  }, async () => {
    await escape();
    await nclick(...at.add);
  }, 'dialog add-server'],
  ['rail-tip', async () => {
    await escape();
    await gus.locator('[data-testid^="server-"]').first().hover();
    await sleep(1200);
  }, async () => {
    await escape();
    await nmove(...at.server);
    await sleep(1200);
  }],
  ['settings', async () => {
    await escape();
    await gus.getByTestId('open-settings').click();
  }, async () => {
    await escape();
    await nkey('ctrl+comma');
  }, 'dialog settings'],
  // A word explained when pointed at (`Term.svelte`).
  ['term', async () => gus.getByTestId('settings-panel').getByText('Public key').hover(), async () => nmove(...at.term)],
  ['settings-voice', async () => gus.getByTestId('settings-tab-voice').click(), async () => nclick(...settingsTab(1))],
  ['settings-screen', async () => gus.getByTestId('settings-tab-screen').click(), async () => nclick(...settingsTab(2))],
  ['settings-messages', async () => gus.getByTestId('settings-tab-messages').click(), async () => nclick(...settingsTab(3))],
  // The program is given its theme by name (no desktop here says light or dark), so the web
  // side picks the same one, and the same picture is ringed in both.
  ['settings-look', async () => {
    await gus.getByTestId('settings-tab-look').click();
    await gus.getByTestId(`theme-${theme}`).click();
    await gus.mouse.move(W - 2, H - 2);
  }, async () => nclick(...settingsTab(4))],
  ['settings-about', async () => gus.getByTestId('settings-tab-about').click(), async () => nclick(...settingsTab(5))],
  ['voice', async () => {
    await escape();
    await joinVoice(gus);
    await gus.mouse.move(W - 2, H - 2);
    await sleep(500);
  }, async () => {
    await escape();
    await nclick(...at.lounge);
    await sleep(1500);
    await nclick(...at.join);
    await sleep(1500);
    await nmove(...at.rest);
  }, 'join'],
  ['share-menu', async () => {
    await gus.getByTestId('screen-share').click();
  }, async () => nclick(...at.share)],
  ['soundboard', async () => {
    await escape();
    await gus.getByTestId('open-soundboard').click();
  }, async () => {
    await escape();
    await nclick(...at.soundboard);
  }],
  // Every game and everything about one, behind the Games button.
  ['games-menu', async () => {
    await escape();
    await gus.getByTestId('channel-general').click();
    await gus.getByTestId('games-menu').click();
  }, async () => {
    await escape();
    await nclick(...at.channel);
    await nclick(...at.games);
  }],
  dialog('files', ['server-menu', 'open-files'], async () => {
    await nclick(...at.menu);
    await nclick(...at.files);
  }),
  // A server one owns, added by its claim: in the rail, its menu and its settings.
  ['claimed', async () => {
    await escape();
    await gus.getByTestId('add-server').click();
    await gus.getByTestId('add-server-input').fill(forGus);
    await gus.getByTestId('add-server-submit').click();
    await gus.getByTestId('composer').waitFor();
    await sleep(1000);
    await gus.mouse.move(W - 2, H - 2);
  }, async () => {
    await escape();
    await nclick(...at.add);
    await ntype(forMo);
    await nkey('Return');
    await sleep(3000);
    await nmove(...at.rest);
  }],
  ['owner-menu', async () => gus.getByTestId('server-menu').click(), async () => nclick(...at.menu)],
  dialog('server-settings', ['server-menu', 'menu-rename'], async () => {
    await nclick(...at.menu);
    await nclick(...at.serverSettings);
  }),
];
for (const [name, web, native, expect] of scenes) {
  if (only && !only.includes(name)) {
    n += 1;
    continue;
  }
  side = 'web';
  try {
    await web();
  } catch (e) {
    console.log('web', name, e.message.split('\n')[0]);
  }
  const mark = appLog.length;
  side = 'native';
  await native();
  if (expect) await said(mark, expect, name);
  await sleep(name === 'emoji' ? 8000 : 1500);
  await shoot(name);
}
await browser.close();
process.exit(0);
