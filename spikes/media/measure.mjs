// What browser.mjs and control.mjs measure in a page of the web client.
import { createRequire } from 'node:module';
const require = createRequire(import.meta.url);
export const { chromium } = require('playwright');

export async function enter(browser, url, name) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  await context.addInitScript(() => {
    window.__schatterTest = true;
    try { localStorage.setItem('schatter.guestsOpen', '1'); } catch {}
  });
  const page = await context.newPage();
  page.on('pageerror', (e) => console.error(`[${name}] page error:`, e.message));
  await page.goto(url);
  await page.getByTestId('name-input').fill(name);
  await page.getByTestId('name-submit').click();
  await page.getByTestId('composer').waitFor();
  await page.getByTestId('channel-Lounge').dblclick();
  await page.locator('[data-testid="voice-panel"][data-status="connected"]').waitFor();
  return page;
}

export async function watch(page, user) {
  await page.getByTestId(`screen-watch-${user}`).click();
  await page.waitForFunction((user) => !!window.__schatter.voice.screens[user], user, { timeout: 15000 });
}

// The film's marks (a white picture and a 2 kHz beep at the same moment),
// where Chromium shows and plays them: the picture by
// requestVideoFrameCallback (when it is to be shown), the beep in the audio
// graph (when its block is to be played). Their difference has a bias of
// the method's own (the audio graph's buffers): control.mjs measures it
// between two browsers.
export const installMarks = (page, user) => page.evaluate((bot) => {
    const stream = window.__schatter.voice.screens[bot];
    const marks = (window.__marks = { flashes: [], beeps: [], frames: 0 });
    const video = document.createElement('video');
    video.muted = true;
    video.srcObject = new MediaStream(stream.getVideoTracks());
    video.style.cssText = 'position:fixed;left:0;top:0;width:64px;height:36px;opacity:0.01';
    document.body.append(video);
    video.play();
    const canvas = new OffscreenCanvas(16, 9);
    const g = canvas.getContext('2d', { willReadFrequently: true });
    let white = false;
    const onFrame = (_now, meta) => {
      marks.frames++;
      g.drawImage(video, 0, 0, 16, 9);
      const d = g.getImageData(0, 0, 16, 9).data;
      let sum = 0;
      for (let i = 0; i < d.length; i += 4) sum += d[i + 1];
      const bright = sum / (d.length / 4) > 200;
      if (bright && !white) marks.flashes.push(meta.expectedDisplayTime);
      white = bright;
      video.requestVideoFrameCallback(onFrame);
    };
    video.requestVideoFrameCallback(onFrame);
    const audio = new AudioContext();
    const source = audio.createMediaStreamSource(new MediaStream(stream.getAudioTracks()));
    const proc = audio.createScriptProcessor(256, 2, 1);
    let loud = false;
    proc.onaudioprocess = (e) => {
      const x = e.inputBuffer.getChannelData(0);
      // Goertzel at 2 kHz over the block.
      const k = 2 * Math.cos((2 * Math.PI * 2000) / audio.sampleRate);
      let s1 = 0, s2 = 0, energy = 0;
      for (let i = 0; i < x.length; i++) { const s = x[i] + k * s1 - s2; s2 = s1; s1 = s; energy += x[i] * x[i]; }
      const power = (s1 * s1 + s2 * s2 - k * s1 * s2) / x.length;
      const beep = energy / x.length > 0.05 && power / energy > 0.25;
      if (beep && !loud) {
        // When this block is played, on the page's clock.
        const ts = audio.getOutputTimestamp();
        const at = ts.performanceTime + (e.playbackTime - ts.contextTime) * 1000;
        marks.beeps.push(at);
      }
      loud = beep;
    };
    source.connect(proc);
    proc.connect(audio.destination);
  }, user);

// Chromium's statistics of a member's tracks (voice and screen).
export const readStats = (page, user) => page.evaluate(async (bot) => {
    const voice = window.__schatter.voice;
    if (!voice.pc) return null;
    const tracks = new Set();
    const remote = voice.remotes.get(bot);
    if (remote) for (const t of remote.stream.getTracks()) tracks.add(t.id);
    const screen = voice.screens[bot];
    if (screen) for (const t of screen.getTracks()) tracks.add(t.id);
    const all = await voice.pc.getStats();
    const codecs = {};
    for (const s of all.values()) if (s.type === 'codec') codecs[s.id] = `${s.mimeType} ${s.sdpFmtpLine ?? ''} ch=${s.channels ?? ''}`;
    const got = [];
    for (const s of all.values()) {
      if (s.type !== 'inbound-rtp' || !tracks.has(s.trackIdentifier)) continue;
      got.push({
        kind: s.kind, screen: !!screen && screen.getTracks().some((t) => t.id === s.trackIdentifier),
        codec: codecs[s.codecId], packetsReceived: s.packetsReceived, packetsLost: s.packetsLost, jitter: s.jitter,
        jitterBufferDelay: s.jitterBufferDelay, jitterBufferEmittedCount: s.jitterBufferEmittedCount,
        jitterBufferTargetDelay: s.jitterBufferTargetDelay, jitterBufferMinimumDelay: s.jitterBufferMinimumDelay,
        concealedSamples: s.concealedSamples, silentConcealedSamples: s.silentConcealedSamples, totalSamplesReceived: s.totalSamplesReceived,
        insertedSamplesForDeceleration: s.insertedSamplesForDeceleration, removedSamplesForAcceleration: s.removedSamplesForAcceleration,
        framesDecoded: s.framesDecoded, framesDropped: s.framesDropped, framesReceived: s.framesReceived, keyFramesDecoded: s.keyFramesDecoded,
        freezeCount: s.freezeCount, totalFreezesDuration: s.totalFreezesDuration, frameWidth: s.frameWidth, frameHeight: s.frameHeight,
        framesPerSecond: s.framesPerSecond, pliCount: s.pliCount, nackCount: s.nackCount, totalAudioEnergy: s.totalAudioEnergy,
      });
    }
    return { at: performance.now(), got, marks: window.__marks ? { frames: window.__marks.frames } : undefined };
  }, user);

export function perSecond(samples) {
// Per second: how the jitter buffer went (delay per emitted sample/frame, the target), what was concealed.
  const per = [];
for (let i = 1; i < samples.length; i++) {
  const a = samples[i - 1], b = samples[i];
  for (const x of b.got) {
    const y = a.got.find((g) => g.kind === x.kind && g.screen === x.screen);
    if (!y) continue;
    const emitted = x.jitterBufferEmittedCount - y.jitterBufferEmittedCount;
    per.push({
      t: Math.round((b.at - samples[0].at) / 1000),
      kind: x.kind + (x.screen ? '/screen' : ''),
      packets: x.packetsReceived - y.packetsReceived,
      lost: x.packetsLost - y.packetsLost,
      jb_ms: emitted > 0 ? Math.round(((x.jitterBufferDelay - y.jitterBufferDelay) / emitted) * 1000) : null,
      target_ms: emitted > 0 && x.jitterBufferTargetDelay != null ? Math.round(((x.jitterBufferTargetDelay - y.jitterBufferTargetDelay) / emitted) * 1000) : null,
      concealed_ms: x.concealedSamples != null ? Math.round(((x.concealedSamples - y.concealedSamples) / 48000) * 1000) : null,
      silent_concealed_ms: x.silentConcealedSamples != null ? Math.round(((x.silentConcealedSamples - y.silentConcealedSamples) / 48000) * 1000) : null,
      accel_ms: x.removedSamplesForAcceleration != null ? Math.round(((x.removedSamplesForAcceleration - y.removedSamplesForAcceleration) / 48000) * 1000) : null,
      decel_ms: x.insertedSamplesForDeceleration != null ? Math.round(((x.insertedSamplesForDeceleration - y.insertedSamplesForDeceleration) / 48000) * 1000) : null,
      frames: x.framesDecoded != null ? x.framesDecoded - y.framesDecoded : undefined,
      dropped: x.framesDropped != null ? x.framesDropped - y.framesDropped : undefined,
      freezes: x.freezeCount != null ? x.freezeCount - y.freezeCount : undefined,
    });
  }
}
  return per;
}

export function syncOf(marks) {
  if (!marks) return null;
  const diffs = [];
  for (const f of marks.flashes) {
    let best = null;
    for (const b of marks.beeps) if (best === null || Math.abs(f - b) < Math.abs(f - best)) best = b;
    if (best !== null && Math.abs(f - best) < 500) diffs.push(Math.round(f - best));
  }
  diffs.sort((a, b) => a - b);
  return { flashes: marks.flashes.length, beeps: marks.beeps.length, frames_shown: marks.frames, picture_minus_sound_ms: diffs, median: diffs[Math.floor(diffs.length / 2)] ?? null };
}
