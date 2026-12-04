// The pictures of the README (docs/readme): a small server with a few people in it, driven in a
// real browser against a real server, so that nothing in them is drawn by hand.
//
//   node e2e/showcase.mjs [DIR]     save the pictures to DIR (docs/readme if none is given)
//
// Needs `pnpm --dir client build` and `cargo build`, like the other scripts here. Not a check:
// it fails only where it cannot take a picture.
import { mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { sentence } from '../client/scripts/sounds.mjs';
import { chromium, connected, enter, messageRow, microphone, say, startServer, waitFor } from './common.mjs';

const root = join(import.meta.dirname, '..');
const out = resolve(process.argv[2] ?? join(root, 'docs/readme'));
mkdirSync(out, { recursive: true });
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

// What the shared screen shows: a tide table, drawn so that it moves a little.
const tideScreen = () => {
  navigator.mediaDevices.getDisplayMedia = async () => {
    const canvas = document.createElement('canvas');
    canvas.width = 1280;
    canvas.height = 720;
    const g = canvas.getContext('2d');
    let t = 0;
    const draw = () => {
      t++;
      g.fillStyle = '#1f2421';
      g.fillRect(0, 0, 1280, 720);
      g.fillStyle = '#e7e2d7';
      g.font = '500 44px system-ui, sans-serif';
      g.fillText('Tides, Friday', 80, 110);
      g.font = '28px system-ui, sans-serif';
      g.fillStyle = '#9aa39a';
      g.fillText('High water 06:42 and 19:05. We leave on the morning one.', 80, 160);
      g.strokeStyle = '#3a423d';
      g.lineWidth = 1;
      for (let i = 0; i < 5; i++) {
        g.beginPath();
        g.moveTo(80, 250 + i * 80);
        g.lineTo(1200, 250 + i * 80);
        g.stroke();
      }
      g.strokeStyle = '#a3b88f';
      g.lineWidth = 6;
      g.beginPath();
      for (let x = 0; x <= 1120; x += 8) {
        const y = 410 + 140 * Math.sin(x / 178 - 1.2);
        if (x === 0) g.moveTo(80 + x, y);
        else g.lineTo(80 + x, y);
      }
      g.stroke();
      const x = 300 + ((t * 2) % 620);
      g.fillStyle = '#e7e2d7';
      g.beginPath();
      g.arc(80 + x, 410 + 140 * Math.sin(x / 178 - 1.2), 13, 0, 7);
      g.fill();
      g.fillStyle = '#9aa39a';
      g.font = '26px system-ui, sans-serif';
      ['00:00', '06:00', '12:00', '18:00', '24:00'].forEach((label, i) => g.fillText(label, 80 + i * 265, 660));
    };
    draw();
    setInterval(draw, 33);
    return canvas.captureStream(30);
  };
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

  const olivia = await person('Olivia', claimLink);
  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-invite').click();
  await olivia.getByTestId('invite-create').click();
  const invite = await waitFor('an invite link', async () => {
    const value = await olivia.getByTestId('invite-link').inputValue();
    return value.includes('#invite=') ? value : null;
  });
  await olivia.keyboard.press('Escape');

  const mei = await person('Mei', invite);
  const jonas = await person('Jonas', invite);
  const meiId = await mei.evaluate(() => window.__schatter.identity.pub);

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

  // Mei shares the tide table; Olivia watches.
  await olivia.getByTestId('channel-Lounge').click();
  await mei.evaluate(tideScreen);
  await mei.getByTestId('screen-share').click();
  await mei.getByTestId('screen-share-detail').click();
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
  await around(olivia, olivia.getByTestId(`screen-tile-${meiId}`), 'share');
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
