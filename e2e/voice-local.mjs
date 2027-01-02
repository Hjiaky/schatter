// fix-11: what the browser's voice keeps running, and what it takes from a server (review 18).
//
// A real server and Chromium with a made-up microphone. Passes only if no microphone fetched
// by the page outlives a call (R18-1), a microphone that ends is fetched again and the person
// told (R18-7), a share given up while its picker was open turns the desktop app's share sound
// off again (R18-3), and a voice offer that is not a string, or a track the server names after
// no member, builds nothing (R18-4); and if a call is joined again by itself only after a short
// break, and not where its person is in it on another device.
//
//   node e2e/voice-local.mjs
//
// Needs the same as e2e/smoke.mjs: `pnpm --dir client build` and `cargo build`.

import { rmSync } from 'node:fs';
import { sentence } from '../client/scripts/sounds.mjs';
import { askForHandle, chromium, connected, enter, microphone, soundDir, startServer, step, steps, waitFor } from './common.mjs';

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

  // The browser raises a quiet voice only where the gate does not judge how loud it is. What is
  // switched takes effect in the call, though the microphone before runs until the new one is there.
  const mic = () => olivia.evaluate(() => window.__schatter.voice.stream.getAudioTracks()[0].getSettings());
  const becomes = (what, key, on) => waitFor(what, async () => (await mic())[key] === on);
  const choose = (data) =>
    olivia.evaluate((data) => {
      Object.assign(window.__schatter.settings.data, data);
      window.__schatter.voice.applyGate();
    }, data);
  await joinVoice(olivia);
  await becomes('a microphone as it is, for the gate', 'autoGainControl', false);
  await choose({ mode: 'open' });
  await becomes("the browser's gain with the microphone always open", 'autoGainControl', true);
  await choose({ mode: 'vad' });
  await becomes('a microphone as it is again', 'autoGainControl', false);
  await choose({ mode: 'ptt' });
  await becomes("the browser's gain with a key to talk", 'autoGainControl', true);
  await choose({ autoGainControl: false });
  await becomes('no gain when it is switched off', 'autoGainControl', false);
  await choose({ mode: 'vad', autoGainControl: true });
  await olivia.evaluate(() => ((window.__schatter.settings.data.noiseSuppression = false), window.__schatter.voice.refreshInput()));
  await becomes('no noise suppression when it is switched off', 'noiseSuppression', false);
  await olivia.evaluate(() => ((window.__schatter.settings.data.noiseSuppression = true), window.__schatter.voice.refreshInput()));
  await becomes('noise suppression again', 'noiseSuppression', true);
  if ((await liveMics(olivia)) !== 1) throw new Error(`${await liveMics(olivia)} microphones on after switching`);
  await leaveVoice(olivia);
  step("the browser's gain follows the way of talking, in the call");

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

  // R2-24-2: the settings are closed while the browser still asks for the microphone.
  const test = await olivia.evaluate(async () => {
    const md = navigator.mediaDevices;
    const real = md.getUserMedia;
    let allow;
    const asked = new Promise((r) => (allow = r));
    md.getUserMedia = async (c) => (await asked, real.call(md, c));
    const v = window.__schatter.voice;
    const started = v.startTest();
    v.stopTest();
    allow();
    await started;
    md.getUserMedia = real;
    return v.testing;
  });
  if (test || (await liveMics(olivia)) !== 0) throw new Error('a microphone test that was stopped began all the same');
  step('a microphone test stopped before the microphone was allowed does not begin (R2-24-2)');

  // R2-24-1: a server's sound is what its hash says, whoever hands it out.
  await joinVoice(olivia);
  const sounds = await olivia.evaluate(async () => {
    const wav = new Uint8Array(44 + 1600);
    const d = new DataView(wav.buffer);
    [...'RIFF'].forEach((x, i) => (wav[i] = x.charCodeAt(0)));
    d.setUint32(4, 36 + 1600, true);
    [...'WAVEfmt '].forEach((x, i) => (wav[8 + i] = x.charCodeAt(0)));
    d.setUint32(16, 16, true);
    d.setUint16(20, 1, true);
    d.setUint16(22, 1, true);
    d.setUint32(24, 8000, true);
    d.setUint32(28, 16000, true);
    d.setUint16(32, 2, true);
    d.setUint16(34, 16, true);
    [...'data'].forEach((x, i) => (wav[36 + i] = x.charCodeAt(0)));
    d.setUint32(40, 1600, true);
    const hash = [...new Uint8Array(await crypto.subtle.digest('SHA-256', wav))].map((x) => x.toString(16).padStart(2, '0')).join('');
    const real = window.fetch;
    window.fetch = async (url, o) => (String(url).includes('/api/file/') ? new Response(wav) : real(url, o));
    const { voice, active } = window.__schatter;
    const button = (id, file) => ({ id, name: id, file, role: 'member', by: active.me.id });
    active.soundboard = { ...active.soundboard, sounds: [button('lie', 'f'.repeat(64)), button('true', hash)] };
    window.__schatter.soundboard = true;
    const out = [];
    for (const n of [0, 1]) {
      while (!document.querySelectorAll('[data-testid="sound-server"]')[n]) await new Promise((r) => setTimeout(r, 20));
      voice.notice = null;
      document.querySelectorAll('[data-testid="sound-server"]')[n].click();
      await new Promise((r) => setTimeout(r, 500));
      out.push([!!voice.notice, voice.decoded.size]);
    }
    window.__schatter.soundboard = false;
    window.fetch = real;
    voice.notice = null;
    return JSON.stringify(out);
  });
  if (sounds !== '[[true,0],[false,1]]') throw new Error(`a sound that is not what its hash says: ${sounds}`);
  await leaveVoice(olivia);
  step('a sound that is not the one its hash names is not played (R2-24-1)');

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

  // A new microphone goes away while it is being put in, before anything listens for that.
  const fetchedBefore = await olivia.evaluate(async () => {
    const v = window.__schatter.voice;
    v.notice = null;
    const real = RTCRtpSender.prototype.replaceTrack;
    RTCRtpSender.prototype.replaceTrack = async function (t) {
      RTCRtpSender.prototype.replaceTrack = real;
      await real.call(this, t);
      window.__mics.at(-1).stop();
    };
    const n = window.__mics.length;
    await v.refreshInput();
    return n;
  });
  await waitFor('a microphone that runs in place of one that ended', () =>
    olivia.evaluate((n) => {
      const track = window.__schatter.voice.stream?.getAudioTracks()[0];
      return window.__mics.length === n + 2 && track === window.__mics.at(-1) && track.readyState === 'live';
    }, fetchedBefore),
  );
  if (!(await olivia.evaluate(() => window.__schatter.voice.notice))) throw new Error('a microphone that went away at once was fetched again without a word');
  if ((await liveMics(olivia)) !== 1) throw new Error(`${await liveMics(olivia)} microphones on after one that ended at once`);
  await leaveVoice(olivia);
  step('a microphone that ends while it is put in is fetched again, and the person is told');

  // The automatic level switched while the call is being joined, its microphone on its way.
  await choose({ mode: 'open', autoGainControl: true });
  await olivia.evaluate(() => {
    const real = navigator.mediaDevices.getUserMedia;
    window.__fetching = false;
    navigator.mediaDevices.getUserMedia = async (c) => {
      navigator.mediaDevices.getUserMedia = real;
      window.__fetching = true;
      const s = await real(c);
      await new Promise((r) => (window.__handOver = r));
      return s;
    };
  });
  await olivia.getByTestId('channel-Lounge').dblclick();
  await waitFor('the microphone on its way', () => olivia.evaluate(() => window.__fetching && !!window.__handOver));
  await olivia.evaluate(() => {
    window.__schatter.settings.data.autoGainControl = false;
    return window.__schatter.voice.refreshInput();
  });
  await olivia.evaluate(() => window.__handOver());
  await connected(olivia);
  await becomes('the level as it was chosen while joining', 'autoGainControl', false);
  if ((await liveMics(olivia)) !== 1) throw new Error(`${await liveMics(olivia)} microphones on after switching while joining`);
  await choose({ mode: 'vad', autoGainControl: true });
  await becomes('a microphone for the gate again', 'autoGainControl', false);
  step('the automatic level switched while joining is taken');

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
  // Without its voice detector, or without the gate, nothing of ours raises a quiet voice.
  for (const what of ['voice detector', 'gate']) {
    const without = await browser.newContext();
    await trackMics(without);
    if (what === 'gate') await without.addInitScript(() => (AudioWorklet.prototype.addModule = () => Promise.reject(new Error('test'))));
    else await without.route('**/*.wasm', (route) => route.abort());
    const page = await enter(without, `No ${what}`, invite);
    await page.evaluate(() => window.__schatter.voice.startTest());
    await waitFor(`the browser's gain without a ${what}`, () =>
      page.evaluate(() => window.__schatter.voice.stream?.getAudioTracks()[0].getSettings().autoGainControl),
    );
    await page.waitForTimeout(1000);
    const fetched = await page.evaluate(() => window.__mics.length);
    if (fetched !== 2 || (await liveMics(page)) !== 1) throw new Error(`without a ${what}: ${fetched} microphones fetched, ${await liveMics(page)} on`);
    await without.close();
  }
  step("without a voice detector, or a gate, the browser's gain is on");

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

  // Ines, whose way to the server can be shut, and whose clock can be set: a call is joined again by
  // itself after a short break, not after a long one, and not where she is in it on another device.
  const hers = await browser.newContext();
  await trackMics(hers);
  let shut = false;
  let unnamed = false;
  let way = null;
  const joinsOf = [];
  await hers.routeWebSocket(/\/ws/, (ws) => {
    if (shut) return void ws.close();
    way = { ws, real: ws.connectToServer() };
    ws.onMessage((m) => {
      if (typeof m === 'string' && m.includes('"voice_join"')) joinsOf.push(JSON.parse(m).call);
      way.real.send(m);
    });
    way.real.onMessage((m) => {
      const frame = unnamed && typeof m === 'string' && JSON.parse(m);
      if (!frame) return ws.send(m);
      // As a server from before calls had names says it.
      const info = frame.t === 'ready' || frame.t === 'server' || frame.t === 'challenge' ? frame.server : null;
      if (info) info.features = info.features.filter((f) => f !== 'call');
      delete frame.call;
      ws.send(JSON.stringify(frame));
    });
  });
  const ines = await enter(hers, 'Ines', invite);
  const breaks = async () => {
    shut = true;
    await way.real.close();
    await way.ws.close();
    await waitFor('the call to wait', async () => (await status(ines)) === 'reconnecting');
  };
  const returns = async () => {
    shut = false;
    await ines.evaluate(() => window.__schatter.active.reconnect());
    await waitFor('the server to be back', () => ines.evaluate(() => window.__schatter.active.connected));
    await ines.waitForTimeout(1000);
  };
  const later = (ms) => ines.evaluate((ms) => {
    window.__now ??= Date.now.bind(Date);
    Date.now = () => window.__now() + ms;
  }, ms);
  const said = () => ines.evaluate(() => window.__schatter.voice.error);

  // What is still said of the call before is not taken for the one there is.
  await joinVoice(ines);
  const [mine] = joinsOf.slice(-1);
  if (!/^[0-9a-f]{32}$/.test(mine)) throw new Error(`the join was called ${mine}`);
  const another = '0123456789abcdef';
  for (const call of [another, '', 5, 'x'.repeat(100_000)]) {
    way.ws.send(JSON.stringify({ t: 'voice_answer', sdp: 'v=0\r\n', call }));
    way.ws.send(JSON.stringify({ t: 'voice_offer', sdp: 'v=0\r\n', call }));
    way.ws.send(JSON.stringify({ t: 'error', code: 'full', message: 'Full.', ref: 'voice_join', call }));
    way.ws.send(JSON.stringify({ t: 'voice_closed', reason: 'moved', call }));
  }
  await ines.waitForTimeout(500);
  if ((await status(ines)) !== 'connected' || joinsOf.length !== 1) throw new Error(`what was said of another call broke this one: ${await status(ines)}`);
  way.ws.send(JSON.stringify({ t: 'voice_closed', reason: 'moved', call: mine }));
  await waitFor('the end of the call', async () => (await status(ines)) === 'idle');
  step('what the server says of another call is not taken for this one');

  await leaveVoice(ines);
  await joinVoice(ines);
  await breaks();
  await later(100_000);
  await returns();
  await connected(ines);
  step('a call is joined again after a short break');

  await later(0);
  await joinVoice(ines);
  await breaks();
  await later(130_000);
  const before = joinsOf.length;
  await returns();
  if ((await status(ines)) !== 'idle' || joinsOf.length !== before) throw new Error('the microphone went on after a long break, unasked');
  await ines.getByText('gone for more than two minutes').waitFor();
  step('after a long break the call is over, and says why');

  // Asleep, and awake again on a connection that has not noticed: the media broke meanwhile.
  await later(0);
  await joinVoice(ines);
  await later(86_400_000);
  const awake = joinsOf.length;
  await ines.evaluate(() => void window.__schatter.voice.recover(true, 'test'));
  await ines.getByText('gone for more than two minutes').waitFor();
  if ((await status(ines)) !== 'idle' || joinsOf.length !== awake || (await liveMics(ines)) !== 0) throw new Error('the call was made anew a day later');
  step('a machine that wakes a day later does not go on talking');

  // The same person on another device: joined there while this one was away.
  await later(0);
  await joinVoice(ines);
  const onPhone = await browser.newContext({ storageState: await hers.storageState() });
  await askForHandle(onPhone);
  const phone = await onPhone.newPage();
  await phone.goto(ines.url().split('#')[0]);
  await phone.getByTestId('channel-Lounge').waitFor();
  await breaks();
  await joinVoice(phone);
  const away = joinsOf.length;
  await returns();
  if ((await status(ines)) !== 'idle' || joinsOf.length !== away) throw new Error('coming back took the call from the other device');
  await ines.getByText('on another of your devices').waitFor();
  if ((await status(phone)) !== 'connected') throw new Error(`the other device is ${await status(phone)}`);
  // By hand it moves here.
  await joinVoice(ines);
  await waitFor('the other device to be told', async () => (await status(phone)) === 'idle');
  step('a device that comes back does not take the call from the one it went on on');

  // The way is gone and nobody knows yet: she goes to another channel, or leaves and comes back. The
  // server still holds her call from before; that is no other device.
  await olivia.evaluate(() => window.__schatter.active.createChannel('Second', 'voice'));
  const umas = await browser.newContext();
  const joinsOfUma = [];
  let umasWay = null;
  await umas.routeWebSocket(/\/ws/, (ws) => {
    // `gone`: nothing gets through any more, and neither side knows.
    const mine = (umasWay = { ws, real: ws.connectToServer(), gone: false });
    ws.onMessage((m) => {
      if (typeof m === 'string' && m.includes('"voice_join"')) joinsOfUma.push(JSON.parse(m).call);
      if (!mine.gone) mine.real.send(m);
    });
    ws.onClose(() => mine.gone || mine.real.close());
    mine.real.onMessage((m) => mine.gone || ws.send(m));
  });
  const uma = await enter(umas, 'Uma', invite);
  await uma.getByTestId('channel-Second').waitFor();
  // The media would tell the server: they stay up as well.
  await uma.evaluate(() => {
    const p = RTCPeerConnection.prototype;
    p.closes = p.close;
    p.close = function () {
      (window.__left ??= []).push(this);
    };
  });
  const unnoticed = async (press) => {
    if ((await status(uma)) === 'idle') await joinVoice(uma);
    umasWay.gone = true;
    await press();
    await uma.waitForTimeout(800);
    const old = umasWay;
    await old.ws.close();
    await waitFor('the server to be back', () => uma.evaluate(() => window.__schatter.active.connected));
    await connected(uma);
    const held = await uma.evaluate(() => window.__schatter.active.heldCall);
    if (!joinsOfUma.includes(held)) throw new Error(`the server held ${held}: not the place to look`);
    await old.real.close();
    await uma.waitForTimeout(500);
    if ((await status(uma)) !== 'connected') throw new Error(`${await status(uma)}: ${await uma.evaluate(() => window.__schatter.voice.error)}`);
  };
  await unnoticed(() => uma.getByTestId('channel-Second').dblclick());
  if ((await uma.evaluate(() => window.__schatter.voice.channelId)) !== (await uma.evaluate(() => window.__schatter.active.channels.find((c) => c.name === 'Second').id))) throw new Error('she is not where she went');
  await unnoticed(async () => {
    await uma.evaluate(() => window.__schatter.voice.leave());
    await uma.getByTestId('channel-Second').dblclick();
  });
  await uma.evaluate(() => {
    const p = RTCPeerConnection.prototype;
    p.close = p.closes;
    for (const pc of window.__left) pc.close();
  });
  await leaveVoice(uma);
  step('what the server still holds of a call she left herself is not another device');

  // Thrown out, or gone on with elsewhere, while the call is being made anew: it stays over, before
  // the new join was sent and after. Of a call before the last press it changes nothing.
  const noras = await browser.newContext();
  await trackMics(noras);
  const joinsOfNora = [];
  let toNora = null;
  await noras.routeWebSocket(/\/ws/, (ws) => {
    const real = ws.connectToServer();
    toNora = (frame) => ws.send(JSON.stringify(frame));
    ws.onMessage((m) => {
      if (typeof m === 'string' && m.includes('"voice_join"')) joinsOfNora.push(JSON.parse(m).call);
      real.send(m);
    });
    real.onMessage((m) => ws.send(m));
  });
  const nora = await enter(noras, 'Nora', invite);
  for (const [reason, when, over] of [['kicked', 'waiting', true], ['moved', 'sent', true], ['renegotiate', 'waiting', false], ['kicked', 'by hand', false]]) {
    await joinVoice(nora);
    const old = joinsOfNora.at(-1);
    if (when === 'by hand') await nora.getByTestId('channel-Second').dblclick();
    else {
      await nora.evaluate(() => {
        const v = window.__schatter.voice;
        v.onAnswer = () => {};
        void v.recover(true, 'test');
      });
    }
    const count = joinsOfNora.length;
    if (when === 'sent') await waitFor('the join', () => Promise.resolve(joinsOfNora.at(-1) !== old));
    toNora({ t: 'voice_closed', reason, call: old });
    if (over) {
      await waitFor('the call to be over', async () => (await status(nora)) === 'idle');
      await nora.waitForTimeout(800);
      if (when === 'waiting' && joinsOfNora.length !== count) throw new Error('joined again after being thrown out');
      if ((await status(nora)) !== 'idle' || (await liveMics(nora)) !== 0) throw new Error(`${reason}: in the call again`);
      if (!(await nora.evaluate(() => window.__schatter.voice.error))) throw new Error('nothing is said of it');
    } else {
      await nora.waitForTimeout(500);
      if ((await status(nora)) === 'idle') throw new Error(`${reason}, ${when}: that ended the call`);
    }
    await nora.evaluate(() => delete window.__schatter.voice.onAnswer);
    if (!over) await leaveVoice(nora);
  }
  step('a call someone ended is not made anew');

  // A share given up while its call is being made anew: what it sent is not shown any more.
  await joinVoice(nora);
  await nora.evaluate(() => window.__schatter.voice.startShare());
  await waitFor('what the share sends', () => nora.evaluate(() => !!window.__schatter.voice.shareStats));
  await nora.evaluate(() => {
    const v = window.__schatter.voice;
    void v.recover(true, 'test');
    if (!v.parked) throw new Error('the share does not wait for its call');
    v.stopShare();
  });
  await connected(nora);
  await nora.waitForTimeout(2300);
  const measured = await nora.evaluate(() => [window.__schatter.voice.sharing, window.__schatter.voice.shareStats, window.__schatter.voice.statsTimer]);
  if (measured.some(Boolean)) throw new Error(`still measured: ${JSON.stringify(measured)}`);
  await leaveVoice(nora);
  step('a share given up while its call was away is not measured any more');

  // A server from before calls had names: only what is in another channel is surely another device.
  await phone.getByTestId('channel-Second').waitFor();
  await phone.evaluate(() => window.__schatter.voice.leave());
  await leaveVoice(ines);
  unnamed = true;
  await ines.reload();
  await joinVoice(ines);
  if (joinsOf.at(-1) !== undefined) throw new Error('a call was named to a server that knows no names');
  await breaks();
  await returns();
  await connected(ines);
  await breaks();
  await phone.getByTestId('channel-Second').dblclick();
  await connected(phone);
  await returns();
  if ((await status(ines)) !== 'idle' || (await status(phone)) !== 'connected') throw new Error(`here ${await status(ines)}, there ${await status(phone)}`);
  await ines.getByText('on another of your devices').waitFor();
  step('nor where the server cannot say whose call it is, as far as the channel tells');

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
