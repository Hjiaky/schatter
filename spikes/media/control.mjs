// The control for browser.mjs's picture-against-sound measurement: the same
// marks (a white picture and a 2 kHz beep at the same moment, every 2 s),
// shared by one browser through the web client's own screen share, and
// measured in another the way browser.mjs measures the bot. What this
// shows is the method's bias plus what a browser-to-browser share does;
// the bot's number is to be read against it.
//
//   node control.mjs [seconds]

import { spawn } from 'node:child_process';
import { chromium, enter, installMarks, perSecond, readStats, syncOf, watch } from './measure.mjs';

const seconds = Number(process.argv[2] ?? 60);
const spike = spawn('./target/release/media-spike', ['serve'], { stdio: ['pipe', 'pipe', 'inherit'] });
let out = '';
const url = await new Promise((resolve) => {
  spike.stdout.on('data', (d) => {
    out += d;
    const m = out.match(/BROWSER (\S+)/);
    if (m) resolve(m[1]);
  });
});
const browser = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required', '--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream'] });

// The sharer's "screen": a canvas and an oscillator, flash and beep on one clock.
const sharerContext = await browser.newContext({ viewport: { width: 1280, height: 800 } });
await sharerContext.addInitScript(() => {
  navigator.mediaDevices.getDisplayMedia = async () => {
    const canvas = document.createElement('canvas');
    canvas.width = 1280;
    canvas.height = 720;
    const g = canvas.getContext('2d');
    const audio = new AudioContext();
    const tone = audio.createOscillator();
    tone.frequency.value = 2000;
    const gain = audio.createGain();
    gain.gain.value = 0;
    const out = audio.createMediaStreamDestination();
    out.channelCount = 2;
    tone.connect(gain).connect(out);
    tone.start();
    let frame = 0;
    setInterval(() => {
      frame++;
      const flash = frame % 60 === 0;
      g.fillStyle = flash ? '#ffffff' : '#30403c';
      g.fillRect(0, 0, 1280, 720);
      if (!flash) {
        g.fillStyle = '#d9d2bf';
        g.beginPath();
        g.arc(640 + 260 * Math.cos(frame / 40), 330 + 90 * Math.sin(frame / 40), 70, 0, 7);
        g.fill();
      }
      if (flash) {
        const t = audio.currentTime;
        gain.gain.setValueAtTime(0.8, t);
        gain.gain.setValueAtTime(0, t + 0.04);
      }
    }, 1000 / 30);
    const stream = canvas.captureStream(30);
    stream.addTrack(out.stream.getAudioTracks()[0]);
    return stream;
  };
});
const sharerPageContext = { newContext: async () => sharerContext };
const sharer = await enter(sharerPageContext, url, 'Sharer');
const sharerId = await sharer.evaluate(() => window.__schatter.server?.me ?? window.__schatter.servers?.[0]?.me ?? null);
await sharer.getByTestId('screen-share').click();
await sharer.getByTestId('screen-share-motion').click();
await sharer.locator('[data-testid="screen-share"][aria-pressed="true"]').waitFor();

const viewer = await enter(browser, url, 'Viewer');
// Whoever shares has a watch button in the viewer's page.
const button = viewer.locator('[data-testid^="screen-watch-"]').first();
await button.waitFor();
const id = (await button.getAttribute('data-testid')).replace('screen-watch-', '');
await watch(viewer, id);
await installMarks(viewer, id);
const samples = [];
const end = Date.now() + seconds * 1000;
while (Date.now() < end) {
  const s = await readStats(viewer, id).catch(() => null);
  if (s) samples.push(s);
  await new Promise((r) => setTimeout(r, 1000));
}
const marks = await viewer.evaluate(() => window.__marks);
await browser.close();
spike.stdin.end();
console.log('CONTROL-REPORT ' + JSON.stringify({ sharerId, totals: samples.at(-1)?.got ?? [], sync: syncOf(marks), per_second: perSecond(samples) }, null, 1));
