// A screen or a camera in several sizes: who is sent which, what a change of size looks like, and
// what becomes of a viewer whose line is slow. A real server and Chromium; the slow line is a relay
// in here that lets so many bytes a second through to one viewer and keeps the rest waiting, as a
// line does, until it has no more room for them.
//
//   node e2e/simulcast.mjs
//   node e2e/simulcast.mjs --measure   # bitrates of each size, how long a change takes, what it costs who sends
//   node e2e/simulcast.mjs --shots <dir>   # pictures of what a viewer sees of it
//
// Passes only if each viewer is sent the size their tile has use for and no other; if the sender
// makes only what is looked at; if a change of size leaves the picture moving; if who looks at a
// screen large is never shown it small on a good line, is shown it small and told why on a bad one,
// and gets the large one back by themselves; and if one can choose.

import { createSocket } from 'node:dgram';
import { mkdirSync } from 'node:fs';
import { chromium, connected, enter, microphone, startServer, step, steps, waitFor } from './common.mjs';
import { sentence } from '../client/scripts/sounds.mjs';

const at = process.argv.indexOf('--shots');
const shots = at < 0 ? null : process.argv[at + 1];
const measure = process.argv.includes('--measure');

const server = startServer(['--voice-ip', '127.0.0.1', '--name', 'Harbour', '--open']);
const browser = await chromium.launch({ args: microphone('speech.wav', sentence(-26, 1, 0.2).samples) });

const idOf = (page) => page.evaluate(() => window.__schatter.identity.pub);
const join = async (page) => {
  await page.getByTestId('channel-Lounge').dblclick();
  await connected(page);
};
const framesOf = (list, t) => list.map((f) => JSON.parse(f)).filter((f) => f.t === t);
const said = (page, t) => framesOf(page.received, t);
const asked = (page) => framesOf(page.sent, 'watch').map((f) => f.layer);

/**
 * A line between one person and the server: so many bytes a second get through to them (`rate`) and
 * from them (`up`); what is more waits up to `waits` ms, and past that is lost. Of the media sent by
 * them (`losesUp`) and to them (`losesDown`) that part is lost besides.
 */
function line() {
  const [relay, away] = [createSocket('udp4'), createSocket('udp4')];
  const state = { rate: Infinity, up: Infinity, waits: 300, port: 0, losesUp: 0, losesDown: 0 };
  let person = null;
  const pass = (rate, send) => {
    let free = 0;
    return (data) => {
      const now = performance.now();
      free = Math.max(free, now);
      if (free - now > state.waits) return;
      free += (data.length / rate()) * 1000;
      if (free - now < 1) send(data);
      else setTimeout(() => send(data), free - now);
    };
  };
  const gone = { done: false };
  // Media, and not the handshake: what is lost of that takes the call down.
  const lost = (data, part) => data[0] >> 6 === 2 && Math.random() < part;
  const up = pass(() => state.up, (data) => gone.done || lost(data, state.losesUp) || away.send(data, server.port, '127.0.0.1'));
  const down = pass(() => state.rate, (data) => gone.done || lost(data, state.losesDown) || relay.send(data, person.port, person.address));
  relay.on('message', (data, from) => ((person = from), up(data)));
  away.on('message', (data) => person && down(data));
  state.stop = () => ((gone.done = true), relay.close(), away.close());
  return new Promise((done) => relay.bind(0, '127.0.0.1', () => ((state.port = relay.address().port), done(state))));
}

/** The page takes the server to be at the end of that line. */
const through = (context, port) =>
  context.addInitScript(
    ([server, port]) => {
      const real = RTCPeerConnection.prototype.setRemoteDescription;
      RTCPeerConnection.prototype.setRemoteDescription = function (d) {
        return real.call(this, { type: d.type, sdp: d.sdp.replaceAll(` ${server} typ host`, ` ${port} typ host`) });
      };
    },
    [server.port, port],
  );

/** What a page sees in the tile: the size of the picture and how many it was shown. */
const seen = (page, tile) =>
  page.evaluate((tile) => {
    const v = document.querySelector(`[data-testid="${tile}"] video`);
    if (!v) return null;
    const q = v.getVideoPlaybackQuality();
    return { height: v.videoHeight, frames: q.totalVideoFrames, drawn: Math.round(v.getBoundingClientRect().height) };
  }, tile);

/** What the sender's encoders make now, by size: lines, pictures a second, kbit/s, ms a picture. */
const makes = async (page, kind, ms = 2000) => {
  const read = () =>
    page.evaluate(async (kind) => {
      const v = window.__schatter.voice;
      const sender = (kind === 'camera' ? v.camera.sender : v.screenVideo)?.sender;
      const out = {};
      for (const s of (await sender?.getStats())?.values() ?? []) {
        if (s.type === 'outbound-rtp') out[s.rid ?? 'h'] = { bytes: s.bytesSent, frames: s.framesEncoded, time: s.totalEncodeTime, height: s.frameHeight ?? 0, by: s.encoderImplementation };
      }
      return out;
    }, kind);
  const a = await read();
  await page.waitForTimeout(ms);
  const b = await read();
  return Object.fromEntries(
    Object.entries(b).map(([rid, s]) => {
      const frames = s.frames - (a[rid]?.frames ?? 0);
      return [
        rid,
        {
          height: s.height,
          fps: Math.round((frames * 1000) / ms),
          kbit: Math.round(((s.bytes - (a[rid]?.bytes ?? 0)) * 8) / ms),
          ms: frames ? +(((s.time - (a[rid]?.time ?? 0)) * 1000) / frames).toFixed(1) : 0,
          by: s.by,
        },
      ];
    }),
  );
};
const active = (made) => Object.keys(made).filter((rid) => made[rid].fps > 0).sort().join('');

// A camera with something on it that moves, and a page of text for a screen, as sharp as they come.
const sources = (context) =>
  context.addInitScript(() => {
    const film = (w, h, fps, draw) => {
      const canvas = document.createElement('canvas');
      canvas.width = w;
      canvas.height = h;
      const g = canvas.getContext('2d');
      let n = 0;
      const timer = setInterval(() => draw(g, w, h, n++), 1000 / fps);
      draw(g, w, h, n++);
      const stream = canvas.captureStream(fps);
      const track = stream.getVideoTracks()[0];
      const stop = track.stop.bind(track);
      track.stop = () => (clearInterval(timer), stop());
      return stream;
    };
    const real = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
    navigator.mediaDevices.getUserMedia = async (c) => {
      if (!c.video) return real(c);
      const h = c.video.height?.ideal ?? 720;
      return film(Math.round((h * 16) / 9), h, 30, (g, w, h, n) => {
        g.fillStyle = '#7d9a86';
        g.fillRect(0, 0, w, h);
        g.fillStyle = '#39424e';
        g.beginPath();
        g.ellipse(w / 2 + (w / 40) * Math.sin(n / 9), h * 1.1, w / 4, h / 2.4, 0, 0, 7);
        g.fill();
        g.fillStyle = '#d2a37f';
        g.beginPath();
        g.ellipse(w / 2 + (w / 30) * Math.sin(n / 9), h * 0.45, w / 11, h / 4.6, 0, 0, 7);
        g.fill();
        g.fillStyle = '#333';
        for (const d of [-1, 1]) g.fillRect(w / 2 + (w / 30) * Math.sin(n / 9) + (d * w) / 30 - w / 200, h * 0.42, w / 100, h / 60);
      });
    };
    window.__text = async () =>
      film(1920, 1080, 30, (g, w, h, n) => {
        const code = ['fn main() {', '    let harbour = Harbour::new("Lounge");', '    for boat in harbour.boats() {', '        println!("{} at {}", boat.name, boat.berth);', '    }', '}'];
        g.fillStyle = '#f7f4ec';
        g.fillRect(0, 0, w, h);
        g.fillStyle = '#26312c';
        g.font = '26px ui-monospace, monospace';
        // A page that is scrolled a little now and then, as one that is read; or `__busy`, quickly.
        const top = (window.__top = (window.__top ?? 0) + (n % (window.__busy ? 3 : 45) === 0));
        for (let y = 0; y < 30; y++) g.fillText(`${String(top + y).padStart(4)}  ${code[(top + y) % code.length]}`, 60, 60 + y * 35);
        g.fillRect(60 + ((n * 4) % 900), 1040, 14, 26);
      });
  });

const people = [];
const someone = async (name, url, size, slow) => {
  const context = await browser.newContext({ viewport: size, colorScheme: 'dark' });
  await sources(context);
  if (slow) await through(context, slow.port);
  const page = await enter(context, name, url);
  // In the place of the screen every test is given (common.mjs).
  await page.evaluate(() => void (navigator.mediaDevices.getDisplayMedia = window.__text));
  people.push(context);
  return page;
};
const settings = (page, change) =>
  page.evaluate((change) => {
    const s = window.__schatter.settings;
    Object.assign(s.data, change);
    s.save();
  }, change);
const shareScreen = async (page) => {
  await page.getByTestId('screen-share').click();
  await page.getByTestId('screen-share-detail').click();
};
const cameraOn = async (page) => {
  await settings(page, { cameraPreview: false });
  await page.getByTestId('camera-button').click();
  await waitFor('the camera', () => page.evaluate(() => window.__schatter.voice.camera.on));
};

const LARGE = { width: 1500, height: 1000 };
/** A camera alone is as wide as this window, which makes it a middling one. */
const SMALL = { width: 560, height: 420 };

async function checks(base, claim) {
  const [slow, own] = [await line(), await line()];
  const mo = await someone('Mo', claim, { width: 1000, height: 700 }, own);
  const olivia = await someone('Olivia', base, LARGE, slow);
  const ada = await someone('Ada', base, LARGE);
  const m = await idOf(mo);
  for (const page of [mo, olivia, ada]) await join(page);
  await ada.setViewportSize(SMALL);

  // --- a camera ---------------------------------------------------------------------------------
  await cameraOn(mo);
  await waitFor('the three sizes to be offered', () => said(mo, 'voice_offer').some((f) => f.sdp.includes('a=simulcast:recv l;m;h')));
  await waitFor('the word on what is looked at', () => said(mo, 'layers_wanted').length > 0);
  await waitFor('one size to be made', async () => active(await makes(mo, 'camera', 1000)) === 'h');
  step('nobody watches: one size is made, as without the others');

  const tile = `camera-tile-${m}`;
  await olivia.getByTestId(`camera-watch-${m}`).click();
  await waitFor('the large picture', async () => (await seen(olivia, tile))?.height === 720);
  await ada.getByTestId(`camera-watch-${m}`).click();
  await waitFor('the smaller picture', async () => [180, 360].includes((await seen(ada, tile))?.height));
  await ada.waitForTimeout(1500);
  const small = (await seen(ada, tile)).height;
  if (said(olivia, 'layer_shown').some((f) => f.layer !== 'h')) throw new Error('who looks large was sent another size');
  const both = active(await makes(mo, 'camera'));
  if (both !== (small === 180 ? 'hl' : 'hm')) throw new Error(`made: ${both}`);
  step(`each viewer is sent the size of their tile (720 and ${small} lines), and only those two are made`);

  // Larger: the picture goes on moving until the other is there, and after it.
  await ada.setViewportSize(LARGE);
  const from = Date.now();
  let last = (await seen(ada, tile)).frames;
  let still = Date.now();
  let longest = 0;
  await waitFor('the large picture after the window grew', async () => {
    const now = await seen(ada, tile);
    if (now.frames > last) (longest = Math.max(longest, Date.now() - still)), (still = Date.now()), (last = now.frames);
    return now.height === 720;
  });
  const took = Date.now() - from;
  await ada.waitForTimeout(1000);
  if ((await seen(ada, tile)).frames <= last) throw new Error('the picture stands after the change');
  if (longest > 1500) throw new Error(`the picture stood for ${longest} ms`);
  await waitFor('the small one to be made no more', async () => active(await makes(mo, 'camera', 1000)) === 'h', 25000);
  step(`a tile that grows gets the large one (after ${took} ms, never still for more than ${longest}), and the small one is made no more`);

  // Chosen: small stays small, however large the tile.
  await ada.getByTestId(`camera-size-${m}`).selectOption('small');
  await waitFor('the small picture', async () => (await seen(ada, tile)).height === 180);
  await ada.waitForTimeout(2500);
  if (await ada.getByTestId(`camera-small-${m}`).count()) throw new Error('what one chose is explained as if it were a fault');
  await ada.getByTestId(`camera-size-${m}`).selectOption('auto');
  await waitFor('the large picture again', async () => (await seen(ada, tile)).height === 720);
  step('one can choose the small one, and go back');
  await ada.getByTestId(`camera-watch-${m}`).click();
  await olivia.getByTestId(`camera-watch-${m}`).click();
  await mo.getByTestId('camera-button').click();
  await waitFor('the camera to be off', () => olivia.getByTestId(tile).count().then((n) => n === 0));

  // --- a screen of text ---------------------------------------------------------------------------
  await shareScreen(mo);
  await waitFor('two sizes to be offered', () => said(mo, 'voice_offer').some((f) => f.sdp.includes('a=simulcast:recv l;h')));
  const screen = `screen-tile-${m}`;
  olivia.received.length = olivia.sent.length = 0;
  // Every height the picture has from its first on.
  const heights = (page) =>
    page.evaluate((id) => {
      window.heights = [];
      const look = () => {
        const v = document.querySelector(`[data-testid="${id}"] video`);
        if (v?.videoHeight && window.heights.at(-1) !== v.videoHeight) window.heights.push(v.videoHeight);
        requestAnimationFrame(look);
      };
      look();
    }, screen);
  await heights(olivia);
  await ada.setViewportSize(LARGE);
  await ada.getByTestId(`screen-watch-${m}`).click();
  await ada.mouse.move(700, 500);
  await waitFor('the screen', async () => (await seen(ada, screen))?.height === 1080, 40000);
  // The small one runs beside it, so that it could be sent by mistake.
  await ada.locator(`[data-testid="screen-size-${m}"]`).selectOption('small');
  await waitFor('the small screen', async () => (await seen(ada, screen)).height === 540);
  await olivia.getByTestId(`screen-watch-${m}`).click();
  await olivia.mouse.move(700, 500);
  await waitFor('the screen, large', async () => (await seen(olivia, screen))?.height === 1080, 40000);
  await olivia.waitForTimeout(3000);
  const shown = await olivia.evaluate(() => window.heights);
  if (shown.join() !== '1080') throw new Error(`who looks at a text large saw it ${shown} lines high`);
  const made = await makes(mo, 'screen');
  if (made.l.fps > 17) throw new Error(`pictures a second: ${JSON.stringify(made)}`);
  step('who looks at a screen large is sent the large one from the first picture on, whoever else looks at the small one');

  // --- a slow line ----------------------------------------------------------------------------------
  // Too short for the large one, which is given much to show, and wide enough for the small one.
  await mo.evaluate(() => void (window.__busy = true));
  slow.rate = 90_000;
  const began = Date.now();
  await olivia.getByTestId(`screen-small-${m}`).waitFor({ timeout: 30000 });
  await waitFor('the small screen on a slow line', async () => (await seen(olivia, screen)).height === 540, 20000);
  const fell = Date.now() - began;
  await waitFor('the reason', async () => /connection/i.test(await olivia.getByTestId(`screen-small-${m}`).textContent({ timeout: 500 }).catch(() => '')), 20000);
  // It goes on arriving there: not one picture now and then.
  await olivia.waitForTimeout(4000);
  const before = await seen(olivia, screen);
  const sent = (await makes(mo, 'screen', 3000)).l.fps * 3;
  const came = (await seen(olivia, screen)).frames - before.frames;
  if (came < sent * 0.6) throw new Error(`${came} of ${sent} pictures in three seconds on the slow line`);
  step(`on a slow line it becomes the small one (after ${fell} ms), which arrives, and the viewer is told why`);

  // One who wants it all the same.
  await olivia.mouse.move(690, 480);
  await olivia.getByTestId(`screen-size-${m}`).selectOption('large');
  await waitFor('the large one to be asked for', () => asked(olivia).at(-1) === 'h');
  await olivia.waitForTimeout(3000);
  if (asked(olivia).at(-1) !== 'h') throw new Error('the line had its way with what was chosen');
  await olivia.getByTestId(`screen-size-${m}`).selectOption('auto');
  await waitFor('the small one to be asked for again', () => asked(olivia).at(-1) === 'l');
  await waitFor('the small screen again', async () => (await seen(olivia, screen)).height === 540, 30000);
  step('one can have the large one all the same');

  await mo.evaluate(() => void (window.__busy = false));
  slow.rate = Infinity;
  const better = Date.now();
  await waitFor('the large screen on a line that is good again', async () => (await seen(olivia, screen)).height === 1080, 60000);
  await olivia.getByTestId(`screen-small-${m}`).waitFor({ state: 'detached' });
  step(`once the line is good again the large one comes back by itself (after ${Math.round((Date.now() - better) / 1000)} s)`);

  // --- packets lost, at either end ----------------------------------------------------------------------
  // On the way from the sender: nothing of that is Olivia's line, though it is missing in her picture.
  olivia.sent.length = 0;
  own.losesUp = 0.3;
  for (let i = 0; i < 40; i++) {
    await olivia.waitForTimeout(500);
    const words = await olivia.getByTestId(`screen-small-${m}`).textContent({ timeout: 100 }).catch(() => '');
    if (/your connection/i.test(words)) throw new Error('what the sender lost is taken for a slow line of who watches');
  }
  if (asked(olivia).length) throw new Error(`what the sender lost made who watches ask for ${asked(olivia)}`);
  own.losesUp = 0;
  // On the way to her: it is.
  slow.losesDown = 0.2;
  await waitFor('the small one to be asked for', () => asked(olivia).includes('l'), 20000);
  await waitFor('the reason', async () => /your connection/i.test(await olivia.getByTestId(`screen-small-${m}`).textContent({ timeout: 500 }).catch(() => '')), 20000);
  await waitFor('the small screen on a line that loses', async () => (await seen(olivia, screen)).height === 540, 30000);
  slow.losesDown = 0;
  await waitFor('the large screen again', async () => (await seen(olivia, screen)).height === 1080, 90000);
  step('packets lost on the way from the sender are no slow line of who watches; those on the way to them are');

  // --- a slow line at the sender's end ----------------------------------------------------------------
  await waitFor('both to be made', async () => active(await makes(mo, 'screen', 1500)) === 'hl');
  own.up = 170_000;
  await waitFor('the small one to make way', async () => active(await makes(mo, 'screen', 1500)) === 'h', 60000);
  await waitFor('everyone to be sent the large one', async () => (await seen(olivia, screen)).height === 1080 && (await seen(ada, screen)).height === 1080, 40000);
  const [had, hers] = [await seen(olivia, screen), await seen(ada, screen)];
  await olivia.waitForTimeout(5000);
  for (const [page, then] of [[olivia, had], [ada, hers]]) {
    const now = await seen(page, screen);
    if (now.height !== 1080 || now.frames <= then.frames) throw new Error(`on the sender's slow line: ${JSON.stringify([then, now])}`);
  }
  await waitFor('Ada, who chose the small one, to be told', async () => /only the large/i.test(await ada.getByTestId(`screen-small-${m}`).textContent({ timeout: 500 }).catch(() => '')), 20000);
  step('where the sender\'s own line is too short for both, the small one makes way and the text stays sharp, and who chose it is told');
  for (const l of [slow, own]) l.stop();
}

/** A server that passes on little of a camera: all three sizes are made, and stay within that. */
async function little() {
  const server = startServer(['--voice-ip', '127.0.0.1', '--name', 'Pond', '--open', '--camera-max-mbit', '0.5']);
  try {
    const claim = await waitFor('the claim link', () => server.log.match(/https?:\/\/\S+#claim=\S+/)?.[0]);
    const base = claim.split('#')[0];
    const mo = await someone('Mo', claim, { width: 1000, height: 700 });
    const m = await idOf(mo);
    const viewers = [];
    for (const name of ['Olivia', 'Ada', 'Ben']) viewers.push(await someone(name, base, LARGE));
    for (const page of [mo, ...viewers]) await join(page);
    await cameraOn(mo);
    for (const [i, page] of viewers.entries()) {
      await page.getByTestId(`camera-watch-${m}`).click();
      // Whatever their tiles: one of each size.
      await page.evaluate(([user, layer]) => {
        const { voice } = window.__schatter;
        voice.sizes.ask = () => {};
        voice.conn.send({ t: 'watch', user, kind: 'camera', on: true, layer });
      }, [m, 'hml'[i]]);
    }
    await waitFor('all three to be made', async () => active(await makes(mo, 'camera', 1500)) === 'hlm', 60000);
    const most = await mo.evaluate(() => window.__schatter.voice.camera.sender.sender.getParameters().encodings.reduce((n, e) => n + (e.active ? e.maxBitrate : 0), 0));
    if (most > 500_000) throw new Error(`${most} bit/s where the server passes on 500000`);
    const tile = `camera-tile-${m}`;
    await waitFor('each to be sent theirs', async () => {
      const heights = await Promise.all(viewers.map(async (page) => (await seen(page, tile))?.height ?? 0));
      return heights[0] > heights[1] && heights[1] > heights[2] && heights[2] > 0;
    }, 40000);
    step(`where the server passes on little, all three sizes stay within that (${Math.round(most / 1000)} kbit/s)`);

    // A browser that answers the offer without sizes sends its picture as it is, and knows it.
    await mo.getByTestId('camera-button').click();
    await mo.evaluate(() => {
      const real = RTCPeerConnection.prototype.setRemoteDescription;
      RTCPeerConnection.prototype.setRemoteDescription = function (d) {
        return real.call(this, { type: d.type, sdp: d.sdp.split('\r\n').filter((l) => !/^a=(simulcast|rid):/.test(l)).join('\r\n') });
      };
    });
    await shareScreen(mo);
    const screen = `screen-tile-${m}`;
    await viewers[0].getByTestId(`screen-watch-${m}`).click();
    await viewers[0].evaluate((user) => window.__schatter.voice.conn.send({ t: 'watch', user, kind: 'screen', on: true, layer: 'l' }), m);
    await waitFor('the screen', async () => (await seen(viewers[0], screen))?.height === 1080, 40000);
    await waitFor('the word on what is looked at', () => said(mo, 'layers_wanted').at(-1)?.layers.join('') === 'l', 20000);
    await waitFor('what the share sends', () => mo.evaluate(() => window.__schatter.voice.shareStats));
    await mo.waitForTimeout(2500);
    const stats = await mo.evaluate(() => window.__schatter.voice.shareStats);
    if (stats.small || stats.height !== 1080) throw new Error(`a share in one size says ${JSON.stringify(stats)}`);
    step('a browser that knows no sizes sends its screen as it is, and does not say that it is small');
  } finally {
    server.stop();
  }
}

// ------------------------------------------------------------------------------------------ numbers

async function numbers(base, claim) {
  const mo = await someone('Mo', claim, { width: 1000, height: 700 });
  const m = await idOf(mo);
  const viewers = [];
  for (const name of ['Olivia', 'Ada', 'Ben']) viewers.push(await someone(name, base, LARGE));
  for (const page of [mo, ...viewers]) await join(page);
  await cameraOn(mo);
  const tile = `camera-tile-${m}`;
  const choose = (page, kind, layer) => page.evaluate(([kind, user, c]) => window.__schatter.voice.sizes.choose(kind, user, c), [kind, m, layer]);
  const table = (what, made) => console.log(what.padEnd(34), Object.entries(made).filter(([, s]) => s.fps).map(([rid, s]) => `${rid}: ${s.height}p ${s.fps} fps ${s.kbit} kbit/s ${s.ms} ms`).join('  |  '));
  for (const page of viewers) await page.getByTestId(`camera-watch-${m}`).click();
  await waitFor('the picture', async () => (await seen(viewers[0], tile))?.height === 720);
  await mo.waitForTimeout(12000);
  table('camera, all look large', await makes(mo, 'camera', 5000));
  await choose(viewers[1], 'camera', 'small');
  await mo.waitForTimeout(3000);
  table('camera, one looks small', await makes(mo, 'camera', 5000));
  await viewers[2].evaluate((user) => window.__schatter.voice.conn.send({ t: 'watch', user, kind: 'camera', on: true, layer: 'm' }), m);
  await mo.waitForTimeout(3000);
  table('camera, all three sizes', await makes(mo, 'camera', 5000));
  // How long from the wish to the picture in the other size, six times each way.
  const change = async (kind, tile, low, high) => {
    const page = viewers[1];
    const times = { up: [], down: [] };
    for (let i = 0; i < 6; i++) {
      for (const [way, choice, height] of [['up', 'large', high], ['down', 'small', low]]) {
        const began = await page.evaluate(
          ([kind, user, choice, tile, height, low]) =>
            new Promise((done) => {
              const from = performance.now();
              setTimeout(done, 60_000, Infinity);
              window.__schatter.voice.sizes.choose(kind, user, choice);
              const v = document.querySelector(`[data-testid="${tile}"] video`);
              const look = () => ((height > low ? v.videoHeight > low * 1.4 : v.videoHeight <= low) ? done(performance.now() - from) : v.requestVideoFrameCallback(look));
              look();
            }),
          [kind, m, choice, tile, height, low],
        );
        times[way].push(Math.round(began));
        // Whole pictures for a change are rationed: eight seconds at most.
        await page.waitForTimeout(8500);
      }
    }
    const mid = (l) => [...l].sort((a, b) => a - b)[l.length >> 1];
    console.log(`${kind}: to the large one ${mid(times.up)} ms (${Math.max(...times.up)} at most), to the small one ${mid(times.down)} ms (${Math.max(...times.down)})`);
  };
  await change('camera', tile, 180, 720);
  for (const page of viewers) await page.getByTestId(`camera-watch-${m}`).click();
  await mo.getByTestId('camera-button').click();
  await shareScreen(mo);
  for (const page of viewers) {
    await page.getByTestId(`screen-watch-${m}`).click();
    await page.mouse.move(700, 500);
  }
  await waitFor('the screen', async () => (await seen(viewers[0], `screen-tile-${m}`))?.height === 1080);
  await mo.waitForTimeout(12000);
  table('screen of text, all look large', await makes(mo, 'screen', 8000));
  await choose(viewers[1], 'screen', 'small');
  await mo.waitForTimeout(4000);
  table('screen of text, one looks small', await makes(mo, 'screen', 8000));
  await change('screen', `screen-tile-${m}`, 540, 1080);
}

// ----------------------------------------------------------------------------------------- pictures

async function pictures(base, claim) {
  mkdirSync(shots, { recursive: true });
  const mo = await someone('Mo', claim, { width: 1000, height: 700 });
  const olivia = await someone('Olivia', base, { width: 1360, height: 860 });
  const m = await idOf(mo);
  for (const page of [mo, olivia]) await join(page);
  const shot = (name) => olivia.screenshot({ path: `${shots}/web-${name}.png` });
  const looks = async (name, tile) => {
    for (const [language, theme, size, called] of [
      ['en', 'moss-dark', { width: 1360, height: 860 }, 'dark-en'],
      ['de', 'moss-light', { width: 820, height: 760 }, 'light-de-narrow'],
      ['de', 'moss-light', { width: 390, height: 844 }, 'light-de-phone'],
    ]) {
      await settings(olivia, { language, theme });
      await olivia.setViewportSize(size);
      await olivia.waitForTimeout(700);
      const box = await olivia.getByTestId(tile).boundingBox();
      await olivia.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
      await olivia.waitForTimeout(400);
      await shot(`${name}-${called}`);
    }
    await settings(olivia, { language: 'en', theme: 'moss-dark' });
    await olivia.setViewportSize({ width: 1360, height: 860 });
  };
  await cameraOn(mo);
  await olivia.getByTestId(`camera-watch-${m}`).click();
  await waitFor('the choice', () => olivia.getByTestId(`camera-size-${m}`).count());
  await looks('camera-choice', `camera-tile-${m}`);
  // What `checks` waits for on a slow line, said here at once.
  await olivia.evaluate((m) => ((window.__schatter.voice.sizes.explain = () => {}), (window.__schatter.voice.sizes.why[`camera:${m}`] = 'line')), m);
  await looks('camera-slow-line', `camera-tile-${m}`);
  await olivia.getByTestId(`camera-watch-${m}`).click();
  await mo.getByTestId('camera-button').click();
  await shareScreen(mo);
  await olivia.getByTestId(`screen-watch-${m}`).click();
  await waitFor('the screen', async () => (await seen(olivia, `screen-tile-${m}`))?.height > 0);
  await waitFor('the choice', () => olivia.getByTestId(`screen-size-${m}`).count());
  await looks('screen-choice', `screen-tile-${m}`);
  await olivia.evaluate((m) => (window.__schatter.voice.sizes.why[`screen:${m}`] = 'line'), m);
  await looks('screen-slow-line', `screen-tile-${m}`);
  await olivia.evaluate((m) => (window.__schatter.voice.sizes.why[`screen:${m}`] = 'sender'), m);
  await looks('screen-sender', `screen-tile-${m}`);
  await olivia.evaluate((m) => (window.__schatter.voice.sizes.why[`screen:${m}`] = 'large'), m);
  await looks('screen-only-large', `screen-tile-${m}`);
  console.log(`pictures in ${shots}`);
}

/** For a run that failed: what each page was told and asked for last, and what it sends and is sent. */
async function told() {
  for (const page of people.flatMap((context) => context.pages())) {
    const last = (list, t) => framesOf(list, t).slice(-6).map(({ kind, layer, layers }) => [kind, layer, layers?.join('')].filter(Boolean).join(' '));
    console.error('\nwanted of it:', last(page.received, 'layers_wanted'), 'shown:', last(page.received, 'layer_shown'), 'asked for:', last(page.sent, 'watch'));
    const now = await page.evaluate(async () => {
      const { voice } = window.__schatter;
      const out = [JSON.stringify({ why: voice.sizes.why, line: voice.sizes.line })];
      for (const s of (await voice.pc?.getStats())?.values() ?? []) {
        if (s.type === 'outbound-rtp' && s.kind === 'video') out.push(`sends ${s.rid} ${s.active} ${s.frameHeight}p ${s.framesPerSecond} fps, ${s.targetBitrate} bit/s, less for ${s.qualityLimitationReason}, asked for ${s.pliCount} whole, made ${s.keyFramesEncoded}`);
        if (s.type === 'inbound-rtp' && s.kind === 'video') out.push(`gets ${s.frameHeight}p ${s.framesPerSecond} fps, lost ${s.packetsLost}, asked for ${s.pliCount} whole`);
        if (s.type === 'candidate-pair' && s.nominated) out.push(`line ${s.availableOutgoingBitrate} bit/s, ${s.currentRoundTripTime} s`);
      }
      return out;
    }).catch((err) => [String(err)]);
    console.error(now.join('\n'));
  }
}

let failed = false;
try {
  const claim = await waitFor('the claim link', () => server.log.match(/https?:\/\/\S+#claim=\S+/)?.[0]);
  await (shots ? pictures : measure ? numbers : checks)(claim.split('#')[0], claim);
  if (!shots && !measure) {
    for (const context of people.splice(0)) await context.close();
    await little();
  }
  if (!shots && !measure) console.log(`\n${steps.length} steps passed.`);
} catch (err) {
  failed = true;
  console.error(`\nFailed after ${steps.length} steps.`);
  console.error(err);
  await told();
  console.error(server.log.split('\n').slice(-10).join('\n'));
} finally {
  await browser.close();
  server.stop();
}
process.exit(failed ? 1 : 0);
