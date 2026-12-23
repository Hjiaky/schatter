// The web client and this program side by side, on one server with the
// same things in it: Gus in Chromium, Mo here, scene by scene (the chat, a
// hovered message, the emoji picker, every page of the settings and a
// word explained in them, the
// server's menu, adding a server, a call, a game, a member's card). For each scene
// <scene>-web.png, <scene>-native.png and the two side by side, <scene>.png.
// Nothing is compared: a person looks. Run by compare.sh, which gives it a
// display; NATIVE_AT='{"olivia":[x,y],...}' moves where it clicks.
//
//   SHOTS=dir [SCHEME=dark|light] [ONLY=scene,scene] node compare.mjs
import { execFileSync, spawn } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..');
const { chromium } = createRequire(join(root, 'e2e/package.json'))('playwright');
const pick = (...paths) => paths.find(existsSync) ?? paths[paths.length - 1];
const serverBin = process.env.SCHATTER_BIN ?? pick(join(root, 'target/release/schatter'), join(root, 'target/debug/schatter'));
const nativeBin = process.env.SCHATTER_NATIVE_BIN ?? join(here, 'target/debug/schatter-native');

const shots = resolve(process.env.SHOTS ?? 'compare-shots');
const scheme = process.env.SCHEME ?? 'dark';
const only = process.env.ONLY?.split(',');
const W = 1400;
const H = 860;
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

const port = 20000 + Math.floor(Math.random() * 20000);
const dataDir = mkdtempSync(join(tmpdir(), 'compare-'));
const server = spawn(serverBin, ['--listen', `127.0.0.1:${port}`, '--data-dir', dataDir, '--name', 'Harbour', '--guest-mode', 'off'], { stdio: ['ignore', 'pipe', 'pipe'] });
let log = '';
server.stdout.on('data', (d) => (log += d));
server.stderr.on('data', (d) => (log += d));
let app;
let appDir;
const cleanup = () => {
  server.kill();
  app?.kill();
  rmSync(dataDir, { recursive: true, force: true });
  if (appDir) rmSync(appDir, { recursive: true, force: true });
};
process.on('exit', cleanup);

const claim = await waitFor(() => log.match(/https?:\/\/\S+#claim=\S+/)?.[0]);
// The browser's made-up microphone is silent (a second of nothing, played over and over): its
// beeps would mark Gus as speaking in one picture and not in the other, by chance.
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
const browser = await chromium.launch({
  args: ['--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream', `--use-file-for-fake-audio-capture=${silence}`],
});
async function enter(name, url, viewport) {
  const context = await browser.newContext({ viewport, colorScheme: scheme, reducedMotion: 'reduce' });
  const page = await context.newPage();
  await page.goto(url);
  await page.getByTestId('name-input').fill(name);
  await page.getByTestId('name-submit').click();
  await page.getByTestId('composer').waitFor();
  return page;
}
const say = async (p, text) => {
  await p.getByTestId('composer').fill(text);
  await p.getByTestId('composer').press('Enter');
  await sleep(300);
};
const row = (p, text) => p.locator('[data-testid="message"]', { hasText: text }).first();

// Olivia owns the server and writes; Gus is the guest the web side shows.
const olivia = await enter('Olivia', claim, { width: 1200, height: 800 });
await olivia.getByTestId('server-menu').click();
await olivia.getByTestId('menu-invite').click();
await olivia.getByTestId('invite-create').click();
const invite = await waitFor(async () => {
  const v = await olivia.getByTestId('invite-link').inputValue();
  return v.includes('#invite=') ? v : null;
});
await olivia.keyboard.press('Escape');
await say(olivia, 'Welcome to **Harbour**. Read the `rules` first, and *be kind*.\n> A quote, as it stands\nThe answer is ||forty-two||; more at https://example.org/about.');
await say(olivia, '```rust\nfn main() {\n    println!("hello");\n}\n```');
const gus = await enter('Gus', invite, { width: W, height: H });

// Mo, in the native client.
appDir = mkdtempSync(join(tmpdir(), 'compare-app-'));
writeFileSync(join(appDir, 'settings.json'), JSON.stringify({ theme: scheme === 'dark' ? 'moss-dark' : 'moss-light' }));
const code = invite.split('#invite=')[1];
app = spawn(nativeBin, ['--address', `http://127.0.0.1:${port}`, '--invite', code, '--name', 'Mo', '--trace'], {
  env: { ...process.env, SCHATTER_NATIVE_DIR: appDir, SCHATTER_AUDIO: 'null' },
  stdio: ['ignore', 'pipe', 'inherit'],
});
let appLog = '';
app.stdout.on('data', (d) => (appLog += d));
await waitFor(() => appLog.includes('TRACE ready'));
await say(gus, 'Morning. The water is calm today.');
await say(olivia, 'Then let us not disturb it.');
// Olivia reacts and replies to herself, so that neither Gus (on the web) nor Mo (here) is the
// one who reacted or was answered: the two pictures then show the same message the same way.
const welcome = row(olivia, 'Welcome to');
await welcome.hover();
await welcome.getByTestId('message-react').click();
await olivia.getByTestId('emoji-search').fill('thumbs up');
await olivia.getByTestId('emoji-picker').getByRole('button', { name: 'thumbs up' }).click();
await sleep(300);
const calm = row(olivia, 'not disturb');
await calm.hover();
await calm.getByTestId('message-reply').click();
await say(olivia, 'Noted, and welcome aboard.');
// The line to write in has the keys in both.
await gus.getByTestId('composer').focus();
await gus.mouse.move(W - 2, H - 2);
await sleep(1500);

const x = (...args) => execFileSync('xdotool', args.map(String));
const win = execFileSync('xdotool', ['search', '--sync', '--name', '^Schatter$']).toString().trim().split('\n')[0];
x('windowsize', win, W, H);
x('windowmove', win, 0, 0);
x('windowactivate', '--sync', win);
await sleep(800);
// Native coordinates are of the window's inside; the window stands at 0,0.
const geo = execFileSync('xwininfo', ['-id', win]).toString();
const ox = Number(geo.match(/Absolute upper-left X:\s+(-?\d+)/)[1]);
const oy = Number(geo.match(/Absolute upper-left Y:\s+(-?\d+)/)[1]);
const nclick = async (px, py) => {
  x('mousemove', ox + px, oy + py);
  await sleep(150);
  x('click', 1);
  await sleep(500);
};
const nmove = async (px, py) => {
  x('mousemove', ox + px, oy + py);
  await sleep(500);
};
const nkey = async (...keys) => {
  x('key', ...keys);
  await sleep(500);
};

async function shoot(name) {
  const web = join(shots, `${name}-web.png`);
  const native = join(shots, `${name}-native.png`);
  await gus.screenshot({ path: web });
  await sleep(300);
  execFileSync('import', ['-window', win, native], { timeout: 20000 });
  execFileSync('convert', [web, native, '-background', '#ff00ff', '-splice', '0x0', '+append', join(shots, `${name}.png`)]);
  console.log('shot', name);
}

// Where things are in the native window: found from its first pictures.
const N = JSON.parse(process.env.NATIVE_AT ?? '{}');
const scenes = [
  ['chat', async () => {}, async () => nmove(W - 2, H - 2)],
  ['hover', async () => row(gus, 'Welcome to').hover(), async () => nmove(...(N.welcome ?? [700, 400]))],
  ['emoji', async () => {
    await row(gus, 'Welcome to').hover();
    await row(gus, 'Welcome to').getByTestId('message-react').click();
  }, async () => {
    await nmove(...(N.welcome ?? [700, 400]));
    await nclick(...(N.react ?? [463, 474]));
  }],
  ['settings', async () => {
    await gus.keyboard.press('Escape');
    await gus.getByTestId('open-settings').click();
  }, async () => {
    await nkey('Escape');
    await nkey('ctrl+comma');
  }],
  // A word explained when pointed at (`Term.svelte`).
  ['term', async () => gus.getByTestId('settings-panel').getByText('Public key').hover(), async () => nmove(575, 490)],
  ['settings-voice', async () => gus.getByTestId('settings-tab-voice').click(), async () => nclick(448, 206)],
  ['settings-screen', async () => gus.getByTestId('settings-tab-screen').click(), async () => nclick(448, 238)],
  ['settings-messages', async () => gus.getByTestId('settings-tab-messages').click(), async () => nclick(448, 270)],
  // The program is given its theme by name (no desktop here says light or dark), so the web
  // side picks the same one, and the same picture is ringed in both.
  ['settings-look', async () => {
    await gus.getByTestId('settings-tab-look').click();
    await gus.getByTestId(`theme-moss-${scheme}`).click();
    await gus.mouse.move(W - 2, H - 2);
  }, async () => nclick(448, 302)],
  ['settings-about', async () => gus.getByTestId('settings-tab-about').click(), async () => nclick(448, 334)],
  ['menu', async () => {
    await gus.keyboard.press('Escape');
    await gus.getByTestId('server-menu').click();
  }, async () => {
    await nkey('Escape');
    await nclick(...(N.menu ?? [180, 28]));
  }],
  ['add-server', async () => {
    await gus.keyboard.press('Escape');
    await gus.getByTestId('add-server').click();
  }, async () => {
    await nkey('Escape');
    await nclick(...(N.add ?? [32, 76]));
  }],
  ['voice', async () => {
    await gus.keyboard.press('Escape');
    await gus.getByTestId('channel-Lounge').click();
    await gus.locator('[data-testid="voice-panel"][data-status="connected"]').waitFor();
    await gus.mouse.move(W - 2, H - 2);
    await sleep(500);
  }, async () => {
    await nkey('Escape');
    await nkey('ctrl+j');
    await sleep(1500);
    await nmove(W - 2, H - 2);
  }],
  // Every game and everything about one, behind the Games button.
  ['games-menu', async () => {
    await gus.keyboard.press('Escape');
    await gus.getByTestId('games-menu').click();
  }, async () => {
    await nkey('Escape');
    await nclick(1104, 28);
  }],
  // A game stands where a watched screen does: above the messages.
  ['game', async () => {
    await gus.keyboard.press('Escape');
    await gus.getByTestId('games-menu').click();
    await gus.getByTestId('game-here').click();
    await sleep(1500);
  }, async () => {
    await nkey('Escape');
    await nkey('ctrl+shift+p');
    await sleep(1500);
  }],
  ['card', async () => {
    await gus.locator('[data-testid^="member-"]', { hasText: 'Olivia' }).first().click();
  }, async () => nclick(...(N.olivia ?? [1290, 64]))],
];
for (const [name, web, native] of scenes) {
  if (only && !only.includes(name)) continue;
  try {
    await web();
  } catch (e) {
    console.log('web', name, e.message.split('\n')[0]);
  }
  await native();
  await sleep(name === 'emoji' ? 8000 : 1500);
  await shoot(name);
}
writeFileSync(join(shots, 'app.log'), appLog);
await browser.close();
process.exit(0);
