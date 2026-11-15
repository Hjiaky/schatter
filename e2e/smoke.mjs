// End-to-end smoke test: a real server, real browsers.
//
// Two people claim a server, invite, chat and talk; a third joins the voice
// channel. Passes only if signed messages arrive verified and audio actually
// flows between browsers.
//
//   node e2e/smoke.mjs                 run the test
//   node e2e/smoke.mjs --shots DIR     also save screenshots to DIR
//   node e2e/smoke.mjs --scheme dark   colour scheme for the screenshots
//
// Needs Playwright with Chromium, and a built server (cargo build) with the
// client built (pnpm --dir client build). SCHATTER_BIN picks the binary;
// by default the release build is used if there is one, else the debug build.

import { spawn } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const { chromium } = createRequire(import.meta.url)('playwright');

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const binary =
  process.env.SCHATTER_BIN ??
  ['release', 'debug'].map((profile) => join(root, 'target', profile, 'schatter')).find(existsSync);
if (!binary) throw new Error('No server binary found. Run `cargo build` first.');

const shotsAt = process.argv.indexOf('--shots');
const shots = shotsAt > 0 ? resolve(process.argv[shotsAt + 1]) : null;
if (shots) mkdirSync(shots, { recursive: true });
const schemeAt = process.argv.indexOf('--scheme');
const colorScheme = schemeAt > 0 ? process.argv[schemeAt + 1] : 'light';

const port = 20000 + Math.floor(Math.random() * 20000);
const dataDir = mkdtempSync(join(tmpdir(), 'schatter-e2e-'));
const server = spawn(
  binary,
  ['--listen', `127.0.0.1:${port}`, '--data-dir', dataDir, '--name', 'Still Water'],
  { stdio: ['ignore', 'pipe', 'pipe'], env: { ...process.env, NO_COLOR: '1' } },
);
let serverLog = '';
server.stdout.on('data', (d) => (serverLog += d));
server.stderr.on('data', (d) => (serverLog += d));

let browser;
const steps = [];
const step = (name) => {
  steps.push(name);
  console.log(`  ✓ ${name}`);
};

async function waitFor(what, fn, timeout = 15000) {
  const start = Date.now();
  for (;;) {
    const value = await fn();
    if (value) return value;
    if (Date.now() - start > timeout) throw new Error(`Timed out waiting for ${what}`);
    await new Promise((r) => setTimeout(r, 100));
  }
}

async function person(name, url, viewport = { width: 1280, height: 800 }) {
  const context = await browser.newContext({
    viewport,
    colorScheme,
    deviceScaleFactor: shots ? 2 : 1,
  });
  const page = await context.newPage();
  page.on('pageerror', (e) => {
    throw new Error(`[${name}] page error: ${e.message}`);
  });
  await page.goto(url);
  await page.getByTestId('name-input').fill(name);
  await page.getByTestId('name-submit').click();
  await page.getByTestId('composer').waitFor();
  return page;
}

async function say(page, text) {
  await page.getByTestId('composer').fill(text);
  await page.getByTestId('composer').press('Enter');
}

const messageRow = (page, text) =>
  page.locator('[data-testid="message"]', { hasText: text }).first();

async function shot(page, name) {
  if (shots) await page.screenshot({ path: join(shots, `${name}.png`) });
}

try {
  const claimLink = await waitFor(
    'the claim link',
    () => serverLog.match(/https?:\/\/\S+#claim=\S+/)?.[0],
  );
  browser = await chromium.launch({
    args: ['--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream'],
  });

  // --- claiming and inviting -------------------------------------------
  const olivia = await person('Olivia', claimLink);
  step('first visitor claims the server with the link from the log');

  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-invite').click();
  const inviteLink = await waitFor('an invite link', async () => {
    const value = await olivia.getByTestId('invite-link').inputValue();
    return value.includes('#invite=') ? value : null;
  });
  await olivia.keyboard.press('Escape');
  step('owner creates an invite link');

  const stranger = await browser.newContext({ colorScheme, deviceScaleFactor: shots ? 2 : 1 });
  const strangerPage = await stranger.newPage();
  await strangerPage.goto(`http://127.0.0.1:${port}/`);
  await strangerPage.getByTestId('name-input').fill('Nobody');
  await strangerPage.getByTestId('name-submit').click();
  await strangerPage.getByTestId('invite-input').waitFor();
  await shot(strangerPage, 'invite-required');
  await stranger.close();
  step('a stranger without an invite is asked for one');

  const gus = await person('Gus', inviteLink);
  step('a guest joins through the invite link');

  // --- text --------------------------------------------------------------
  await say(olivia, 'Morning. The water is calm today.');
  await messageRow(gus, 'The water is calm today').waitFor();
  await say(gus, 'Then let us not disturb it.');
  await messageRow(olivia, 'let us not disturb it').waitFor();
  for (const page of [olivia, gus]) {
    await waitFor('verified signatures', async () => {
      const states = await page
        .locator('[data-testid="message"]')
        .evaluateAll((rows) => rows.map((r) => r.dataset.verified));
      return states.length === 2 && states.every((s) => s === 'true');
    });
  }
  step('messages arrive on both sides with verified signatures');

  // --- voice -------------------------------------------------------------
  const userId = (page) => page.evaluate(() => window.__schatter.identity.pub);
  const [oliviaId, gusId] = [await userId(olivia), await userId(gus)];
  const connected = (page) =>
    page.locator('[data-testid="voice-panel"][data-status="connected"]').waitFor();
  const hears = (page, id) =>
    page.locator(`[data-testid="voice-user-${id}"][data-speaking="true"]`).waitFor();

  await olivia.getByTestId('channel-Lounge').click();
  await connected(olivia);
  await gus.getByTestId('channel-Lounge').click();
  await connected(gus);
  await hears(olivia, gusId);
  await hears(gus, oliviaId);
  step('two people in a voice channel hear each other');

  const mei = await person('Mei', inviteLink);
  const meiId = await userId(mei);
  await mei.getByTestId('channel-Lounge').click();
  await connected(mei);
  await hears(mei, oliviaId);
  await hears(mei, gusId);
  await hears(olivia, meiId);
  step('a third person joins mid-call and audio flows all ways');

  await say(mei, 'Arrived. Nothing to add.');
  await messageRow(olivia, 'Nothing to add').waitFor();
  await olivia.waitForTimeout(400);
  await shot(olivia, 'main');
  await shot(mei, 'main-member');

  await gus.getByTestId('voice-mute').click();
  await olivia
    .locator(`[data-testid="voice-user-${gusId}"][data-speaking="false"]`)
    .waitFor();
  step('muting stops the audio for everyone else');

  await mei.getByTestId('voice-leave').click();
  await olivia.getByTestId(`voice-user-${meiId}`).waitFor({ state: 'detached' });
  await hears(gus, oliviaId);
  step('leaving removes the person; the call continues');

  if (shots) {
    const phone = await browser.newContext({
      viewport: { width: 390, height: 780 },
      deviceScaleFactor: 2,
      colorScheme: 'light',
    });
    const page = await phone.newPage();
    await page.goto(inviteLink);
    await shot(page, 'welcome-phone-light');
    await page.getByTestId('name-input').fill('Lin');
    await page.getByTestId('name-submit').click();
    await page.getByTestId('composer').waitFor();
    await messageRow(page, 'Nothing to add').waitFor();
    await shot(page, 'main-phone-light');
    await phone.close();
  }

  console.log(`\nAll ${steps.length} steps passed.`);
} catch (error) {
  console.error(`\nFAILED after "${steps.at(-1) ?? 'start'}":\n${error.stack ?? error}`);
  console.error(`\n--- server log ---\n${serverLog}`);
  process.exitCode = 1;
} finally {
  await browser?.close();
  server.kill();
  rmSync(dataDir, { recursive: true, force: true });
}
