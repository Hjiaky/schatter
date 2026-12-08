// The web client, in Chromium, listening to (and watching) the bot.
//
//   node browser.mjs music media/music.ogg --seconds 180 [--pause 60:5] [--stamp-gaps]
//   node browser.mjs film media/film.mp4 --seconds 120 [--pause 30:5]
//
// Starts the spike with --browser (it starts the server, the bot and the
// core listener), joins the voice channel in the real web client, watches
// the bot's screen for `film`, then lets the bot play and reads Chromium's
// own statistics of what it received every second (`getStats`, the
// `inbound-rtp` of the bot's tracks). For `film` it also catches the film's
// marks where Chromium shows and plays them (see measure.mjs; control.mjs
// gives the same measurement between two browsers). Prints one JSON
// report, and the spike's own report after it. Needs `cargo build
// --release` here and at the repository root, and `pnpm --dir client build`.

import { spawn } from 'node:child_process';
import { mkdirSync } from 'node:fs';
import { chromium, enter, installMarks, perSecond, readStats, syncOf, watch } from './measure.mjs';

const [what, file, ...rest] = process.argv.slice(2);
const spike = spawn('./target/release/media-spike', [what, file, ...rest, '--browser'], { stdio: ['pipe', 'pipe', 'inherit'] });
let out = '';
const browserLine = new Promise((resolve) => {
  spike.stdout.on('data', (d) => {
    out += d;
    const m = out.match(/BROWSER (\S+) BOT (\S+)/);
    if (m) resolve({ url: m[1], bot: m[2] });
  });
});
let done = false;
const finished = new Promise((resolve) => spike.on('exit', resolve)).then(() => (done = true));

const { url, bot } = await browserLine;
const browser = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required', '--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream'] });
const page = await enter(browser, url, 'Ada');
if (what === 'film') {
  await watch(page, bot);
  await installMarks(page, bot);
}
mkdirSync('out', { recursive: true });
spike.stdin.write('go\n');

const samples = [];
let shot = false;
while (!done) {
  const s = await readStats(page, bot).catch(() => null);
  if (s) samples.push(s);
  if (!shot && samples.length === 5) {
    shot = true;
    await page.screenshot({ path: `out/browser-${what}.png` });
  }
  await new Promise((r) => setTimeout(r, 1000));
}
await finished;
const marks = what === 'film' ? await page.evaluate(() => window.__marks) : null;
await browser.close();
const last = samples.at(-1)?.got ?? [];
console.log('BROWSER-REPORT ' + JSON.stringify({ what, totals: last, sync: syncOf(marks), per_second: perSecond(samples) }, null, 1));
console.log(out.slice(out.indexOf('REPORT')));
