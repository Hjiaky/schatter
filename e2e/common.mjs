// What the browser tests share: a real server, the sounds the browsers take for their
// microphones, and the few things every step does (e2e/smoke.mjs, e2e/older.mjs).

import { spawn } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { wav } from '../client/scripts/sounds.mjs';

export const { chromium } = createRequire(import.meta.url)('playwright');

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const binary =
  process.env.SCHATTER_BIN ??
  ['release', 'debug'].map((profile) => join(root, 'target', profile, 'schatter')).find(existsSync);
if (!binary) throw new Error('No server binary found. Run `cargo build` first.');

// The app puts a handle on itself (`window.__schatter`) only on a page that asks for it before
// it loads. The pages a test reads state from ask; the others show that nobody else gets one.
export const askForHandle = (context) =>
  context.addInitScript(() => {
    window.__schatterTest = true;
  });

// A server of its own on a port of its own, with a new and empty data directory. `log` is what
// it has written so far; `stop` ends it and removes what it kept.
export function startServer(args) {
  const port = 20000 + Math.floor(Math.random() * 20000);
  const dataDir = mkdtempSync(join(tmpdir(), 'schatter-e2e-'));
  const server = spawn(
    binary,
    ['--listen', `127.0.0.1:${port}`, '--data-dir', dataDir, ...args],
    { stdio: ['ignore', 'pipe', 'pipe'], env: { ...process.env, NO_COLOR: '1' } },
  );
  let serverLog = '';
  server.stdout.on('data', (d) => (serverLog += d));
  server.stderr.on('data', (d) => (serverLog += d));
  return {
    port,
    get log() {
      return serverLog;
    },
    stop() {
      server.kill();
      rmSync(dataDir, { recursive: true, force: true });
    },
  };
}

// What the browsers hear as their microphone. Chromium's own stand-in is a
// beep, and the voice gate rightly takes a beep for noise; so a browser gets
// a sound made for it, as the arguments it has to be started with.
export const soundDir = mkdtempSync(join(tmpdir(), 'schatter-e2e-sound-'));
export const microphone = (name, samples) => {
  const file = join(soundDir, name);
  writeFileSync(file, wav(samples));
  return ['--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream', `--use-file-for-fake-audio-capture=${file}`];
};

export const steps = [];
export const step = (name) => {
  steps.push(name);
  console.log(`  ✓ ${name}`);
};

export async function waitFor(what, fn, timeout = 15000) {
  const start = Date.now();
  for (;;) {
    const value = await fn();
    if (value) return value;
    if (Date.now() - start > timeout) throw new Error(`Timed out waiting for ${what}`);
    await new Promise((r) => setTimeout(r, 100));
  }
}

// Someone new in a browser context of their own: opens `url`, gives a name and is in.
export async function enter(context, name, url) {
  // Headless browsers have no screen to capture; stand in a moving picture
  // with sound for it.
  await context.addInitScript(fakeScreenCapture);
  await askForHandle(context);
  const page = await context.newPage();
  // What the page sends the server, to tell what it asks for and when.
  page.sent = [];
  page.on('websocket', (ws) => ws.on('framesent', (f) => page.sent.push(String(f.payload))));
  page.on('pageerror', (e) => {
    throw new Error(`[${name}] page error: ${e.message}`);
  });
  await page.goto(url);
  await page.getByTestId('name-input').fill(name);
  await page.getByTestId('name-submit').click();
  await page.getByTestId('composer').waitFor();
  return page;
}

function fakeScreenCapture() {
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
      g.fillText('a shared screen', 500, 600);
    }, 33);
    const stream = canvas.captureStream(30);
    // The sound is on the left only, to tell whether both channels arrive.
    const audio = new AudioContext();
    const tone = audio.createOscillator();
    const left = audio.createChannelMerger(2);
    const out = audio.createMediaStreamDestination();
    out.channelCount = 2;
    tone.connect(left, 0, 0);
    left.connect(out);
    tone.start();
    stream.addTrack(out.stream.getAudioTracks()[0]);
    return stream;
  };
}

export async function say(page, text) {
  await page.getByTestId('composer').fill(text);
  await page.getByTestId('composer').press('Enter');
}

export const messageRow = (page, text) =>
  page.locator('[data-testid="message"]', { hasText: text }).first();

export const connected = (page) =>
  page.locator('[data-testid="voice-panel"][data-status="connected"]').waitFor();
export const hears = (page, id) =>
  page.locator(`[data-testid="voice-user-${id}"][data-speaking="true"]`).waitFor();
