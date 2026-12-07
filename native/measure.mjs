// The browsers of `measure.sh`: the web client in Chromium, measured as a stand-in for the
// desktop app, and a second Chromium whose page shares a screen into the call that both
// clients watch. `tests/measure.rs` starts this, writes one command a line and reads one
// answer a line (`ok ...` or `failed ...`); it measures the processes itself, and tells the
// two browsers apart by the switch each is started with (`--schatter-measure=web`,
// `--schatter-measure=sharer`).
//
// Needs a display (the browsers have windows, as the desktop app has), Playwright with
// Chromium (`pnpm --dir ../e2e install`) and a server that carries the built web client.

import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const { chromium } = createRequire(join(here, '../e2e/'))('playwright');

const media = ['--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream'];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** The web client under test: a profile that lasts between starts, as the desktop app's. */
let web = null;
/** The one who shares a screen. */
let sharer = null;

async function openWeb(profile, url) {
  const began = Date.now();
  const context = await chromium.launchPersistentContext(profile, {
    headless: false,
    viewport: { width: 1400, height: 860 },
    args: [...media, '--schatter-measure=web', '--window-size=1400,860'],
  });
  await context.addInitScript(fakeScreen);
  const page = context.pages()[0] ?? (await context.newPage());
  await page.goto(url);
  return { context, page, began };
}

// A browser on a virtual display has no screen to hand over: a moving picture stands in.
function fakeScreen() {
  navigator.mediaDevices.getDisplayMedia = async () => {
    const canvas = document.createElement('canvas');
    canvas.width = 1280;
    canvas.height = 720;
    const g = canvas.getContext('2d');
    let frame = 0;
    setInterval(() => {
      frame++;
      g.fillStyle = '#2b3a36';
      g.fillRect(0, 0, 1280, 720);
      g.fillStyle = '#d9d2bf';
      g.beginPath();
      g.arc(640 + 260 * Math.cos(frame / 40), 330 + 90 * Math.sin(frame / 40), 70, 0, 7);
      g.fill();
      g.font = '40px system-ui, sans-serif';
      g.fillText('a shared screen ' + frame, 440, 600);
    }, 33);
    return canvas.captureStream(30);
  };
}

async function named(page, name) {
  const field = page.getByTestId('name-input');
  const composer = page.getByTestId('composer');
  await field.or(composer).first().waitFor({ timeout: 30000 });
  if (await field.isVisible()) {
    await field.fill(name);
    await page.getByTestId('name-submit').click();
  }
  await composer.waitFor({ timeout: 30000 });
}

// A click as Playwright makes it waits for the page to stand still, which a page that is
// still drawing an hour's messages does not do in time: then the element is clicked as it is.
async function press(page, id) {
  const target = page.getByTestId(id);
  await target.waitFor({ timeout: 30000 });
  await target.click({ timeout: 5000 }).catch(() => target.evaluate((el) => el.click()));
}

async function joinVoice(page, channel) {
  await press(page, `channel-${channel}`);
  await press(page, 'stage-join');
  await page.locator('[data-testid="voice-panel"][data-status="connected"]').waitFor({ timeout: 30000 });
}

const rows = (page) => page.locator('[data-testid="message"]').count();

const commands = {
  // The web client becomes a member, and is closed again: what the measured start finds.
  async 'web-join'(profile, invite) {
    const { context, page } = await openWeb(profile, invite);
    await named(page, 'Mo');
    await sleep(1000);
    await context.close();
    return '';
  },
  // The measured start: from nothing to a window with messages in it.
  // Five times, and the one in the middle counts; the last one stays open.
  async 'web-start'(profile, url) {
    const took = [];
    for (let n = 0; n < 5; n++) {
      if (web) {
        await sleep(1000);
        await web.context.close();
        await sleep(500);
      }
      web = await openWeb(profile, url);
      await named(web.page, 'Mo');
      await web.page.locator('[data-testid="message"]').first().waitFor({ timeout: 30000 });
      took.push(Date.now() - web.began);
    }
    return String(took.sort((a, b) => a - b)[2]);
  },
  async 'web-channel'(name) {
    await web.page.getByTestId(`channel-${name}`).click();
    await web.page.getByTestId('channel-title').filter({ hasText: name }).waitFor();
    await web.page.locator('[data-testid="message"]').first().waitFor({ timeout: 30000 });
    return String(await rows(web.page));
  },
  // The whole history, a page at a time, as someone scrolling up gets it. Says how many
  // messages are in the page then.
  async 'web-top'() {
    let had = 0;
    for (let same = 0; same < 15; ) {
      await web.page.locator('.messages').evaluate((el) => (el.scrollTop = 0));
      await sleep(100);
      const now = await rows(web.page);
      same = now === had ? same + 1 : 0;
      had = now;
    }
    return String(had);
  },
  async 'web-rows'() {
    return String(await rows(web.page));
  },
  async 'web-voice'(channel) {
    await web.page.bringToFront();
    await joinVoice(web.page, channel);
    return '';
  },
  async 'web-watch'() {
    const watch = web.page.locator('[data-testid^="screen-watch-"]').first();
    await watch.waitFor({ timeout: 20000 });
    await watch.click();
    await web.page.locator('video').first().waitFor({ timeout: 20000 });
    // The measured window is the one in front.
    await web.page.bringToFront();
    return '';
  },
  async 'web-share'() {
    await web.page.getByTestId('screen-share').click();
    await web.page.getByTestId('screen-share-motion').click();
    await sleep(2000);
    return '';
  },
  async 'web-leave'() {
    await web.page.getByTestId('voice-leave').click();
    return '';
  },
  async 'web-close'() {
    await web?.context.close();
    web = null;
    return '';
  },
  // The one who shares: joins the server and the call.
  async 'sharer-join'(invite, channel) {
    const browser = await chromium.launch({ headless: false, args: [...media, '--schatter-measure=sharer'] });
    const context = await browser.newContext();
    await context.addInitScript(fakeScreen);
    const page = await context.newPage();
    sharer = { browser, page };
    await page.goto(invite);
    await named(page, 'Gus');
    await joinVoice(page, channel);
    return '';
  },
  async 'sharer-share'() {
    await sharer.page.getByTestId('screen-share').click();
    await sharer.page.getByTestId('screen-share-motion').click();
    return '';
  },
  async 'sharer-stop'() {
    await sharer.page.getByTestId('screen-share').click();
    return '';
  },
  async 'sharer-close'() {
    await sharer?.browser.close();
    sharer = null;
    return '';
  },
};

for await (const line of createInterface({ input: process.stdin })) {
  const [name, ...args] = line.trim().split(' ');
  if (name === 'quit') break;
  try {
    if (!commands[name]) throw new Error(`no such command: ${name}`);
    console.log(`ok ${await commands[name](...args)}`);
  } catch (e) {
    // What lies over the place a click was meant for, if anything does.
    if (web?.page && args[0]) {
      const over = await web.page
        .evaluate((id) => {
          const el = document.querySelector(`[data-testid="channel-${id}"]`);
          if (!el) return 'no such channel in the page';
          const r = el.getBoundingClientRect();
          const top = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
          return `at ${Math.round(r.x)},${Math.round(r.y)} ${Math.round(r.width)}x${Math.round(r.height)}, on top: ${top?.tagName}.${top?.className} ${top?.dataset?.testid ?? ''}`;
        }, args[0])
        .catch((e) => `page does not answer: ${String(e.message).split('\n')[0]}`);
      console.error(`  ${name}: ${over}`);
    }
    // With what the pages show, to tell why.
    const shows = async (page) =>
      page ? ` [${await page.evaluate(() => document.body.innerText.slice(0, 120).replace(/\s+/g, ' ')).catch(() => 'no page')}]` : '';
    // And a picture of the page, where MEASURE_SHOTS names a directory for one.
    if (process.env.MEASURE_SHOTS && web?.page) {
      await web.page.screenshot({ path: join(process.env.MEASURE_SHOTS, `failed-${name}.png`) }).catch(() => {});
    }
    console.log(`failed ${String(e.message).split('\n')[0]}${await shows(web?.page)}${await shows(sharer?.page)}`);
  }
}
await web?.context.close().catch(() => {});
await sharer?.browser.close().catch(() => {});
process.exit(0);
