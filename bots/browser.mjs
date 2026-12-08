// The real web client, in Chromium, with the music or the film bot in its voice channel.
//
//   node bots/browser.mjs music FILE [--seconds 40]
//   node bots/browser.mjs film FILE [--seconds 40]
//
// Starts a server (the binary `cargo build` made), claims it in a browser, joins the voice
// channel there, lets the bot in by an invite for a bot, uploads FILE and names the bot with it
// as people do. Then reads Chromium's own statistics of the bot's tracks every second
// (`getStats`): loss, the jitter buffer, concealment, stretching, pictures decoded, dropped and
// frozen, the codec. Halfway it presses the panel's "Pause" button, and three seconds later
// "Play", as a person would. For a film it watches the share and catches where Chromium shows
// the film's white picture and plays its beep (`spikes/media/measure.mjs`, whose method has a
// bias of its own, see docs/design/bots-media-spike.md §3). Prints one JSON report and leaves
// a screenshot in bots/browser-{music,film}.png.
//
// Needs `pnpm --dir client build`, `cargo build` (the server and the music bot) and, for the
// film, `cargo build` in bots/film.

import { spawn } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { startServer, waitFor } from '../e2e/common.mjs';
import { chromium, installMarks, perSecond, readStats, syncOf } from '../spikes/media/measure.mjs';

const [what, file, ...rest] = process.argv.slice(2);
if (!['music', 'film'].includes(what) || !file) throw new Error('node bots/browser.mjs music|film FILE [--seconds N]');
const at = rest.indexOf('--seconds');
const seconds = at >= 0 ? Number(rest[at + 1]) : 40;
const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const bin =
  what === 'music'
    ? ['release', 'debug'].map((p) => join(root, 'target', p, 'schatter-music-bot')).find(existsSync)
    : ['release', 'debug'].map((p) => join(root, 'bots/film/target', p, 'schatter-film-bot')).find(existsSync);
if (!bin) throw new Error(`no ${what} bot built`);

const server = startServer(['--voice-ip', '127.0.0.1', '--max-upload-mb', '500', '--storage-member-mb', '2000', '--upload-daily-mb', '2000']);
const claim = await waitFor('the claim link', () => server.log.match(/#claim=(\S+)/)?.[1], 20000);
const url = `http://127.0.0.1:${server.port}`;
const dir = mkdtempSync(join(tmpdir(), 'schatter-browser-bot-'));
const browser = await chromium.launch({
  args: ['--autoplay-policy=no-user-gesture-required', '--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream'],
});
let bot;
try {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  await context.addInitScript(() => {
    window.__schatterTest = true;
    try { localStorage.setItem('schatter.guestsOpen', '1'); } catch {}
  });
  const page = await context.newPage();
  page.on('pageerror', (e) => console.error('page error:', e.message));
  await page.goto(`${url}/#claim=${claim}`);
  await page.getByTestId('name-input').fill('Olivia');
  await page.getByTestId('name-submit').click();
  await page.getByTestId('composer').waitFor();
  await page.getByTestId('channel-Lounge').dblclick();
  await page.locator('[data-testid="voice-panel"][data-status="connected"]').waitFor();

  // An invite for a bot, which marks whoever comes in by it.
  await page.evaluate(() => window.__schatter.servers[0].createBotInvite(86400));
  const code = await waitFor('an invite for a bot', () => page.evaluate(() => window.__schatter.servers[0].botInvite?.code));
  const name = what === 'music' ? 'Tuner' : 'Reel';
  const args = ['--server', url, '--key', join(dir, 'bot.key'), '--invite', String(code), '--name', name];
  if (what === 'film') args.push('--cache', join(dir, 'cache'));
  bot = spawn(bin, args, { stdio: ['ignore', 'inherit', 'inherit'] });
  const botId = await waitFor('the bot', () =>
    page.evaluate((name) => {
      const c = window.__schatter.servers[0];
      return [...Object.values(c.members ?? {})].find((m) => m.name === name && m.bot)?.id;
    }, name),
  );

  // Upload the file into the voice channel's writing, and name the bot with it.
  const bytes = readFileSync(file).toString('base64');
  await page.evaluate(
    async ({ bytes, fileName, type, botId, name }) => {
      const c = window.__schatter.servers[0];
      const lounge = c.channels.find((ch) => ch.name === 'Lounge').id;
      const data = Uint8Array.from(atob(bytes), (ch) => ch.charCodeAt(0));
      const meta = await c.upload(lounge, new File([data], fileName, { type }), {
        spoiler: false,
        onProgress() {},
        signal: new AbortController().signal,
      });
      c.sendMessage(lounge, `@${name}`, { at: [botId], files: [meta] });
    },
    { bytes, fileName: basename(file), type: what === 'music' ? 'audio/ogg' : 'video/mp4', botId, name },
  );

  if (what === 'film') {
    await page.getByTestId(`screen-watch-${botId}`).click({ timeout: 120000 });
    await page.waitForFunction((u) => !!window.__schatter.voice.screens[u], botId, { timeout: 15000 });
    await installMarks(page, botId);
  } else {
    await waitFor('the bot\'s voice', () => page.evaluate((u) => !!window.__schatter.voice.remotes.get(u), botId), 60000);
  }

  const samples = [];
  const start = Date.now();
  let paused = null;
  let played = false;
  let shot = false;
  while (Date.now() - start < seconds * 1000) {
    const s = await readStats(page, botId).catch(() => null);
    if (s) samples.push(s);
    const t = (Date.now() - start) / 1000;
    if (!shot && t > 6) {
      shot = true;
      await page.screenshot({ path: join(root, `bots/browser-${what}.png`) });
    }
    if (paused === null && t > seconds / 2) {
      paused = t;
      await page.locator('[data-testid="panel-button"][data-id="pause"]').last().click();
    }
    if (paused !== null && !played && t > paused + 3) {
      played = true;
      await page.locator('[data-testid="panel-button"][data-id="play"]').last().click();
    }
    await new Promise((r) => setTimeout(r, 1000));
  }
  const marks = what === 'film' ? await page.evaluate(() => window.__marks) : null;
  const last = samples.at(-1)?.got ?? [];
  console.log(
    'BROWSER-REPORT ' +
      JSON.stringify({ what, file: basename(file), paused_at_s: paused, totals: last, sync: syncOf(marks), per_second: perSecond(samples) }, null, 1),
  );
} finally {
  bot?.kill();
  await browser.close();
  server.stop();
  rmSync(dir, { recursive: true, force: true });
}
