// The native client and the web client in one voice channel: a real server,
// a real browser (Olivia, who owns the server) and the real program in a
// window (Mo, invited). Passes only if text, sound and screens really get
// from each to the other.
//
//   ./interop.sh [DIR]                 the way to run it: it builds what is
//                                      needed and provides the display
//   node native/interop.mjs [--shots DIR] [--keep-logs DIR]
//
// Needs a display with a window manager (GPUI draws only once its window is
// shown), xdotool, ImageMagick's `import` for the screenshots, Playwright
// with Chromium, the server built with the client in it and the program
// built (`cargo build` here and at the root).
//
// Every check ends as passed, FAILED or skipped; skipped is for what cannot
// be tested for a reason outside the code (a browser without H.264), and the
// reason is printed. The exit code is 1 if anything failed.
//
// A second browser (Pia) is told to refuse H.264 (`refuseH264`): it watches
// the program's share, which then goes on in VP8 for everyone (5c).

import { spawn, spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { sentence, wav } from '../client/scripts/sounds.mjs';

const { chromium } = createRequire(import.meta.url)('playwright');

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..');
const pick = (dir, name) => ['release', 'debug'].map((p) => join(dir, 'target', p, name)).find(existsSync);
const serverBin = process.env.SCHATTER_BIN ?? pick(root, 'schatter');
const nativeBin = process.env.SCHATTER_NATIVE_BIN ?? pick(here, 'schatter-native');
if (!serverBin) throw new Error('No server binary found. Run `cargo build -p schatter-server` at the root first.');
if (!nativeBin) throw new Error('No schatter-native found. Run `cargo build` in native/ first.');
if (!process.env.DISPLAY) throw new Error('No display. Run ./interop.sh, which provides one.');

const arg = (name) => {
  const at = process.argv.indexOf(name);
  return at > 0 ? resolve(process.argv[at + 1]) : null;
};
const shots = arg('--shots');
if (shots) mkdirSync(shots, { recursive: true });

/** INTEROP_SCREEN_SOUND=0: the screen the browser shares has no sound (a window, not a tab). */
const screenSound = process.env.INTEROP_SCREEN_SOUND !== '0';
/** INTEROP_REWATCH=n: how often watching is stopped and started again (3). */
const rewatches = Number(process.env.INTEROP_REWATCH ?? 3);
/** The tone the program has for a microphone (SCHATTER_AUDIO=tone:1000). */
const TONE_HZ = 1000;

// --- the checks ---------------------------------------------------------------

const results = [];
const note = (text) => console.log(`      ${text}`);
function record(state, name, detail) {
  results.push({ state, name, detail });
  const mark = { passed: '  ✓', FAILED: '  ✗ FAILED:', skipped: '  – skipped:' }[state];
  console.log(`${mark} ${name}${detail ? `\n      ${String(detail).replace(/\n/g, '\n      ')}` : ''}`);
}
class Skip extends Error {}
/** The program is no longer there: nothing that waits for it has anything to wait for. */
class Gone extends Error {}
/** One check. What it returns is said with it; a `Skip` thrown is a skip, anything else a failure. */
async function check(name, fn) {
  try {
    record('passed', name, await fn());
    return true;
  } catch (e) {
    if (e instanceof Skip) record('skipped', name, e.message);
    else record('FAILED', name, e.message);
    return false;
  }
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function waitFor(what, fn, timeout = 15000, every = 100) {
  const start = Date.now();
  let last;
  for (;;) {
    try {
      const value = await fn();
      if (value) return value;
    } catch (e) {
      if (e instanceof Gone) throw e;
      last = e;
    }
    if (Date.now() - start > timeout) {
      throw new Error(`timed out after ${timeout / 1000} s waiting for ${what}${last ? ` (${last.message})` : ''}`);
    }
    await sleep(every);
  }
}

// --- the server ---------------------------------------------------------------

const port = 20000 + Math.floor(Math.random() * 20000);
const scratch = mkdtempSync(join(tmpdir(), 'schatter-interop-'));
const server = spawn(
  serverBin,
  ['--listen', `127.0.0.1:${port}`, '--voice-ip', '127.0.0.1', '--data-dir', join(scratch, 'server'), '--name', 'Still Water', '--guest-mode', 'off', '--trial-encrypted-channels'],
  { stdio: ['ignore', 'pipe', 'pipe'], env: { ...process.env, NO_COLOR: '1' } },
);
let serverLog = '';
server.stdout.on('data', (d) => (serverLog += d));
server.stderr.on('data', (d) => (serverLog += d));

// --- the program, and what it prints --------------------------------------------

/** The trace of the program: every line it printed, and ways to wait for more. */
const trace = {
  lines: [],
  /** When each line came. */
  at: [],
  stderr: '',
  child: null,
  exited: null,
  /** A place in the trace: what is printed after now. */
  mark() {
    return this.lines.length;
  },
  since(mark, pattern) {
    return this.lines.slice(mark).filter((l) => pattern.test(l));
  },
  /** The first line after `from` that fits. */
  wait(what, pattern, { from = 0, timeout = 20000 } = {}) {
    return waitFor(`the program to say: ${what}`, () => {
      if (this.exited !== null && !this.lines.slice(from).some((l) => pattern.test(l))) {
        throw new Gone(`the program has ended (${this.exited}) before it said: ${what}`);
      }
      return this.lines.slice(from).find((l) => pattern.test(l));
    }, timeout);
  },
};

function startNative(args) {
  const child = spawn(nativeBin, [...args, '--trace'], {
    stdio: ['ignore', 'pipe', 'pipe'],
    // A steady tone is no voice: the voice gate would send none of it. It is
    // switched off, so that the tone arrives as it was made.
    env: {
      ...process.env,
      SCHATTER_NATIVE_DIR: join(scratch, 'native'),
      SCHATTER_AUDIO: `tone:${TONE_HZ}`,
      SCHATTER_GATE: 'off',
      // A drawn picture for a camera.
      SCHATTER_CAMERA: 'test',
    },
  });
  trace.child = child;
  let rest = '';
  child.stdout.on('data', (d) => {
    const parts = (rest + d).split('\n');
    rest = parts.pop();
    for (const line of parts) {
      if (!line.startsWith('TRACE ')) continue;
      trace.lines.push(line.slice(6));
      trace.at.push(Date.now());
    }
  });
  child.stderr.on('data', (d) => (trace.stderr += d));
  child.on('exit', (code, signal) => (trace.exited = signal ?? `code ${code}`));
}

function xdotool(...args) {
  const done = spawnSync('xdotool', args, { encoding: 'utf8' });
  if (done.status !== 0) throw new Error(`xdotool ${args.join(' ')}: ${done.stderr || done.error}`);
  return done.stdout.trim();
}
const key = (combo) => {
  if (trace.exited !== null) throw new Gone(`the program has ended (${trace.exited})`);
  xdotool('key', combo);
};

function nativeShot(name) {
  if (shots) spawnSync('import', ['-window', 'root', join(shots, `${name}-native.png`)]);
}
async function browserShot(page, name) {
  if (shots) await page.screenshot({ path: join(shots, `${name}-browser.png`) }).catch(() => {});
}

// --- the browser ----------------------------------------------------------------

// A voice for a microphone: the voice gate of the web client takes a beep
// for noise (see e2e/smoke.mjs).
const speech = join(scratch, 'speech.wav');
writeFileSync(speech, wav(sentence(-26, 1, 0.2).samples));

// The screen the browser shares: headless, it has none. A moving ball on a
// dark ground; the ground is what the centre of the picture mostly shows.
const GROUND = [0x2b, 0x3a, 0x36];
const BALL = [0xd9, 0xd2, 0xbf];
/** RGB as Chromium makes it YUV for a screen it shares: BT.709, full range. */
const full709 = ([r, g, b]) => {
  const y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  return [y, 128 + (b - y) / 1.8556, 128 + (r - y) / 1.5748];
};
/** YUV read back as BT.601 in limited range, as a VP8 stream that says nothing is read. */
const limited601 = ([y, u, v]) => {
  const l = ((y - 16) * 255) / 219;
  const [cb, cr] = [((u - 128) * 255) / 224, ((v - 128) * 255) / 224];
  const r = l + 1.402 * cr;
  const b = l + 1.772 * cb;
  return [r, (l - 0.299 * r - 0.114 * b) / 0.587, b].map((c) => Math.max(0, Math.min(255, Math.round(c))));
};
function fakeScreenCapture(withSound) {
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
    if (!withSound) return stream;
    // The screen has a sound too, as a shared tab has: a tone of 440 Hz.
    const audio = new AudioContext();
    const tone = audio.createOscillator();
    const out = audio.createMediaStreamDestination();
    tone.connect(out);
    tone.start();
    stream.addTrack(out.stream.getAudioTracks()[0]);
    return stream;
  };
}

/**
 * A browser that cannot show H.264, as some builds of Chromium and Firefox
 * without their plugin are: H.264 is left out of what it says it can
 * encode and decode, and of every offer and answer it makes (by codec
 * preferences, the way a page may), so that the server sees a viewer
 * without it.
 */
function refuseH264() {
  const notH264 = (c) => !/h264/i.test(c.mimeType);
  for (const C of [RTCRtpSender, RTCRtpReceiver]) {
    const get = C.getCapabilities.bind(C);
    C.getCapabilities = (kind) => {
      const caps = get(kind);
      return caps && { ...caps, codecs: caps.codecs.filter(notH264) };
    };
  }
  const prefer = RTCRtpTransceiver.prototype.setCodecPreferences;
  RTCRtpTransceiver.prototype.setCodecPreferences = function (codecs) {
    return prefer.call(this, codecs.filter(notH264));
  };
  const withoutH264 = (pc) => {
    const video = RTCRtpReceiver.getCapabilities('video').codecs;
    for (const t of pc.getTransceivers()) {
      if (t.receiver.track?.kind !== 'video' || t.currentDirection === 'stopped') continue;
      try {
        prefer.call(t, video);
      } catch {
        /* a transceiver that takes no preferences keeps its own */
      }
    }
  };
  for (const name of ['createOffer', 'createAnswer']) {
    const make = RTCPeerConnection.prototype[name];
    RTCPeerConnection.prototype[name] = function (...args) {
      withoutH264(this);
      return make.apply(this, args);
    };
  }
  window.__refusesH264 = true;
}

/** What the browser hears of `user`: how loud, at which frequency, and how much of it is that frequency. */
const listen = (page, user) =>
  page.evaluate(async (user) => {
    const remote = window.__schatter.voice.remotes.get(user);
    if (!remote) return null;
    const ctx = (window.__ear ??= new AudioContext());
    await ctx.resume();
    if (window.__heard?.stream !== remote.stream) {
      const node = ctx.createAnalyser();
      node.fftSize = 8192;
      node.smoothingTimeConstant = 0;
      ctx.createMediaStreamSource(remote.stream).connect(node);
      window.__heard = { stream: remote.stream, node };
      await new Promise((r) => setTimeout(r, 400));
    }
    const { node } = window.__heard;
    const wave = new Float32Array(node.fftSize);
    node.getFloatTimeDomainData(wave);
    const rms = Math.sqrt(wave.reduce((sum, v) => sum + v * v, 0) / wave.length);
    const db = new Float32Array(node.frequencyBinCount);
    node.getFloatFrequencyData(db);
    const power = Array.from(db, (v) => 10 ** (v / 10));
    let peak = 1;
    for (let i = 1; i < power.length; i++) if (power[i] > power[peak]) peak = i;
    const total = power.reduce((sum, v) => sum + v, 0);
    // The window of the analyser spreads a pure tone over a few bins.
    const near = power.slice(Math.max(0, peak - 4), peak + 5).reduce((sum, v) => sum + v, 0);
    return { rms, hz: (peak * ctx.sampleRate) / node.fftSize, share: total > 0 ? near / total : 0 };
  }, user);

/** What the browser receives of a kind on its voice connection, by stream. */
const inbound = (page, kind) =>
  page.evaluate(async (kind) => {
    const pc = window.__schatter.voice.pc;
    if (!pc) return [];
    const report = await pc.getStats();
    const codecs = new Map();
    const out = [];
    report.forEach((s) => s.type === 'codec' && codecs.set(s.id, s));
    report.forEach((s) => {
      if (s.type !== 'inbound-rtp' || s.kind !== kind) return;
      const codec = codecs.get(s.codecId);
      out.push({
        mid: s.mid,
        track: s.trackIdentifier,
        codec: codec?.mimeType ?? null,
        fmtp: codec?.sdpFmtpLine ?? null,
        packets: s.packetsReceived,
        lost: s.packetsLost,
        framesDecoded: s.framesDecoded,
        keyFramesDecoded: s.keyFramesDecoded,
        framesDropped: s.framesDropped,
        width: s.frameWidth,
        height: s.frameHeight,
        fps: s.framesPerSecond,
        decoder: s.decoderImplementation,
        pli: s.pliCount,
        nack: s.nackCount,
      });
    });
    return out;
  }, kind);

/** What the browser sends as its screen right now. */
const outbound = (page) =>
  page.evaluate(async () => {
    const sender = window.__schatter.voice.screenVideo?.sender;
    if (!sender?.track) return null;
    const report = await sender.getStats();
    const codecs = new Map();
    let out = null;
    report.forEach((s) => s.type === 'codec' && codecs.set(s.id, s));
    report.forEach((s) => {
      if (s.type === 'outbound-rtp' && s.kind === 'video') out = s;
    });
    if (!out) return null;
    const codec = codecs.get(out.codecId);
    return {
      codec: codec?.mimeType ?? null,
      fmtp: codec?.sdpFmtpLine ?? null,
      frames: out.framesEncoded,
      keyFrames: out.keyFramesEncoded,
      width: out.frameWidth,
      height: out.frameHeight,
      encoder: out.encoderImplementation,
      pli: out.pliCount,
    };
  });

let browser;
let failedHard = null;
/** How the program ended, if it did before it was told to. */
let diedAt = null;
const browserErrors = [];
const received = [];
const sent = [];

try {
  const claimLink = await waitFor('the claim link of the server', () => serverLog.match(/https?:\/\/\S+#claim=\S+/)?.[0]);
  browser = await chromium.launch({
    args: ['--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream', `--use-file-for-fake-audio-capture=${speech}`],
  });
  console.log(`Chromium ${browser.version()}, server on port ${port}\n`);

  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  await context.addInitScript(fakeScreenCapture, screenSound);
  // The web client puts a handle on itself (`window.__schatter`) only on a
  // page that asks for it before it loads; this test reads its voice state.
  await context.addInitScript(() => {
    window.__schatterTest = true;
  });
  const olivia = await context.newPage();
  olivia.on('websocket', (ws) => {
    ws.on('framereceived', (f) => received.push(String(f.payload)));
    ws.on('framesent', (f) => sent.push(String(f.payload)));
  });
  olivia.on('pageerror', (e) => browserErrors.push(`page error: ${e.message}`));
  olivia.on('console', (m) => {
    if (m.type() === 'error') browserErrors.push(`console: ${m.text()}`);
  });
  const got = (type) => received.filter((f) => f.includes(`"t":"${type}"`));

  // --- both arrive -----------------------------------------------------------
  await olivia.goto(claimLink);
  await olivia.getByTestId('name-input').fill('Olivia');
  await olivia.getByTestId('name-submit').click();
  await olivia.getByTestId('composer').waitFor();
  const oliviaId = await olivia.evaluate(() => window.__schatter.identity.pub);
  const olivia8 = oliviaId.slice(0, 8);

  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-invite').click();
  // The dialog makes a link only when asked to (a server from before that
  // made one at once; then there is no button).
  const create = olivia.getByTestId('invite-create');
  if (await create.isVisible().catch(() => false)) await create.click();
  const inviteLink = await waitFor('an invite link', async () => {
    const value = await olivia.getByTestId('invite-link').inputValue();
    return value.includes('#invite=') ? value : null;
  });
  await olivia.keyboard.press('Escape');
  const invite = inviteLink.split('#invite=')[1];

  startNative(['--address', `http://127.0.0.1:${port}`, '--invite', invite, '--name', 'Mo']);
  const moId = (await trace.wait('who it is', /^identity [0-9a-f]{64}$/)).split(' ')[1];
  const mo8 = moId.slice(0, 8);
  await trace.wait('that it is online', /^online Still Water$/, { timeout: 30000 });
  await trace.wait('that it has the server', /^ready members=2 channels=\d+$/);
  // Keys go to the window that has the focus: wait until the program's is there and has it.
  await waitFor('the window of the program', () => xdotool('search', '--name', '^Schatter$'), 20000, 300);
  await waitFor('the window of the program to have the focus', () => /Schatter/.test(xdotool('getactivewindow', 'getwindowname')), 10000, 300);
  await sleep(500);
  // Someone who joined with an invite is a guest: guests sit folded at the
  // bottom of the member list (Members.svelte), opened with a click.
  const guests = olivia.getByTestId('members-guests');
  await guests.waitFor();
  if ((await guests.getAttribute('aria-expanded')) !== 'true') await guests.click();
  const member = olivia.getByTestId(`member-${moId}`);
  await member.waitFor();
  record('passed', 'a browser claims the server; the program joins with an invite made in the browser', `Olivia ${olivia8}…, Mo ${mo8}…`);

  // --- 1. text ---------------------------------------------------------------
  await check('1a. text, browser → program: arrives signed', async () => {
    const from = trace.mark();
    await olivia.getByTestId('composer').fill('Morning from the browser.');
    await olivia.getByTestId('composer').press('Enter');
    return await trace.wait('the message of Olivia', /^message general Olivia signed Morning from the browser\.$/, { from });
  });
  await check('1b. text, program → browser: arrives with a signature that verifies', async () => {
    const from = trace.mark();
    xdotool('type', '--delay', '20', 'hello from the window');
    key('Return');
    const row = olivia.locator('[data-testid="message"]', { hasText: 'hello from the window' }).first();
    await row.waitFor({ timeout: 15000 });
    await waitFor('the signature to verify in the browser', async () => (await row.getAttribute('data-verified')) === 'true');
    const own = await trace.wait('its own message back', /^message general Mo (signed|UNSIGNED) hello from the window$/, { from });
    if (!own.includes(' signed ')) throw new Error(own);
    const author = (await row.locator('.author').first().innerText()).trim();
    if (author !== 'Mo' || (await row.getAttribute('data-author')) !== moId) throw new Error(`the browser shows it as written by "${author}"`);
    return `the browser shows it under "${author}", data-verified=true; the program: ${own}`;
  });
  nativeShot('1-text');
  await browserShot(olivia, '1-text');

  // --- both in the voice channel ------------------------------------------------
  const moRow = olivia.getByTestId(`voice-user-${moId}`);
  const inVoice = await check('both join the voice channel', async () => {
    // One click opens what is written there; two join (since 8cea73b).
    await olivia.getByTestId('channel-Lounge').dblclick();
    await olivia.locator('[data-testid="voice-panel"][data-status="connected"]').waitFor({ timeout: 20000 });
    const from = trace.mark();
    key('ctrl+j');
    await trace.wait('voice connected', /^voice connected$/, { from });
    await moRow.waitFor({ timeout: 10000 });
    const shown = (await moRow.locator('span.truncate').innerText()).trim();
    if (shown !== 'Mo') throw new Error(`the browser lists the program in the channel as "${shown}", not "Mo"`);
    if ((await moRow.locator('.state').count()) !== 0) throw new Error('the browser shows Mo muted or deafened right after joining');
    return 'the program says "voice connected"; the browser lists "Mo" in the channel, not muted';
  });
  if (!inVoice) throw new Error('not both in the voice channel: nothing further can be tested');

  // --- 2. browser → program sound -------------------------------------------------
  await check('2. sound, browser → program: the program hears the browser and would play it', async () => {
    const from = trace.mark();
    const levels = (pattern) => trace.since(from, pattern).map((l) => Number(l.split(' ').at(-1)));
    const heardOf = new RegExp(`^heard ${olivia8} `);
    // Speech has pauses: three seconds with sound out of what comes, within twenty.
    await waitFor('three seconds in which the program hears Olivia and plays something', () => {
      return levels(heardOf).filter((v) => v > 0.02).length >= 3 && levels(/^playback /).filter((v) => v > 0.02).length >= 3;
    }, 20000).catch((e) => {
      throw new Error(`${e.message}\nheard: ${levels(heardOf).join(' ') || 'nothing'}\nplayback: ${levels(/^playback /).join(' ') || 'nothing'}`);
    });
    return `heard ${olivia8}: ${levels(heardOf).join(' ')}\nplayback: ${levels(/^playback /).join(' ')}`;
  });

  // --- 3. program → browser sound -------------------------------------------------
  await check(`3. sound, program → browser: a tone of ${TONE_HZ} Hz arrives`, async () => {
    let last = null;
    const tone = await waitFor(`a tone of ${TONE_HZ} Hz from Mo`, async () => {
      last = await listen(olivia, moId);
      return last && last.rms > 0.01 && Math.abs(last.hz - TONE_HZ) < 15 && last.share > 0.9 ? last : null;
    }, 15000, 300).catch((e) => {
      throw new Error(`${e.message}; last heard: ${JSON.stringify(last)}`);
    });
    const audio = (await inbound(olivia, 'audio')).map((a) => `${a.codec} ${a.packets} packets, ${a.lost} lost`);
    const speaking = await moRow.getAttribute('data-speaking');
    return `peak at ${tone.hz.toFixed(1)} Hz with ${(tone.share * 100).toFixed(1)} % of the power, rms ${tone.rms.toFixed(3)}\nreceived: ${audio.join('; ')}\nthe browser marks Mo as speaking: ${speaking}`;
  });
  nativeShot('2-voice');
  await browserShot(olivia, '2-voice');

  await check('3b. muted in the program: the browser shows it and hears nothing; unmuted, the tone is back', async () => {
    key('ctrl+m');
    await moRow.locator('.state[title="Muted"]').waitFor({ timeout: 10000 });
    const quiet = await waitFor('silence from Mo', async () => {
      const heard = await listen(olivia, moId);
      return heard && heard.rms < 0.001 ? heard : null;
    }, 10000, 300);
    await browserShot(olivia, '3-muted');
    nativeShot('3-muted');
    key('ctrl+m');
    await moRow.locator('.state').waitFor({ state: 'detached', timeout: 10000 });
    const back = await waitFor('the tone again', async () => {
      const heard = await listen(olivia, moId);
      return heard && heard.rms > 0.01 && Math.abs(heard.hz - TONE_HZ) < 15 ? heard : null;
    }, 10000, 300);
    return `muted: rms ${quiet.rms.toFixed(5)}; unmuted: rms ${back.rms.toFixed(3)} at ${back.hz.toFixed(1)} Hz`;
  });

  // --- what this browser can do with H.264 ------------------------------------------
  const caps = await olivia.evaluate(() => {
    const h264 = (list) => (list?.codecs ?? []).filter((c) => c.mimeType.toLowerCase() === 'video/h264').map((c) => c.sdpFmtpLine ?? '');
    return { send: h264(RTCRtpSender.getCapabilities('video')), receive: h264(RTCRtpReceiver.getCapabilities('video')) };
  });
  note(`this Chromium encodes H.264 in ${caps.send.length} forms and decodes it in ${caps.receive.length}`);
  for (const line of caps.send) note(`  encodes: ${line}`);
  // The program takes the constrained baseline, packetization mode 1.
  const baseline = (lines) => lines.some((l) => /profile-level-id=42[ec]0/i.test(l) && /packetization-mode=1/.test(l));

  // --- 4. the browser shares, the program watches --------------------------------------
  const shareOn = await check('4a. the browser shares a screen; the program is told', async () => {
    const from = trace.mark();
    await olivia.getByTestId('screen-share').click();
    await olivia.getByTestId('screen-share-detail').click();
    await olivia.locator('[data-testid="screen-share"][aria-pressed="true"]').waitFor({ timeout: 10000 });
    await trace.wait('that Olivia shares', /^voicestate Olivia in=true screen=true viewers=0 title=None$/, { from });
    const first = await waitFor('the share to be sent', async () => {
      const out = await outbound(olivia);
      return out?.codec ? out : null;
    }, 15000, 300);
    return `sent at first as ${first.codec} ${first.fmtp ?? ''}`.trim();
  });
  if (shareOn) {
    const codecRounds = got('screen_codecs').length;
    const starts = sent.filter((f) => f.includes('"t":"screen_start"')).length;
    const from = trace.mark();
    const startedWatching = Date.now();
    key('ctrl+shift+w');
    const watched = await check('4b. the program asks to watch; everyone is told that Mo watches', async () => {
      await trace.wait('that Mo watches', /^voicestate Olivia in=true screen=true viewers=1 title=None$/, { from });
      const badge = olivia.getByTestId(`viewers-${oliviaId}`);
      await badge.waitFor({ timeout: 10000 });
      const label = await badge.getAttribute('aria-label');
      if (label !== 'Watching: Mo') throw new Error(`the browser says "${label}"`);
      return `the browser says "${label}"`;
    });
    let centres = [];
    await check('4c. the program shows the screen of the browser', async () => {
      if (!watched) throw new Error('the watch was never announced');
      const rounds = () => got('screen_codecs').slice(codecRounds);
      const said = async () => {
        const out = await outbound(olivia);
        const round = rounds().at(-1);
        const again = sent.filter((f) => f.includes('"t":"screen_start"')).length - starts;
        return `the browser sends ${out ? `${out.codec} ${out.fmtp ?? ''} (${out.encoder}), ${out.frames} frames, ${out.keyFrames} whole, asked for a whole one ${out.pli} time(s)` : 'nothing'}\nscreen_codecs from the server: ${round ?? 'none'}; the browser started its share again ${again} time(s)`;
      };
      // The program takes H.264 (constrained baseline) and VP8: the browser
      // shares in what it picked, and is not told to change it.
      const lines = () => trace.since(from, new RegExp(`^screen ${olivia8} \\d+x\\d+ pictures=\\d+ centre=#[0-9a-f]{6}$`));
      const parse = (l) => {
        const [, size, pictures, centre] = l.match(/ (\d+x\d+) pictures=(\d+) centre=#([0-9a-f]{6})$/);
        return { size, pictures: Number(pictures), centre: centre.match(/../g).map((h) => parseInt(h, 16)) };
      };
      await waitFor('pictures of the screen, more of them every second', () => {
        const seen = lines().map(parse);
        return seen.length >= 4 && seen.at(-1).pictures > seen.at(-4).pictures + 6;
      }, 30000).catch(async (e) => {
        nativeShot('4-browser-shares');
        await browserShot(olivia, '4-browser-shares');
        const notices = trace.since(from, /^(notice|error) /);
        throw new Error(`${e.message}\nthe program: ${lines().slice(-3).join(' | ') || 'no picture'}${notices.length ? `; it said: ${notices.join(' | ')}` : ''}\n${await said()}`);
      });
      nativeShot('4-browser-shares');
      await browserShot(olivia, '4-browser-shares');
      const seen = lines().map(parse);
      const last = seen.at(-1);
      centres = seen.map((s) => s.centre);
      if (last.size !== '1280x720') throw new Error(`the picture is ${last.size}, the screen shared is 1280x720`);
      // The centre shows the ground, or the ball when it passes. Roughly: the exact colour is 4e's.
      const close = (a, b) => a.every((v, i) => Math.abs(v - b[i]) <= 24);
      const off = seen.filter((s) => !close(s.centre, GROUND) && !close(s.centre, BALL));
      if (off.length > seen.length / 4) throw new Error(`the centre of the picture is neither ground nor ball: ${lines().slice(-4).join(' | ')}`);
      const out = await outbound(olivia);
      if (!/h264|vp8/i.test(out?.codec ?? '')) throw new Error(`pictures arrive, and the browser says it sends ${out?.codec}`);
      if (/vp8/i.test(out.codec) && rounds().length) throw new Error(`the browser sends VP8, and the server still told it to change: ${rounds().at(-1)}`);
      const firstAt = trace.at[trace.lines.indexOf(lines()[0], from)] - startedWatching;
      const rate = (last.pictures - seen[0].pictures) / (seen.length - 1);
      note(`the program shows about ${rate.toFixed(1)} pictures a second`);
      return `${lines().at(-1)}\n${seen.length} lines, pictures ${seen[0].pictures} → ${last.pictures}; the first line with a picture came ${(firstAt / 1000).toFixed(1)} s after the key\n${await said()}`;
    });
    await check('4d. the picture in the program has the colours that were shared', async () => {
      const close = (a, b, by) => a.every((v, i) => Math.abs(v - b[i]) <= by);
      const hex = (c) => `#${c.map((v) => Math.round(v).toString(16).padStart(2, '0')).join('')}`;
      // Eight seconds more of what the program shows, beside what 4c saw: the ball passes the
      // centre now and then, and a stream's first seconds are coarse.
      const from = trace.mark();
      await sleep(8000);
      const more = trace.since(from, new RegExp(`^screen ${olivia8} \\d+x\\d+ pictures=\\d+ centre=#[0-9a-f]{6}$`));
      const seen = [...centres, ...more.map((l) => l.slice(-6).match(/../g).map((h) => parseInt(h, 16)))];
      const ground = seen.filter((c) => close(c, GROUND, 24));
      if (!ground.length) throw new Skip('no picture of the ground was seen (4c)');
      // H.264 says in the stream how its colours are read (Chromium: full range, BT.709). VP8
      // cannot, and the server does not pass on the RTP extension that would (str0m leaves
      // `color-space` out), so every viewer reads it as RFC 6386 says, BT.601 in limited range,
      // and Chromium sends it in full range and BT.709 all the same: Chromium itself shows its
      // VP8 of this ground as #1f332a without the extension, #293a34 with it. The program is to
      // show what the browsers on the same server show.
      const vp8 = /vp8/i.test((await outbound(olivia))?.codec ?? '');
      const expected = vp8 ? limited601(full709(GROUND)) : GROUND;
      // The ground is one flat colour: a codec leaves it within a step or two (Chromium, shown
      // the same stream, is within 2 of it). The median of what was seen, to be fair.
      const median = [0, 1, 2].map((i) => ground.map((c) => c[i]).sort((a, b) => a - b)[ground.length >> 1]);
      const said = `shared ${hex(GROUND)}${vp8 ? `, in VP8, which a browser here shows as ${hex(expected)}` : ''}; the program shows ${hex(median)} (seen: ${ground.map(hex).join(' ')})`;
      if (!close(median, expected, 4)) throw new Error(`${said}\nfurther than 4 from it in a channel: the picture is not shown in the colours it was sent in`);
      return said;
    });
    await check('4e. the program plays the sound of the screen', async () => {
      if (!screenSound) throw new Skip('the screen is shared without sound (INTEROP_SCREEN_SOUND=0)');
      // Olivia's microphone off: what the program plays now is the screen alone.
      await olivia.getByTestId('voice-mute').click();
      const heardOf = new RegExp(`^heard ${olivia8} `);
      const level = (l) => Number(l.split(' ').at(-1));
      let at = trace.mark();
      try {
        await waitFor('silence from the microphone of Olivia', () => {
          at = trace.mark() - 1;
          return trace.lines.slice(-4).filter((l) => heardOf.test(l) && level(l) < 0.002).length >= 1;
        }, 10000);
        await waitFor('three seconds of the screen being played', () => {
          const voice = trace.since(at, heardOf).map(level);
          const played = trace.since(at, /^playback /).map(level);
          return voice.length >= 3 && played.length >= 3 && Math.min(...played.slice(-3)) > 0.02 && Math.max(...voice.slice(-3)) < 0.002;
        }, 10000).catch((e) => {
          throw new Error(`${e.message}\nwith Olivia muted: heard ${trace.since(at, heardOf).map(level).join(' ')}; playback ${trace.since(at, /^playback /).map(level).join(' ')}`);
        });
        return `with Olivia muted: heard ${trace.since(at, heardOf).map(level).join(' ')}; playback ${trace.since(at, /^playback /).map(level).join(' ')}`;
      } finally {
        await olivia.getByTestId('voice-mute').click();
      }
    });
    await check(`4f. watching is stopped and started again, ${rewatches} times: a picture every time`, async () => {
      if (!centres.length) throw new Skip('the program does not show the screen (4c)');
      const picture = new RegExp(`^screen ${olivia8} \\d+x\\d+ pictures=\\d+ `);
      const count = (l) => Number(l.match(/pictures=(\d+)/)[1]);
      const waits = [];
      for (let round = 1; round <= rewatches; round++) {
        let at = trace.mark();
        key('ctrl+shift+w');
        await trace.wait(`that nobody watches (round ${round})`, /^voicestate Olivia in=true screen=true viewers=0 title=None$/, { from: at });
        // What the thread that decodes still had to say is said by now.
        await sleep(500);
        at = trace.mark();
        const pressed = Date.now();
        key('ctrl+shift+w');
        await trace.wait(`that Mo watches (round ${round})`, /^voicestate Olivia in=true screen=true viewers=1 title=None$/, { from: at });
        await waitFor(`pictures again after watching again (round ${round})`, () => {
          if (trace.exited !== null) throw new Gone(`the program has ended (${trace.exited})`);
          const seen = trace.since(at, picture).map(count);
          return seen.length >= 2 && seen.at(-1) > seen[0];
        }, 20000).catch((e) => {
          throw new Error(`${e.message}\nthe program: ${trace.since(at, /^(screen|notice|error|voice) /).slice(-3).join(' | ') || 'no picture'}`);
        });
        waits.push(((trace.at[trace.lines.indexOf(trace.since(at, picture)[0], at)] - pressed) / 1000).toFixed(1));
      }
      return `the first line with a picture came ${waits.join(', ')} s after the key`;
    });
    await check('4g. the program stops watching; the browser stops sharing; both are told', async () => {
      let at = trace.mark();
      key('ctrl+shift+w');
      await trace.wait('that nobody watches', /^voicestate Olivia in=true screen=true viewers=0 title=None$/, { from: at });
      await olivia.getByTestId(`viewers-${oliviaId}`).waitFor({ state: 'detached', timeout: 10000 }).catch(async () => {
        const text = (await olivia.getByTestId(`viewers-${oliviaId}`).textContent()).trim();
        if (!text.startsWith('0')) throw new Error(`the browser still counts viewers: "${text}"`);
      });
      at = trace.mark();
      await olivia.getByTestId('screen-share').click();
      await trace.wait('that the share ended', /^voicestate Olivia in=true screen=false viewers=0 title=None$/, { from: at });
    });
  }

  // --- 5. the program shares, the browser watches ---------------------------------------
  const sharing = await check('5a. the program shares its screen; the browser offers it', async () => {
    const from = trace.mark();
    key('ctrl+shift+s');
    await trace.wait('sharing on', /^sharing on$/, { from });
    await trace.wait('pictures sent', /^shared [1-9]\d*$/, { from });
    await olivia.getByTestId(`screen-watch-${moId}`).waitFor({ timeout: 10000 });
    return trace.since(from, /^shared /).at(-1);
  });
  if (sharing) {
    await check('5b. the browser plays the screen of the program', async () => {
      // A Chromium that decodes no H.264 is sent VP8 (the server tells the program).
      const expected = baseline(caps.receive) ? 'H264' : 'VP8';
      const from = trace.mark();
      const clicked = Date.now();
      await olivia.getByTestId(`screen-watch-${moId}`).click();
      const video = () =>
        olivia.evaluate((id) => {
          const v = document.querySelector(`[data-testid="screen-tile-${id}"] video`);
          if (!v) return null;
          // Is it a picture, or one colour? The corners and the middle of what is shown.
          let colours = 0;
          if (v.videoWidth > 0) {
            const c = document.createElement('canvas');
            c.width = 64;
            c.height = 36;
            const g = c.getContext('2d');
            g.drawImage(v, 0, 0, 64, 36);
            const data = g.getImageData(0, 0, 64, 36).data;
            const set = new Set();
            for (let i = 0; i < data.length; i += 4) set.add(`${data[i] >> 4},${data[i + 1] >> 4},${data[i + 2] >> 4}`);
            colours = set.size;
          }
          return { width: v.videoWidth, height: v.videoHeight, time: v.currentTime, frames: v.getVideoPlaybackQuality().totalVideoFrames, colours };
        }, moId);
      const stats = async () => (await inbound(olivia, 'video')).filter((s) => s.framesDecoded > 0);
      let seen = null;
      await waitFor('the screen of Mo to play in the browser', async () => {
        seen = await video();
        return seen && seen.width > 0 && seen.time > 0.5;
      }, 30000, 200).catch(async (e) => {
        await browserShot(olivia, '5-program-shares');
        nativeShot('5-program-shares');
        throw new Error(`${e.message}\nthe <video>: ${JSON.stringify(seen)}\ninbound video: ${JSON.stringify(await inbound(olivia, 'video'))}\nthe program: ${trace.since(from, /^(shared|notice|error|voice) /).slice(-4).join(' | ')}`);
      });
      const playedAfter = Date.now() - clicked;
      const before = { video: await video(), stats: (await stats())[0] };
      await sleep(3000);
      const after = { video: await video(), stats: (await stats())[0] };
      await browserShot(olivia, '5-program-shares');
      nativeShot('5-program-shares');
      const decoded = (after.stats?.framesDecoded ?? 0) - (before.stats?.framesDecoded ?? 0);
      const moved = after.video.time - before.video.time;
      note(`the browser shows about ${(decoded / 3).toFixed(1)} pictures a second`);
      const report = `<video> ${after.video.width}x${after.video.height}, currentTime +${moved.toFixed(2)} s and ${decoded} frames decoded in 3 s, ${after.video.colours} colours in the picture; playing ${(playedAfter / 1000).toFixed(1)} s after the click\ninbound-rtp: ${after.stats?.codec} ${after.stats?.fmtp ?? ''} (${after.stats?.decoder}), ${after.stats?.framesDecoded} decoded, ${after.stats?.keyFramesDecoded} whole, ${after.stats?.framesDropped} dropped, ${after.stats?.lost} packets lost, ${after.stats?.pli} PLI, ${after.stats?.nack} NACK\nthe program: ${trace.since(from, /^shared /).at(-1)}`;
      if (decoded < 5 || moved < 1.5) throw new Error(`the picture stands still\n${report}`);
      if (!new RegExp(expected, 'i').test(after.stats?.codec ?? '')) throw new Error(`not ${expected}\n${report}`);
      if (after.video.colours < 3) throw new Error(`the picture is one colour\n${report}`);
      const viewers = trace.since(from, /^voicestate Mo in=true screen=true viewers=1 title=None$/);
      if (!viewers.length) throw new Error(`the program was not told that someone watches\n${report}`);
      return report;
    });
    await check('5c. a browser that cannot show H.264 watches too: the share goes on in VP8, and both browsers see it', async () => {
      const from = trace.mark();
      const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
      await context.addInitScript(() => {
        window.__schatterTest = true;
      });
      await context.addInitScript(refuseH264);
      const pia = await context.newPage();
      pia.on('pageerror', (e) => browserErrors.push(`page error (Pia): ${e.message}`));
      try {
        const piaCaps = await (async () => {
          await pia.goto(inviteLink);
          await pia.getByTestId('name-input').fill('Pia');
          await pia.getByTestId('name-submit').click();
          await pia.getByTestId('composer').waitFor({ timeout: 20000 });
          return pia.evaluate(() => ({
            refuses: window.__refusesH264 === true,
            receive: RTCRtpReceiver.getCapabilities('video').codecs.map((c) => c.mimeType),
          }));
        })();
        if (!piaCaps.refuses || piaCaps.receive.some((m) => /h264/i.test(m))) throw new Error(`Pia's browser was not made to refuse H.264: ${JSON.stringify(piaCaps)}`);
        await pia.getByTestId('channel-Lounge').dblclick();
        await pia.locator('[data-testid="voice-panel"][data-status="connected"]').waitFor({ timeout: 20000 });
        await pia.getByTestId(`screen-watch-${moId}`).click();
        const playing = (page) =>
          page.evaluate((id) => {
            const v = document.querySelector(`[data-testid="screen-tile-${id}"] video`);
            return v ? { width: v.videoWidth, height: v.videoHeight, time: v.currentTime } : null;
          }, moId);
        let seen = null;
        await waitFor('the screen of Mo to play in the browser that refuses H.264', async () => {
          seen = await playing(pia);
          return seen && seen.width > 0 && seen.time > 0.5;
        }, 30000, 200).catch(async (e) => {
          await browserShot(pia, '5c-refuses-h264');
          throw new Error(`${e.message}\nthe <video>: ${JSON.stringify(seen)}\ninbound video: ${JSON.stringify(await inbound(pia, 'video'))}\nthe program: ${trace.since(from, /^(shared|share codec|notice|error|voice) /).slice(-5).join(' | ')}`);
        });
        const switched = await trace.wait('that the share goes on in VP8', /^share codec VP8$/, { from });
        // Both now get pictures, in VP8, and they move.
        const decoded = async (page) => (await inbound(page, 'video')).filter((s) => s.framesDecoded > 0).sort((a, b) => b.framesDecoded - a.framesDecoded)[0] ?? null;
        const before = { pia: await decoded(pia), olivia: await decoded(olivia) };
        await sleep(3000);
        const after = { pia: await decoded(pia), olivia: await decoded(olivia) };
        await browserShot(pia, '5c-refuses-h264');
        await browserShot(olivia, '5c-olivia-after');
        nativeShot('5c-program-shares-vp8');
        const line = (who) => `${who}: ${after[who]?.codec} (${after[who]?.decoder}), ${(after[who]?.framesDecoded ?? 0) - (before[who]?.framesDecoded ?? 0)} frames decoded in 3 s, ${after[who]?.keyFramesDecoded} whole, ${after[who]?.width}x${after[who]?.height}`;
        const report = `the program: ${switched}; ${trace.since(from, /^shared /).at(-1) ?? ''}\n${line('pia')}\n${line('olivia')}`;
        for (const who of ['pia', 'olivia']) {
          if (!/vp8/i.test(after[who]?.codec ?? '')) throw new Error(`${who} is not sent VP8\n${report}`);
          if ((after[who]?.framesDecoded ?? 0) - (before[who]?.framesDecoded ?? 0) < 5) throw new Error(`the picture stands still for ${who}\n${report}`);
        }
        const told = trace.since(from, /^notice /);
        if (told.length) throw new Error(`the program said: ${told.join(' | ')}\n${report}`);
        return report;
      } finally {
        await context.close();
      }
    });
    await check('5d. the program stops sharing; the picture is gone in the browser', async () => {
      const from = trace.mark();
      key('ctrl+shift+s');
      await trace.wait('sharing off', /^sharing off$/, { from });
      await olivia.getByTestId(`screen-tile-${moId}`).waitFor({ state: 'detached', timeout: 10000 });
      await olivia.getByTestId(`screen-watch-${moId}`).waitFor({ state: 'detached', timeout: 10000 });
    });
  }

  // --- 5e to 5h. cameras, each way: a still for everyone, and live for who asks ---------------
  /** Presses there in the program's window. */
  const pressAt = async (x, y) => {
    const window = xdotool('search', '--onlyvisible', '--name', '^Schatter$').trim().split('\n').at(-1);
    xdotool('mousemove', '--window', window, String(Math.round(x)), String(Math.round(y)));
    await sleep(200);
    xdotool('click', '1');
  };
  /** Presses the tile of Olivia's camera, where the program says it was laid out last. */
  const pressTile = async (how) => {
    const line = await waitFor(`a ${how} tile in the program`, () => {
      const last = trace.since(0, new RegExp(`^camera-tile ${olivia8} `)).at(-1);
      return last?.endsWith(how) ? last : null;
    });
    const [x, y, w, h] = line.split(' ').slice(2, 4).flatMap((two) => two.split(/[,x]/)).map(Number);
    await pressAt(x + w / 2, y + h / 2);
  };
  const filmed = await check('5e. the browser turns its camera on; the program shows the still and gets no picture unasked', async () => {
    const from = trace.mark();
    await olivia.getByTestId('camera-button').click();
    await waitFor('the picture to look at', () => olivia.getByTestId('camera-own-picture').evaluate((v) => v.videoWidth > 0).catch(() => false));
    await olivia.getByTestId('camera-go').click();
    await trace.wait('that the camera is on', /^camerastate Olivia on=true viewers=0$/, { from });
    await trace.wait('a still', new RegExp(`^still from ${olivia8}$`), { from });
    await sleep(2000);
    if (trace.since(from, /^screen camera:/).length) throw new Error('pictures came that nobody asked for');
    return trace.since(from, /^camera-tile /).at(-1);
  });
  if (filmed) {
    await check('5f. the program watches the camera of the browser, and stops', async () => {
      const from = trace.mark();
      await pressTile('still');
      await trace.wait('that Mo watches', /^camerastate Olivia on=true viewers=1$/, { from });
      const lines = () => trace.since(from, /^screen camera:\S* \d+x\d+ pictures=\d+ /);
      const count = (l) => Number(l.match(/pictures=(\d+)/)[1]);
      await waitFor('pictures of the camera, more every second', () => {
        const seen = lines().map(count);
        return seen.length >= 3 && seen.at(-1) > seen.at(-3) + 4;
      }, 30000).finally(() => nativeShot('5f-browser-camera'));
      await browserShot(olivia, '5f-browser-camera');
      const said = lines().at(-1);
      await pressTile('live');
      await trace.wait('that nobody watches', /^camerastate Olivia on=true viewers=0$/, { from: trace.lines.lastIndexOf(said) });
      await olivia.getByTestId('camera-button').click();
      await trace.wait('that the camera is off', /^camerastate Olivia on=false viewers=0$/, { from });
      return said;
    });
  }
  await check('5g. the program turns its camera on, after a look at it; the browser shows the still, then the camera', async () => {
    const from = trace.mark();
    nativeShot('5f-before');
    // Its button in the voice panel; the question's last control says yes.
    await pressAt(206, 772);
    await trace.wait('the question', /^dialog camera$/, { from });
    await trace.wait('a look at the camera', /^camera looked at$/, { from });
    await sleep(800);
    nativeShot('5g-program-asks');
    if (trace.since(from, /^camerastate Mo on=true/).length) throw new Error('it was on before it was turned on');
    key('shift+Tab');
    key('Return');
    await trace.wait('the camera on', /^camera on$/, { from });
    const still = olivia.getByTestId(`camera-still-${moId}`);
    await still.waitFor({ timeout: 10000 });
    const size = await still.evaluate((i) => i.decode().then(() => `${i.naturalWidth}x${i.naturalHeight}`));
    if (size !== '320x180') throw new Error(`the still is ${size}`);
    await olivia.getByTestId(`camera-watch-${moId}`).click();
    const video = () =>
      olivia.getByTestId(`camera-tile-${moId}`).evaluate((tile) => {
        const v = tile.querySelector('video');
        if (!v?.videoWidth) return null;
        const c = document.createElement('canvas');
        c.width = 32;
        c.height = 18;
        const g = c.getContext('2d');
        g.drawImage(v, 0, 0, 32, 18);
        // The mark of the drawn camera is at its upper left, as others see it.
        return { width: v.videoWidth, height: v.videoHeight, time: v.currentTime, mark: [...g.getImageData(3, 3, 1, 1).data].slice(0, 3) };
      });
    const first = await waitFor('the camera to play in the browser', async () => {
      const seen = await video();
      return seen && seen.time > 0.5 ? seen : null;
    }, 30000, 200);
    await sleep(2000);
    const later = await video();
    await browserShot(olivia, '5g-program-camera');
    nativeShot('5g-program-camera');
    if (later.time - first.time < 1) throw new Error(`the picture stands still: ${JSON.stringify([first, later])}`);
    if (![240, 200, 60].every((v, i) => Math.abs(v - later.mark[i]) < 40)) throw new Error(`the mark is not where it belongs: ${JSON.stringify(later)}`);
    await trace.wait('that someone watches', /^camerastate Mo on=true viewers=1$/, { from });
    return `${JSON.stringify(later)}; the program: ${trace.since(from, /^camera \d/).at(-1)}`;
  });
  await check('5h. the program turns its camera off; it is gone in the browser', async () => {
    const from = trace.mark();
    await pressAt(206, 772);
    await trace.wait('the camera off', /^camera off$/, { from });
    await olivia.getByTestId(`camera-tile-${moId}`).waitFor({ state: 'detached', timeout: 10000 });
  });

  // --- 6. what else happened -------------------------------------------------------
  await check('6a. sound still flows both ways after the screens', async () => {
    const from = trace.mark();
    const heardOf = new RegExp(`^heard ${olivia8} `);
    await waitFor('the program to hear Olivia still', () => trace.since(from, heardOf).filter((l) => Number(l.split(' ').at(-1)) > 0.02).length >= 2, 20000);
    const tone = await waitFor('the tone of Mo still', async () => {
      const heard = await listen(olivia, moId);
      return heard && heard.rms > 0.01 && Math.abs(heard.hz - TONE_HZ) < 15 ? heard : null;
    }, 10000, 300);
    return `the program: ${trace.since(from, heardOf).at(-1)}; the browser: ${tone.hz.toFixed(1)} Hz, rms ${tone.rms.toFixed(3)}`;
  });
  await check('6b. the program never left the voice channel, and neither side reported trouble', async () => {
    // A server ends a connection that has been changed very often and has the client join
    // again (`renegotiate`): that is its way, and worth a word, not a failure. The program says
    // why a call ended after "voice left" or, since it tells the two apart, after "voice closed".
    const ended = trace.lines.filter((l) => /^voice (left|closed) \S/.test(l)).map((l) => l.split(' ').slice(2).join(' '));
    const again = ended.filter((why) => why === 'renegotiate').length;
    const odd = trace.lines.filter((l) => /^(closed|failed|error|notice) /.test(l));
    const connects = trace.lines.filter((l) => l === 'voice connected').length;
    const closed = got('voice_closed').filter((f) => !f.includes('"renegotiate"'));
    const problems = [];
    if (ended.length > again) problems.push(`the program's call was ended: ${ended.filter((why) => why !== 'renegotiate').join(' | ')}`);
    if (odd.length) problems.push(`the program said: ${odd.join(' | ')}`);
    if (connects !== 1 + again) problems.push(`the program connected to voice ${connects} times`);
    if (again) note(`the server had the program join again ${again} time(s) (renegotiate)`);
    if (closed.length) problems.push(`the browser's voice was closed: ${closed.join(' | ')}`);
    if (browserErrors.length) problems.push(`the browser console: ${browserErrors.join(' | ')}`);
    if (trace.exited !== null) problems.push(`the program ended: ${trace.exited}`);
    const warnings = trace.stderr.split('\n').filter((l) => /^\[(ERROR|WARN)\]/.test(l));
    if (warnings.length) note(`the program warned on stderr (not counted): ${[...new Set(warnings)].slice(0, 6).join(' | ')}`);
    if (problems.length) throw new Error(problems.join('\n'));
    return 'no call ended, no "notice" or "error" in the trace, no voice_closed in the browser, no error in its console';
  });
  await check('6c. the program leaves the voice channel; the browser sees it go', async () => {
    const from = trace.mark();
    key('ctrl+j');
    await trace.wait('voice left', /^voice left/, { from });
    await moRow.waitFor({ state: 'detached', timeout: 10000 });
  });
  nativeShot('6-end');
  await browserShot(olivia, '6-end');

  // --- 7. pool at a table --------------------------------------------------------
  // The same module in both, the browser's engine and the program's: what one
  // shot does, both must work out alike, or the game stops.
  const panel = olivia.getByTestId('game-panel');
  const invited = await check('7a. the browser switches tables on and invites the channel; the program reads the invitation', async () => {
    const from = trace.mark();
    await olivia.getByTestId('channel-general').click();
    // Everything about games is behind the Games button in the channel's header.
    await olivia.getByTestId('games-menu').click();
    await olivia.getByTestId('tables-on').click();
    await trace.wait('tables on', /^tables on$/, { from });
    await olivia.getByTestId('games-menu').click();
    await olivia.getByTestId('game-invite').click();
    await olivia.getByTestId('games-menu').click();
    await olivia.getByTestId('game-waiting').waitFor();
    await olivia.keyboard.press('Escape');
    return await trace.wait('the invitation', /^invitation pool from Olivia table=[0-9a-f]{32}$/, { from });
  });
  const seated =
    invited &&
    (await check('7b. the program joins from it: the browser breaks at seat 0, the program plays seat 1', async () => {
      const from = trace.mark();
      key('ctrl+shift+g');
      await trace.wait('its game at the table', /^game started pool table seat=1$/, { from });
      await olivia.getByText('Pool with Mo').waitFor({ timeout: 15000 });
      await olivia.locator('[data-testid="game-panel"][data-turn="0"]').waitFor({ timeout: 15000 });
      return 'the browser: "Pool with Mo", its turn';
    }));
  if (seated) {
    await check('7c. shot by shot, the browser and the program bring the table to rest alike', async () => {
      const shots = [];
      let turnFrom = 0;
      for (let shot = 1; shot <= 6; shot++) {
        const whose = await waitFor(`someone to shoot before shot ${shot}`, async () => {
          if ((await panel.getAttribute('data-turn')) === '0') return 'browser';
          return trace.since(turnFrom, /^game turn seat=1$/).length ? 'program' : null;
        }, 20000);
        turnFrom = trace.mark();
        if (whose === 'browser') {
          await panel.focus();
          for (let i = 0; i < 8; i++) await olivia.keyboard.press('ArrowUp');
          await olivia.keyboard.press(' ');
        } else {
          for (let i = 0; i < 8; i++) key('Up');
          key('space');
        }
        const line = await trace.wait(`its table after shot ${shot}`, new RegExp(`^game log seat=1 settled ${shot} \\S+$`), { from: turnFrom, timeout: 30000 });
        const program = line.split(' ').at(-1);
        const page = await waitFor(`the browser's table after shot ${shot}`, async () => {
          const said = await panel.getAttribute('data-settled');
          return said?.startsWith(`settled ${shot} `) ? said.split(' ').at(-1) : null;
        }, 30000);
        if (page !== program) throw new Error(`after shot ${shot} by the ${whose}: the browser ${page}, the program ${program}`);
        shots.push(`${shot} by the ${whose}: ${page}`);
        // Whose turn it is shows a moment after the table comes to rest.
        await sleep(400);
        if (shot >= 3 && shots.some((s) => s.includes('browser')) && shots.some((s) => s.includes('program'))) break;
      }
      if (!shots.some((s) => s.includes('program'))) throw new Error(`the program never shot: ${shots.join('; ')}`);
      return shots.join('\n');
    });
    nativeShot('7-pool');
    await browserShot(olivia, '7-pool');
    await check('7d. the browser switches tables off: the game ends in both, and both say why', async () => {
      const from = trace.mark();
      await olivia.getByTestId('server-menu').click();
      await olivia.getByTestId('menu-rename').click();
      await olivia.getByTestId('tables-switch').uncheck();
      await olivia.keyboard.press('Escape');
      const ended = await trace.wait('the game ended', /^game ended Games were switched off/, { from });
      await olivia.getByTestId('game-status').getByText('Games were switched off on this server. The game ended.').waitFor();
      return ended;
    });
  }

  // --- 8. a conversation between the two, sealed ------------------------------------
  const wires = () => [...sent, ...received];
  const opened = await check('8a. a direct message, browser → program: sealed on the way, opened there', async () => {
    const from = trace.mark();
    await olivia.evaluate((id) => window.__schatter.active.openDm(id), moId);
    await olivia.getByTestId('dm-seal').waitFor();
    if ((await olivia.getByTestId('dm-seal').getAttribute('data-sealed')) !== 'true') throw new Error('the browser does not take the program for one that can open it');
    await olivia.getByTestId('composer').fill('The spare key is under the blue pot.');
    await olivia.getByTestId('composer').press('Enter');
    const line = await trace.wait('the message of Olivia', /^message \? Olivia signed The spare key is under the blue pot\.$/, { from });
    if (wires().some((f) => f.includes('blue pot'))) throw new Error('its text is in a frame');
    return line;
  });
  if (opened) {
    await check('8b. an answer, program → browser: the same, with a signature that verifies', async () => {
      const from = trace.mark();
      // The bell, then the newest entry of its list, which opens the conversation.
      for (const [x, y, what] of [[1164, 104, /^inbox \d+ of \d+$/], [1000, 190, /^inbox opened Dm$/]]) {
        await sleep(700);
        xdotool('mousemove', String(x), String(y));
        await sleep(200);
        xdotool('click', '1');
        await trace.wait('the conversation opened', what, { from });
      }
      await sleep(700);
      xdotool('type', '--delay', '20', 'the one by the door?');
      key('Return');
      const row = olivia.locator('[data-testid="message"]', { hasText: 'the one by the door?' }).first();
      await row.waitFor({ timeout: 15000 });
      await waitFor('the signature to verify in the browser', async () => (await row.getAttribute('data-verified')) === 'true');
      if ((await row.getByTestId('in-the-clear').count()) > 0) throw new Error('the browser marks it as sent in the clear');
      if (wires().some((f) => f.includes('by the door'))) throw new Error('its text is in a frame');
      return 'opened and verified in the browser; in no frame';
    });
    await check('8c. an ephemeral message with a file, browser → program', async () => {
      const from = trace.mark();
      await olivia.getByTestId('eph-toggle').click();
      await olivia.getByTestId('attach-file').setInputFiles({ name: 'plan.bin', mimeType: 'application/octet-stream', buffer: Buffer.alloc(200_000, 'plan') });
      await olivia.getByTestId('composer').fill('burn after reading');
      await olivia.getByTestId('composer').press('Enter');
      await trace.wait('the message', /^eph Olivia burn after reading files=true$/, { from });
      const line = await trace.wait('its file', /^eph-file plan\.bin 200000$/, { from });
      if (wires().some((f) => f.includes('burn after') || f.includes('plan.bin'))) throw new Error('its text or its name is in a frame');
      return line;
    });
    nativeShot('8-sealed');
    await browserShot(olivia, '8-sealed');
  }

  // --- 9. an encrypted channel between the two --------------------------------------
  let plans = null;
  const shared = await check('9a. an encrypted channel made in the browser, the program let in: both see the same code', async () => {
    const from = trace.mark();
    plans = await olivia.evaluate(() => window.__schatter.active.createEncrypted('plans'));
    await olivia.waitForFunction((id) => window.__schatter.active.enc.status(id)?.is === 'open', plans);
    await olivia.evaluate(([id, mo]) => window.__schatter.active.letIn(id, [mo]), [plans, moId]);
    const line = await trace.wait('the program to be in it', /^encrypted plans \{"is":"open"\} missing=false people=2 code=/, { from });
    const code = await olivia.evaluate((id) => window.__schatter.active.enc.held[id].readers.code, plans);
    if (!line.endsWith(`code=${code}`)) throw new Error(`${line}\nin the browser: ${code}`);
    return line;
  });
  if (shared) {
    await check('9b. a message in it, browser → program', async () => {
      const from = trace.mark();
      await olivia.evaluate((id) => window.__schatter.active.select(id), plans);
      await olivia.evaluate(() => (window.__schatter.dmView = false));
      await olivia.getByTestId('channel-seal').waitFor();
      await olivia.getByTestId('composer').fill('The boat leaves at six.');
      await olivia.getByTestId('composer').press('Enter');
      const line = await trace.wait('the message of Olivia', /^message plans Olivia signed The boat leaves at six\.$/, { from });
      if (wires().some((f) => f.includes('boat leaves'))) throw new Error('its text is in a frame');
      return line;
    });
    await check('9c. an answer, program → browser', async () => {
      const from = trace.mark();
      // The server in the rail, then the channel below "general".
      for (const [x, y] of [[132, 163], [260, 227]]) {
        xdotool('mousemove', String(x), String(y));
        await sleep(200);
        xdotool('click', '1');
        await sleep(700);
      }
      await trace.wait('the channel opened', new RegExp(`^channel ${plans}$`), { from });
      xdotool('type', '--delay', '20', 'then I pack tonight');
      key('Return');
      const row = olivia.locator('[data-testid="message"]', { hasText: 'then I pack tonight' }).first();
      await row.waitFor({ timeout: 15000 });
      await waitFor('the signature to verify in the browser', async () => (await row.getAttribute('data-verified')) === 'true');
      if (wires().some((f) => f.includes('pack tonight'))) throw new Error('its text is in a frame');
      return 'opened and verified in the browser; in no frame';
    });
    nativeShot('9-encrypted');
    await browserShot(olivia, '9-encrypted');
  }
} catch (error) {
  failedHard = error;
  record('FAILED', 'the test could not go on', error.stack ?? String(error));
  nativeShot('failed');
} finally {
  const keep = arg('--keep-logs');
  if (keep) {
    mkdirSync(keep, { recursive: true });
    writeFileSync(join(keep, 'trace.log'), trace.lines.join('\n') + '\n');
    writeFileSync(join(keep, 'native-stderr.log'), trace.stderr);
    writeFileSync(join(keep, 'server.log'), serverLog);
    writeFileSync(join(keep, 'browser-received.log'), received.filter((f) => !f.includes('"t":"pong"')).join('\n') + '\n');
  }
  await browser?.close().catch(() => {});
  diedAt = trace.exited;
  trace.child?.kill();
  server.kill();
  rmSync(scratch, { recursive: true, force: true });
}

if (diedAt !== null) {
  console.log(`\nThe program ended by itself (${diedAt}). The last it wrote to stderr:\n${trace.stderr.split('\n').filter((l) => l.trim()).slice(-8).join('\n')}`);
}
const count = (state) => results.filter((r) => r.state === state).length;
console.log(`\n${count('passed')} passed, ${count('FAILED')} failed, ${count('skipped')} skipped.`);
for (const r of results.filter((r) => r.state === 'skipped')) console.log(`skipped: ${r.name}: ${String(r.detail).split('\n')[0]}`);
if (count('FAILED') > 0) {
  for (const r of results.filter((r) => r.state === 'FAILED')) console.log(`FAILED: ${r.name}`);
  if (failedHard) {
    console.log(`\n--- the last of the trace ---\n${trace.lines.slice(-25).join('\n')}`);
    console.log(`\n--- stderr of the program ---\n${trace.stderr.split('\n').slice(-15).join('\n')}`);
    console.log(`\n--- the last of the server log ---\n${serverLog.split('\n').slice(-15).join('\n')}`);
  }
  process.exitCode = 1;
}
