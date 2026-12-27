// fix-11: what the browser's voice keeps running, and what it takes from a server (review 18).
//
// A real server and Chromium with a made-up microphone. Passes only if no microphone fetched
// by the page outlives a call (R18-1), a microphone that ends is fetched again and the person
// told (R18-7), a share given up while its picker was open turns the desktop app's share sound
// off again (R18-3), and a voice offer that is not a string, or a track the server names after
// no member, builds nothing (R18-4).
//
//   node e2e/voice-local.mjs
//
// Needs the same as e2e/smoke.mjs: `pnpm --dir client build` and `cargo build`.

import { rmSync } from 'node:fs';
import { sentence } from '../client/scripts/sounds.mjs';
import { chromium, connected, enter, microphone, soundDir, startServer, step, steps, waitFor } from './common.mjs';

const server = startServer(['--name', 'Voice']);
const speech = microphone('speech.wav', sentence(-26, 1, 0.2).samples);
const MADE_UP = 'f'.repeat(64);
let browser;

// Every audio track getUserMedia hands the page, to ask later which still run.
const trackMics = (context) =>
  context.addInitScript(() => {
    const handed = [];
    window.__mics = handed;
    const real = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
    navigator.mediaDevices.getUserMedia = async (c) => {
      const s = await real(c);
      for (const t of s.getAudioTracks()) handed.push(t);
      return s;
    };
  });
const liveMics = (page) => page.evaluate(() => window.__mics.filter((t) => t.readyState === 'live').length);
const status = (page) => page.evaluate(() => window.__schatter.voice.status);

async function joinVoice(page) {
  await page.getByTestId('channel-Lounge').dblclick();
  await connected(page);
}
async function leaveVoice(page) {
  await page.evaluate(() => window.__schatter.voice.leave());
  await waitFor('the call to end', async () => (await status(page)) === 'idle');
  await page.waitForTimeout(300);
}

try {
  const claim = await waitFor('the claim link', () => server.log.match(/https?:\/\/\S+#claim=\S+/)?.[0]);
  browser = await chromium.launch({ args: speech });

  // Olivia's frames pass through here: `toPage` sends her page a frame of our own, and an
  // offer that names Gus's voice can be made to name someone who is no member.
  const context = await browser.newContext();
  await trackMics(context);
  let toPage = null;
  let renameGus = null;
  let renamed = 0;
  const sentJoins = [];
  await context.routeWebSocket(/\/ws/, (ws) => {
    const real = ws.connectToServer();
    toPage = (frame) => ws.send(JSON.stringify(frame));
    ws.onMessage((m) => {
      if (typeof m === 'string' && m.includes('"voice_join"')) sentJoins.push(m);
      real.send(m);
    });
    real.onMessage((m) => {
      if (typeof m === 'string' && renameGus && m.includes('"voice_offer"') && m.includes(renameGus)) {
        m = m.replaceAll(renameGus, MADE_UP);
        renamed++;
      }
      ws.send(m);
    });
  });
  const olivia = await enter(context, 'Olivia', claim);
  await joinVoice(olivia);
  step('Olivia is in a call');

  // R18-1 (V5 case c): replaceTrack takes a while, and the call ends while it does.
  await olivia.evaluate(async () => {
    const real = RTCRtpSender.prototype.replaceTrack;
    RTCRtpSender.prototype.replaceTrack = function (t) {
      return new Promise((r) => setTimeout(r, 300)).then(() => real.call(this, t));
    };
    const v = window.__schatter.voice;
    const n = window.__mics.length;
    const done = v.refreshInput();
    while (window.__mics.length === n) await new Promise((r) => setTimeout(r, 5));
    await new Promise((r) => setTimeout(r, 100));
    v.leave();
    await done.catch(() => {});
    RTCRtpSender.prototype.replaceTrack = real;
  });
  await olivia.waitForTimeout(300);
  if ((await liveMics(olivia)) !== 0) throw new Error(`${await liveMics(olivia)} microphone(s) still on after leaving during a device change`);
  step('a microphone fetched for a device change is stopped when the call ends meanwhile (R18-1)');

  // R18-1 (V5 case d): replaceTrack fails while in the call.
  await joinVoice(olivia);
  const inCall = await liveMics(olivia);
  await olivia.evaluate(async () => {
    const real = RTCRtpSender.prototype.replaceTrack;
    RTCRtpSender.prototype.replaceTrack = () => Promise.reject(new DOMException('test', 'InvalidModificationError'));
    await window.__schatter.voice.refreshInput();
    RTCRtpSender.prototype.replaceTrack = real;
  });
  if ((await liveMics(olivia)) !== inCall) throw new Error(`a failed device change left ${(await liveMics(olivia)) - inCall} more microphone(s) on`);
  await leaveVoice(olivia);
  if ((await liveMics(olivia)) !== 0) throw new Error('a microphone is still on after the call');
  step('a device change that fails leaves no second microphone on, in the call or after (R18-1)');

  // R18-7: the microphone's track ends during the call (unplugged).
  await joinVoice(olivia);
  const handed = await olivia.evaluate(() => window.__mics.length);
  await olivia.evaluate(() => window.__schatter.voice.stream.getAudioTracks()[0].dispatchEvent(new Event('ended')));
  await waitFor('the microphone to be fetched again', () => olivia.evaluate((n) => window.__mics.length > n, handed));
  const notice = await olivia.evaluate(() => window.__schatter.voice.notice);
  if (!notice) throw new Error('a microphone that went away was fetched again without a word');
  await waitFor('the new microphone in the call', () =>
    olivia.evaluate(() => window.__schatter.voice.stream?.getAudioTracks()[0] === window.__mics.at(-1)),
  );
  step('a microphone that ends mid-call is fetched again, and the person is told (R18-7)');

  // R18-3: the desktop app's share sound, set up for a capture the call no longer wants.
  const share = await olivia.evaluate(async () => {
    const calls = [];
    window.schatterDesktop = {
      // The made-up microphone stands in for the app's share sound device.
      shareAudio: async (on) => (calls.push(on), on ? 'Fake' : null),
    };
    const md = navigator.mediaDevices;
    const real = md.getDisplayMedia.bind(md);
    let release;
    const gate = new Promise((r) => (release = r));
    md.getDisplayMedia = async (c) => {
      await gate;
      return real(c);
    };
    const v = window.__schatter.voice;
    const started = v.startShare();
    await new Promise((r) => setTimeout(r, 100));
    v.leave();
    release();
    await started;
    await new Promise((r) => setTimeout(r, 300));
    md.getDisplayMedia = real;
    delete window.schatterDesktop;
    return { calls, sharing: v.sharing };
  });
  if (share.calls[0] !== true || share.calls.at(-1) !== false) throw new Error(`the share sound was left on: ${JSON.stringify(share)}`);
  if ((await liveMics(olivia)) !== 0) throw new Error('the share sound device is still captured');
  step('a share given up while its picker was open turns the share sound off again (R18-3)');

  // R18-4: a voice offer that is no string builds nothing and starts no rejoin.
  await joinVoice(olivia);
  const joins = sentJoins.length;
  toPage({ t: 'voice_offer', sdp: 5 });
  toPage({ t: 'voice_answer', sdp: { length: 1 } });
  toPage({ t: 'voice_offer', sdp: 'v=0', screen: { video: 5 } });
  await olivia.waitForTimeout(1500);
  if (sentJoins.length !== joins || (await status(olivia)) !== 'connected') {
    throw new Error(`a malformed voice frame broke the call: ${sentJoins.length - joins} rejoin(s), ${await status(olivia)}`);
  }
  step('voice frames of the wrong type are dropped, and the call goes on (R18-4)');

  // R18-4: the server names Gus's voice after someone who is no member.
  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-invite').click();
  await olivia.getByTestId('invite-uses').selectOption('0');
  await olivia.getByTestId('invite-create').click();
  const invite = await waitFor('an invite link', async () => {
    const v = await olivia.getByTestId('invite-link').inputValue();
    return v.includes('#invite=') ? v : null;
  });
  await olivia.keyboard.press('Escape');
  const gus = await enter(await browser.newContext(), 'Gus', invite);
  renameGus = await gus.evaluate(() => window.__schatter.identity.pub);
  await joinVoice(gus);
  await waitFor('Olivia to see Gus in the call', () =>
    olivia.evaluate((id) => window.__schatter.voice.conn?.voice[id]?.channel != null, renameGus),
  );
  await olivia.waitForTimeout(2000);
  if (!renamed) throw new Error("no offer named Gus's voice");
  const players = await olivia.evaluate(() => [...window.__schatter.voice.remotes.keys()]);
  if (players.includes(MADE_UP)) throw new Error(`a player was built for a stream named after no member: ${players}`);
  step('a stream the server names after no member gets no player (R18-4)');

  // Cameras: the server says ours is on, and that slots wait for it; nothing is opened. A still
  // is shown only of someone in the call whose camera is on, and only if it is a small JPEG.
  const opened = await olivia.evaluate(() => {
    window.__opened = 0;
    const real = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
    navigator.mediaDevices.getUserMedia = (c) => (c.video && window.__opened++, real(c));
    return { me: window.__schatter.identity.pub, channel: window.__schatter.voice.channelId };
  });
  const cameraOn = (user) => ({ t: 'voice_state', state: { user, channel: opened.channel, muted: false, deafened: false, screen: false, camera: true } });
  const still = await olivia.evaluate(() => {
    const canvas = Object.assign(document.createElement('canvas'), { width: 320, height: 180 });
    canvas.getContext('2d').fillRect(0, 0, 50, 50);
    const large = Object.assign(document.createElement('canvas'), { width: 900, height: 20 });
    large.getContext('2d').fillRect(0, 0, 50, 50);
    const data = (c, type) => c.toDataURL(type).split(',')[1];
    return { good: data(canvas, 'image/jpeg'), png: data(canvas, 'image/png'), wide: data(large, 'image/jpeg') };
  });
  const snap = (user, data) => toPage({ t: 'camera_snap', user, data });
  toPage(cameraOn(opened.me));
  snap(opened.me, still.good);
  snap(renameGus, still.good);
  await olivia.waitForTimeout(300);
  if (await olivia.getByTestId(/^camera-tile-/).count()) throw new Error('a tile for a camera that is not on');
  toPage(cameraOn(renameGus));
  for (const bad of [still.png, still.wide, 'AAAA', '']) snap(renameGus, bad);
  await olivia.getByTestId(`camera-tile-${renameGus}`).waitFor();
  await olivia.waitForTimeout(300);
  if (await olivia.getByTestId(`camera-still-${renameGus}`).count()) throw new Error('something that is no still was shown as one');
  snap(renameGus, still.good);
  await olivia.getByTestId(`camera-still-${renameGus}`).waitFor();
  // Our own camera is ours to turn on, whatever the server says of it.
  if (await olivia.evaluate(() => window.__opened || window.__schatter.voice.camera.on)) throw new Error('the server turned our camera on');
  step('the server opens no camera, and a still is a small JPEG of someone whose camera is on');

  // The key to talk is one that writes, as it is at first: in a message it writes and does not
  // open the microphone; one that writes nothing talks from there as well.
  const held = () => olivia.evaluate(() => window.__schatter.voice.pttDown);
  const talkWith = (key) =>
    olivia.evaluate((key) => {
      const s = window.__schatter.settings.data;
      s.mode = 'ptt';
      s.pttKey = key;
    }, key);
  await talkWith('Backquote');
  await olivia.getByTestId('channel-general').click();
  const line = olivia.getByTestId('composer');
  await line.click();
  await olivia.keyboard.down('Backquote');
  if (await held()) throw new Error('a backtick in a message opened the microphone');
  await olivia.keyboard.up('Backquote');
  if ((await line.inputValue()) !== '`') throw new Error('the backtick was not written');
  await line.fill('');
  await olivia.evaluate(() => document.activeElement.blur());
  await olivia.keyboard.down('Backquote');
  if (!(await held())) throw new Error('the key to talk does not talk outside a text field');
  // Let go of in a text field it still ends.
  await line.focus();
  await olivia.keyboard.up('Backquote');
  if (await held()) throw new Error('the microphone stayed open after the key was let go');
  await talkWith('F8');
  await line.focus();
  await olivia.keyboard.down('F8');
  if (!(await held())) throw new Error('a key that writes nothing does not talk in a text field');
  await olivia.keyboard.up('F8');
  if (await held()) throw new Error('the microphone stayed open after F8');
  step('the key to talk writes in a text field, and one that writes nothing talks there too');

  // The desktop app says that the key is held in another program, again and again while it is: once
  // it says nothing more, whatever became of it, the microphone shuts by itself.
  await joinVoice(olivia);
  const elsewhere = (held) => olivia.evaluate((held) => window.__schatter.voice.heldElsewhere({ held, state: 'on', key: '' }), held);
  const sent = () => olivia.evaluate(() => window.__schatter.voice.pc.getSenders().find((s) => s.track?.kind === 'audio').track.enabled);
  if (await sent()) throw new Error('push to talk sends without the key');
  for (let i = 0; i < 6; i++) {
    await elsewhere(true);
    await olivia.waitForTimeout(250);
    if (!(await sent())) throw new Error('the key held in another program does not talk');
  }
  await elsewhere(false);
  if (await sent()) throw new Error('let go of in another program, it talks on');
  await elsewhere(true);
  await waitFor('the microphone to shut without a word', async () => !(await sent()), 3000);
  await leaveVoice(olivia);
  step('a key the desktop app says is held talks, and stops when nothing more is said of it');

  console.log(`\nAll ${steps.length} steps passed.`);
} catch (error) {
  console.error(`\nFAILED after "${steps.at(-1) ?? 'start'}":\n${error.stack ?? error}`);
  console.error(`\n--- server log ---\n${server?.log}`);
  process.exitCode = 1;
} finally {
  await browser?.close();
  server?.stop();
  rmSync(soundDir, { recursive: true, force: true });
}
