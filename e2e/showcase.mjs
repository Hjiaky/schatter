// The pictures of the README (docs/readme) and of the wiki (docs/wiki/images): a small server with
// a few people in it, driven in a real browser against a real server, so that nothing in them is
// drawn by hand.
//
//   node e2e/showcase.mjs FILM [DIR]     save the pictures to DIR (docs if none is given)
//
// FILM is what is shared in `share.gif`, which moves. The one there is Big Buck Bunny (© Blender
// Foundation, CC BY 3.0, named under the picture), from
// https://raw.githubusercontent.com/mediaelement/mediaelement-files/master/big_buck_bunny.webm
//
// Needs `pnpm --dir client build` and `cargo build`, like the other scripts here, and ffmpeg for
// the GIF. Not a check: it fails only where it cannot take a picture.
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { sentence } from '../client/scripts/sounds.mjs';
import { chromium, connected, enter, messageRow, microphone, say, startServer, waitFor } from './common.mjs';

const root = join(import.meta.dirname, '..');
const [film, docs = join(root, 'docs')] = process.argv.slice(2);
if (!film) throw new Error('Which film is shared? node e2e/showcase.mjs FILM [DIR]');
const out = resolve(docs, 'readme');
const wiki = resolve(docs, 'wiki/images');
for (const dir of [out, wiki]) mkdirSync(dir, { recursive: true });
// The whole window, which only the two pictures put together below are made of.
const scratch = mkdtempSync(join(tmpdir(), 'schatter-showcase-'));
const whole = join(scratch, 'main.png');

// Wide enough for the list of members, and no wider: the README shows these at about 800 pixels,
// and what is written in them should still be readable there.
const VIEW = { width: 1100, height: 688 };
const LINE = 'Voice and text chat for the people you know, on a server you run yourself.';
const FONT = "system-ui, -apple-system, 'Segoe UI', Roboto, 'Helvetica Neue', 'Noto Sans', sans-serif";

const server = startServer(['--name', 'Still Water']);
const speaking = microphone('speech.wav', sentence(-26, 1, 0.2).samples);
let browser;

async function person(name, url) {
  const context = await browser.newContext({ viewport: VIEW, colorScheme: 'dark', deviceScaleFactor: 2, reducedMotion: 'reduce' });
  return enter(context, name, url);
}

const settle = (page) => page.waitForTimeout(350);

// A picture of what `locator` matches, with a little around it. Every such picture is four wide
// and three high, so three of them make a row.
async function around(page, locator, name, pad = 14) {
  const boxes = await locator.evaluateAll((els) =>
    els.map((el) => {
      const r = el.getBoundingClientRect();
      return [r.left, r.top, r.right, r.bottom];
    }),
  );
  if (!boxes.length) throw new Error(`nothing to take a picture of for ${name}`);
  const left = Math.min(...boxes.map((b) => b[0])) - pad;
  const top = Math.min(...boxes.map((b) => b[1])) - pad;
  const right = Math.max(...boxes.map((b) => b[2])) + pad;
  const bottom = Math.max(...boxes.map((b) => b[3])) + pad;
  let width = right - left;
  let height = bottom - top;
  if (width / height < 4 / 3) width = (height * 4) / 3;
  else height = (width * 3) / 4;
  width = Math.min(width, VIEW.width);
  height = Math.min(height, VIEW.height);
  const x = Math.max(0, Math.min((left + right) / 2 - width / 2, VIEW.width - width));
  const y = Math.max(0, Math.min((top + bottom) / 2 - height / 2, VIEW.height - height));
  await settle(page);
  await page.screenshot({ path: join(out, `${name}.png`), clip: { x, y, width, height } });
  console.log(`saved ${name}.png`);
}

const react = async (page, text, emoji) => {
  const row = messageRow(page, text);
  await row.hover();
  await row.getByTestId('message-react').click();
  await page.getByTestId('emoji-search').fill(emoji);
  await page.getByTestId('emoji-picker').getByRole('button', { name: emoji }).click();
};

// What the shared screen shows: the film, from where something happens in it.
const filmScreen = () => {
  navigator.mediaDevices.getDisplayMedia = async () => {
    const video = (window.film = document.createElement('video'));
    // As a blob it can be wound on.
    video.src = URL.createObjectURL(await (await fetch('/film')).blob());
    video.muted = true;
    video.loop = true;
    video.currentTime = 42;
    await video.play();
    return video.captureStream();
  };
};

/** `page` for some seconds as a GIF, `width` pixels wide. */
async function moving(page, file, seconds, width) {
  const from = Date.now();
  let n = 0;
  while (Date.now() - from < seconds * 1000) {
    await page.screenshot({ path: join(scratch, `frame-${String(n++).padStart(4, '0')}.png`), scale: 'css' });
  }
  const fps = (n * 1000) / (Date.now() - from);
  const filter = `fps=10,scale=${width}:-1:flags=lanczos,split[a][b];[a]palettegen=stats_mode=full[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle`;
  execFileSync('ffmpeg', ['-v', 'error', '-y', '-framerate', String(fps), '-i', join(scratch, 'frame-%04d.png'), '-vf', filter, file]);
  console.log(`saved ${file} (${n} pictures, ${fps.toFixed(1)} a second)`);
}

const picture = async (page, name) => {
  await settle(page);
  await page.screenshot({ path: join(wiki, `${name}.png`), scale: 'css' });
  console.log(`saved ${name}.png`);
};

const dataUrl = (file, type) => `data:${type};base64,${readFileSync(file).toString('base64')}`;

// The two pictures that are put together from others: the head of the README, and the picture a
// link to the repository is shown with (1280 by 640, set by hand in the repository's settings).
async function compose() {
  const mark = dataUrl(join(root, 'client/public/favicon.svg'), 'image/svg+xml');
  const main = dataUrl(whole, 'image/png');
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 2 });
  const page = await context.newPage();
  await page.setContent(`<!doctype html><body style="margin:0;background:transparent;font-family:${FONT}">
    <div id="head" style="width:880px;box-sizing:border-box;background:#1b1a17;border-radius:16px;padding:48px 48px 0;overflow:hidden">
      <div style="display:flex;align-items:center;gap:14px">
        <img src="${mark}" width="60" height="60" alt="">
        <div style="font-size:46px;font-weight:500;color:#e7e2d7;letter-spacing:-0.01em">Schatter</div>
      </div>
      <div style="margin-top:14px;font-size:22px;line-height:1.45;color:#c5c0b4;max-width:620px">${LINE}</div>
      <div style="margin-top:30px;height:440px;overflow:hidden;border-radius:10px 10px 0 0;box-shadow:0 0 0 1px #35332d">
        <img src="${main}" style="display:block;width:100%" alt="">
      </div>
    </div>`);
  await page.locator('#head img').last().evaluate((img) => img.decode());
  await page.locator('#head').screenshot({ path: join(out, 'head.png'), omitBackground: true });
  console.log('saved head.png');
  await context.close();

  const flat = await browser.newContext({ viewport: { width: 1280, height: 640 }, deviceScaleFactor: 1 });
  const card = await flat.newPage();
  await card.setContent(`<!doctype html><body style="margin:0;font-family:${FONT}">
    <div style="width:1280px;height:640px;background:#1b1a17;color:#e7e2d7;position:relative;overflow:hidden">
      <div style="position:absolute;left:80px;top:0;bottom:0;width:440px;display:flex;flex-direction:column;justify-content:center;gap:22px">
        <img src="${mark}" width="84" height="84" alt="" style="margin-left:-10px">
        <div style="font-size:72px;font-weight:500;letter-spacing:-0.015em;line-height:1">Schatter</div>
        <div style="font-size:28px;line-height:1.4;color:#c5c0b4">${LINE}</div>
      </div>
      <img id="shot" src="${main}" alt="" style="position:absolute;left:584px;top:88px;width:1000px;border-radius:14px;box-shadow:0 0 0 1px #3a3832,0 24px 60px rgba(0,0,0,.45)">
    </div>`);
  await card.locator('#shot').evaluate((img) => img.decode());
  await card.screenshot({ path: join(out, 'social.png') });
  console.log('saved social.png');
  await flat.close();
}

try {
  const claimLink = await waitFor('the claim link', () => server.log.match(/https?:\/\/\S+#claim=\S+/)?.[0]);
  browser = await chromium.launch({ args: speaking });

  const fresh = await (await browser.newContext({ viewport: VIEW, colorScheme: 'dark', reducedMotion: 'reduce' })).newPage();
  await fresh.goto(`http://127.0.0.1:${server.port}`);
  await fresh.getByTestId('name-input').fill('Mei');
  await picture(fresh, 'welcome');
  await fresh.context().close();

  const olivia = await person('Olivia', claimLink);
  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-invite').click();
  await olivia.getByTestId('invite-create').click();
  const invite = await waitFor('an invite link', async () => {
    const value = await olivia.getByTestId('invite-link').inputValue();
    return value.includes('#invite=') ? value : null;
  });
  await picture(olivia, 'invite');
  await olivia.keyboard.press('Escape');

  const mei = await person('Mei', invite);
  const jonas = await person('Jonas', invite);
  const meiId = await mei.evaluate(() => window.__schatter.identity.pub);
  const jonasId = await jonas.evaluate(() => window.__schatter.identity.pub);
  // Olivia vouches for both: they are no guests.
  for (const id of [jonasId, meiId]) {
    await olivia.getByTestId(`member-${id}`).click({ button: 'right' });
    if (id === meiId) await picture(olivia, 'person-menu');
    await olivia.getByTestId('make-regular').click();
    await olivia.keyboard.press('Escape');
  }

  for (const name of ['boats', 'music']) {
    await olivia.getByTestId('server-menu').click();
    await olivia.getByTestId('menu-new-text').click();
    await olivia.getByTestId('channel-name-input').fill(name);
    await olivia.getByTestId('channel-create-submit').click();
    await mei.getByTestId(`channel-${name}`).waitFor();
  }
  for (const page of [olivia, mei, jonas]) await page.getByTestId('channel-general').click();

  // A morning in #general.
  await say(olivia, 'Morning. The water is calm today.');
  await messageRow(mei, 'The water is calm today').waitFor();
  await say(mei, 'Then let us not disturb it.');
  await messageRow(olivia, 'let us not disturb it').waitFor();
  await say(jonas, 'The mooring script is fixed: `tide --at dawn` answers again.');
  await messageRow(olivia, 'mooring script').waitFor();
  await say(olivia, '**Friday** we take the boat out. Who is in?');
  await messageRow(mei, 'we take the boat out').waitFor();
  await react(mei, 'we take the boat out', 'thumbs up');
  await react(jonas, 'we take the boat out', 'thumbs up');
  await messageRow(olivia, 'we take the boat out').getByTestId('reaction').filter({ hasText: '2' }).waitFor();
  await messageRow(mei, 'we take the boat out').hover();
  await messageRow(mei, 'we take the boat out').getByTestId('message-reply').click();
  await say(mei, 'In. I bring the charts.');
  await messageRow(olivia, 'I bring the charts').waitFor();
  await react(olivia, 'I bring the charts', 'sailboat');

  // Everyone drops into the lounge; the conversation stays open.
  for (const page of [olivia, mei, jonas]) {
    await page.getByTestId('channel-Lounge').dblclick();
    await connected(page);
  }
  await olivia.getByTestId('channel-general').click();
  await olivia.mouse.move(600, 60);
  await olivia.waitForTimeout(1500);
  await settle(olivia);
  await olivia.screenshot({ path: whole });

  // Mei shares a film; Olivia watches.
  await olivia.getByTestId('channel-Lounge').click();
  await mei.route('**/film', (route) => route.fulfill({ path: film, contentType: 'video/webm' }));
  await mei.evaluate(filmScreen);
  await mei.getByTestId('screen-share').click();
  await mei.getByTestId('screen-share-motion').click();
  await mei.locator('[data-testid="screen-share"][aria-pressed="true"]').waitFor();
  await olivia.getByTestId(`screen-watch-${meiId}`).click();
  await waitFor('the shared screen to play', () =>
    olivia.evaluate((testId) => {
      const video = document.querySelector(`[data-testid="${testId}"] video`);
      return video && video.videoWidth > 0 && video.currentTime > 0.5 ? true : null;
    }, `screen-tile-${meiId}`),
  );
  await olivia.mouse.move(600, 660);
  await olivia.waitForTimeout(800);
  // The film large and little else: no list of members, in a lower window.
  await olivia.getByTestId('toggle-members').click();
  await olivia.setViewportSize({ width: 1000, height: 560 });
  await waitFor('the bunny to come out', () => mei.evaluate(() => window.film.currentTime > 47.5));
  await moving(olivia, join(out, 'share.gif'), 5, 800);
  await olivia.setViewportSize(VIEW);
  await olivia.getByTestId('toggle-members').click();
  await mei.getByTestId('screen-share').click();
  await olivia.getByTestId(`screen-tile-${meiId}`).waitFor({ state: 'detached' });

  // A game of pool in #general.
  for (const page of [olivia, jonas]) await page.getByTestId('channel-general').click();
  const games = async (page) => {
    if (!(await page.getByTestId('games').count())) await page.getByTestId('games-menu').click();
    return page.getByTestId('games');
  };
  await (await games(olivia)).getByTestId('tables-on').click();
  await (await games(olivia)).getByTestId('game-invite').click();
  await (await games(olivia)).getByTestId('game-waiting').waitFor();
  await olivia.keyboard.press('Escape');
  await jonas.getByTestId('game-invitation').last().getByTestId('game-join').click();
  await olivia.locator('[data-testid="game-panel"][data-turn="0"]').waitFor();
  await olivia.waitForTimeout(1200);
  if (await olivia.getByTestId('games').count()) await olivia.getByTestId('games-menu').click();
  await olivia.getByTestId('games').waitFor({ state: 'detached' });
  await olivia.mouse.move(600, 660);
  await around(olivia, olivia.getByTestId('game-panel'), 'pool', 6);
  await olivia.getByTestId('game-panel').getByRole('button', { name: 'Close' }).click();
  await olivia.getByTestId('game-panel').waitFor({ state: 'detached' });

  // The themes.
  await olivia.getByTestId('open-settings').click();
  await olivia.getByTestId('settings-tab-look').click();
  await olivia.getByTestId('theme-moss-dark').waitFor();
  await olivia.mouse.move(40, 660);
  await around(olivia, olivia.locator('[data-testid^="theme-"]'), 'themes', 18);

  await olivia.keyboard.press('Escape');

  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-rename').click();
  await picture(olivia, 'server-settings');

  await compose();
  console.log('done');
} catch (e) {
  console.error(`failed: ${e.stack}`);
  process.exitCode = 1;
} finally {
  await browser?.close();
  server.stop();
  rmSync(scratch, { recursive: true, force: true });
}
