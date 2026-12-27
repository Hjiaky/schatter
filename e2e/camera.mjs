// Cameras: what the others see of one, when, and what it costs. A real server and Chromium with
// the camera it makes up.
//
//   node e2e/camera.mjs
//   node e2e/camera.mjs --shots <dir>   # pictures of the stage with 1, 2, 5 and 9 people instead
//
// Passes only if a camera is looked at before anything of it is sent and is let go of when the
// person decides against it; if everyone in the call then sees a still, and nobody is sent the
// picture itself before they ask; if a second press ends that; if a camera and a screen of the
// same person run side by side; if a watcher in another codec is sent one they can show; if the
// camera goes off with the call, with a moderator's mute, and never comes on by itself, not in
// another channel joined while the call was being made anew either; if it can be turned off while it
// waits for that; if the question shows the camera chosen last, whatever became of the one before;
// if one that is only looked at stops with the window out of sight; if one that is exchanged as the
// call breaks goes on; and if the bound on how many are watched is told and kept.
//
// Needs the same as e2e/smoke.mjs: `pnpm --dir client build` and `cargo build`.

import { mkdirSync, rmSync } from 'node:fs';
import { sentence } from '../client/scripts/sounds.mjs';
import { chromium, connected, enter, microphone, soundDir, startServer, step, steps, waitFor } from './common.mjs';

const shots = process.argv.includes('--shots') ? process.argv[process.argv.indexOf('--shots') + 1] : null;
const speech = microphone('speech.wav', sentence(-26, 1, 0.2).samples);
const server = startServer(['--name', 'Cameras']);
let browser;

// Every camera track the page was handed, to ask later which still run.
const trackCameras = (context) =>
  context.addInitScript(() => {
    window.__cameras = [];
    const real = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
    // `__opens(constraints)`, where a step sets it, is waited for first, and may refuse.
    navigator.mediaDevices.getUserMedia = async (c) => {
      if (c.video) await window.__opens?.(c.video);
      const s = await real(c);
      window.__cameras.push(...s.getVideoTracks());
      return s;
    };
  });
const running = (page) => page.evaluate(() => window.__cameras.filter((t) => t.readyState === 'live').length);
const idOf = (page) => page.evaluate(() => window.__schatter.identity.pub);
const join = async (page) => {
  await page.getByTestId('channel-Lounge').dblclick();
  await connected(page);
};
const sentOf = (page, t) => page.sent.filter((f) => f.includes(`"t":"${t}"`)).map((f) => JSON.parse(f));
const camera = (page) => page.getByTestId('camera-button');
const turnOn = async (page) => {
  await camera(page).click();
  await page.getByTestId('camera-go').click();
};
/** Bytes of video this page was sent, counted by the browser. */
const videoBytes = (page) =>
  page.evaluate(async () => {
    let bytes = 0;
    for (const s of (await window.__schatter.voice.pc.getStats()).values()) if (s.type === 'inbound-rtp' && s.kind === 'video') bytes += s.bytesReceived;
    return bytes;
  });
/** Whether the live picture of `id` moves: the video element has a size and its clock runs. */
const moves = async (page, id) => {
  const read = () =>
    page.getByTestId(`camera-tile-${id}`).evaluate((tile) => {
      const v = tile.querySelector('video');
      return v ? { width: v.videoWidth, frames: v.getVideoPlaybackQuality().totalVideoFrames } : null;
    });
  const before = await read();
  await page.waitForTimeout(400);
  const after = await read();
  return !!before && !!after && after.width > 0 && after.frames > before.frames;
};

async function checks(claim) {
  // Everyone but the first comes by a link: more than join an open server from one address in an hour.
  let base = '';
  const contexts = [];
  const someone = async (name, url = base) => {
    const context = await browser.newContext();
    contexts.push(context);
    await trackCameras(context);
    return enter(context, name, url);
  };
  const olivia = await someone('Olivia', claim);
  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-invite').click();
  await olivia.getByTestId('invite-uses').selectOption('0');
  await olivia.getByTestId('invite-create').click();
  base = await waitFor('an invite link', async () => {
    const v = await olivia.getByTestId('invite-link').inputValue();
    return v.includes('#invite=') ? v : null;
  });
  await olivia.keyboard.press('Escape');
  const mo = await someone('Mo');
  const ada = await someone('Ada');
  const [o, m] = [await idOf(olivia), await idOf(mo)];
  for (const page of [olivia, mo]) await join(page);

  // Looked at, and decided against: nothing was sent, nothing runs.
  await camera(mo).click();
  await mo.getByTestId('camera-stills-hint').waitFor();
  await waitFor('the picture to look at', () => mo.getByTestId('camera-own-picture').evaluate((v) => v.videoWidth > 0).catch(() => false));
  if ((await running(mo)) !== 1) throw new Error('no camera runs while it is looked at');
  if (sentOf(mo, 'camera_start').length) throw new Error('the camera went on while it was only looked at');
  await mo.keyboard.press('Escape');
  await waitFor('the camera to be let go of', async () => (await running(mo)) === 0);
  if (sentOf(mo, 'camera_start').length) throw new Error('the camera went on after a no');
  step('a camera is looked at before anything is sent, and let go of after a no');

  // On: a still for everyone in the call and nobody else, no video for anyone.
  await turnOn(mo);
  await mo.locator('[data-testid="camera-button"][aria-pressed="true"]').waitFor();
  await olivia.getByTestId(`camera-still-${m}`).waitFor();
  const size = await olivia.getByTestId(`camera-still-${m}`).evaluate((i) => i.decode().then(() => [i.naturalWidth, i.naturalHeight]));
  if (Math.max(...size) > 320) throw new Error(`a still of ${size}`);
  const mirrored = await mo.getByTestId(`camera-tile-${m}`).locator('video').evaluate((v) => getComputedStyle(v).transform);
  if (!mirrored.startsWith('matrix(-1')) throw new Error(`one's own picture is no mirror: ${mirrored}`);
  await olivia.waitForTimeout(1000);
  if ((await videoBytes(olivia)) !== 0) throw new Error('video was sent to someone who did not ask');
  await ada.getByTestId(`camera-on-${m}`).waitFor();
  if (ada.received.some((f) => f.includes('"t":"camera_snap"'))) throw new Error('a still reached someone who is not in the call');
  step('everyone in the call sees a still, nobody is sent the picture unasked');

  // Whoever joins later is shown the still at once, not after half a minute.
  await join(ada);
  await ada.getByTestId(`camera-still-${m}`).waitFor({ timeout: 5000 });
  step('who joins later sees the still that is there');

  // Live on a press, a still again on the next; the track stays, so the second time asks for no new offer.
  await olivia.getByTestId(`camera-watch-${m}`).click();
  await waitFor('the picture to move', () => moves(olivia, m));
  await mo.getByTestId(`camera-viewers-${m}`).waitFor();
  await olivia.getByTestId(`camera-watch-${m}`).click();
  await olivia.getByTestId(`camera-still-${m}`).waitFor();
  await waitFor('nobody to watch', async () => (await mo.getByTestId(`camera-viewers-${m}`).count()) === 0);
  await olivia.waitForTimeout(500);
  const after = await videoBytes(olivia);
  await olivia.waitForTimeout(1000);
  if ((await videoBytes(olivia)) !== after) throw new Error('video still comes after it was closed');
  const offers = olivia.received.filter((f) => f.includes('"t":"voice_offer"')).length;
  await olivia.getByTestId(`camera-toggle-${m}`).click();
  await waitFor('the picture to move again', () => moves(olivia, m));
  if (olivia.received.filter((f) => f.includes('"t":"voice_offer"')).length !== offers) throw new Error('watching again took a new offer');
  step('a press shows it live, the next goes back to the still, and again');

  // A screen next to it, and a watcher of both.
  await mo.getByTestId('screen-share').click();
  await mo.getByTestId('screen-share-motion').click();
  await olivia.getByTestId(`screen-watch-${m}`).click();
  // Off the list, where a card would open under it.
  await olivia.mouse.move(900, 600);
  await waitFor('the screen', () => olivia.getByTestId(`screen-tile-${m}`).locator('video').evaluate((v) => v.videoWidth > 0));
  // (A moment for a machine that is busy starting the second picture.)
  await waitFor('the camera to go on beside the screen', () => moves(olivia, m), 5000);
  await mo.getByTestId('screen-share').click();
  await olivia.getByTestId(`screen-tile-${m}`).waitFor({ state: 'detached' });
  await waitFor('the camera to go on without the screen', () => moves(olivia, m), 5000);
  step('a camera and a screen of one person run side by side');

  // Another size while it runs: one camera at a time, and the watcher sees it go on.
  await mo.evaluate(() => {
    const v = window.__schatter.voice;
    v.settings.data.cameraRes = '360';
    return v.camera.refresh();
  });
  const before = sentOf(mo, 'camera_start').length;
  await waitFor('the smaller picture', () => olivia.getByTestId(`camera-tile-${m}`).locator('video').evaluate((v) => v.videoHeight > 0 && v.videoHeight <= 360));
  if ((await running(mo)) !== 1) throw new Error(`${await running(mo)} cameras run after a change of its size`);
  step('a change of its size reaches who watches, and leaves one camera running');

  // A viewer who cannot show the codec: the camera starts again in one they can.
  if (before !== 2) throw new Error(`${before} starts: a picture worth other sizes is started again, once`);
  await mo.evaluate(() => {
    const c = window.__schatter.voice.camera;
    c.onCodecs(['VP8']);
  });
  await waitFor('the camera to be started again', () => sentOf(mo, 'camera_start').length === before + 1);
  await waitFor('the picture after that', () => moves(olivia, m));
  if (await olivia.evaluate((m) => !window.__schatter.voice.camera.watching[m], m)) throw new Error('the watcher was lost');
  step('a camera started again in another codec keeps who watches');

  // No more than the server lets one watch.
  await olivia.evaluate(() => (window.__schatter.voice.conn.info.limits.watched = 1));
  await turnOn(ada);
  const a = await idOf(ada);
  await olivia.getByTestId(`camera-watch-${a}`).click();
  await waitFor('the bound to be said', () => olivia.evaluate(() => window.__schatter.voice.notice?.includes('1')));
  if (sentOf(olivia, 'watch').some((f) => f.user === a)) throw new Error('more was asked for than can be watched');
  step('how many can be watched is told and kept');

  // Muted by a moderator: off, and no camera runs for nobody.
  await olivia.evaluate((m) => window.__schatter.voice.conn.voiceMute(m, true), m);
  await waitFor('the camera to go off', async () => (await running(mo)) === 0);
  await olivia.getByTestId(`camera-tile-${m}`).waitFor({ state: 'detached' });
  if (!(await camera(mo).isDisabled())) throw new Error('the button is one for somebody muted by a moderator');
  await olivia.evaluate((m) => window.__schatter.voice.conn.voiceMute(m, false), m);
  await waitFor('the button to be back', async () => !(await camera(mo).isDisabled()));
  if ((await running(mo)) !== 0) throw new Error('the camera came on by itself');
  step('a moderator ends it, and it does not come back by itself');

  // The call ends, and the next begins without one.
  await ada.getByTestId('voice-leave').click();
  await waitFor('the camera to go off with the call', async () => (await running(ada)) === 0);
  await join(ada);
  await ada.waitForTimeout(500);
  if ((await running(ada)) !== 0 || (await ada.evaluate(() => window.__schatter.voice.camera.on))) throw new Error('the next call began with the camera on');
  step('leaving turns it off, and joining does not turn it on');

  // The connection is made anew under a camera that runs: it goes on, and so does watching it.
  await turnOn(mo);
  await olivia.evaluate(() => (window.__schatter.voice.conn.info.limits.watched = 9));
  await olivia.getByTestId(`camera-watch-${m}`).click();
  await waitFor('the picture', () => moves(olivia, m));
  const starts = sentOf(mo, 'camera_start').length;
  const anew = async (page) => {
    await page.evaluate(() => void window.__schatter.voice.recover(true, 'test'));
    await connected(page);
  };
  await anew(olivia);
  await waitFor('the picture after a new connection', () => moves(olivia, m), 20000);
  // Of the one who shows it: to the others it is another camera, and asked for again, as a screen is.
  await anew(mo);
  await waitFor('the camera to go on', () => sentOf(mo, 'camera_start').length === starts + 1);
  if ((await running(mo)) !== 1) throw new Error(`${await running(mo)} cameras run after a new connection`);
  await olivia.locator(`[data-testid="camera-tile-${m}"][data-live="false"]`).waitFor();
  await olivia.getByTestId(`camera-watch-${m}`).click();
  await waitFor('the picture of the camera that went on', () => moves(olivia, m), 20000);
  step('a connection that is made anew carries on with the camera and who watches it');

  // While it is made anew the camera runs: the button says so, and turns it off. So does the screen's.
  // (What the server says of the call is held back meanwhile.)
  const waiting = async (page) => {
    await page.evaluate(() => {
      const v = window.__schatter.voice;
      window.__held = [];
      for (const what of ['onAnswer', 'onOffer']) v[what] = (...said) => window.__held.push([what, said]);
      void v.recover(true, 'test');
    });
    await page.locator('[data-testid="voice-panel"][data-status="connecting"]').waitFor();
  };
  const back = async (page) => {
    await waitFor('the answer', () => page.evaluate(() => window.__held.some(([what]) => what === 'onAnswer')));
    // First one of the call before, which was on its way when that was left: it is no part of this.
    const late = page.received.filter((f) => f.startsWith('{"t":"voice_offer"')).map((f) => JSON.parse(f).sdp)[0];
    await page.evaluate((late) => {
      const v = window.__schatter.voice;
      delete v.onAnswer;
      delete v.onOffer;
      v.onOffer(v.conn, late);
      for (const [what, said] of window.__held) v[what](...said);
    }, late);
  };
  await mo.getByTestId('screen-share').click();
  await mo.getByTestId('screen-share-motion').click();
  await waitFor('the screen to be told', () => olivia.getByTestId(`screen-watch-${m}`).isVisible());
  await waiting(mo);
  for (const which of ['camera-button', 'screen-share']) {
    const button = mo.getByTestId(which);
    if ((await button.getAttribute('aria-pressed')) !== 'true' || (await button.isDisabled())) throw new Error(`${which}: it runs, and does not say so or cannot be turned off`);
    await button.click();
    if ((await button.getAttribute('aria-pressed')) !== 'false') throw new Error(`${which}: pressed, and still on`);
  }
  if ((await running(mo)) !== 0) throw new Error('the camera runs on after it was turned off');
  let sent = mo.sent.length;
  await back(mo);
  await connected(mo);
  await mo.waitForTimeout(800);
  const begun = (page = mo) => page.sent.slice(sent).filter((f) => /"t":"(camera|screen)_start"/.test(f));
  if (begun().length || (await running(mo)) !== 0) throw new Error(`back in the call, and on again: ${begun()}`);
  step('what waits for its call says that it is on, and can be turned off');

  // (Ada from here: how often one person may turn things on has an end.)
  // Another channel meanwhile: neither goes there with the person, who asked for neither there.
  await olivia.evaluate(() => window.__schatter.active.createChannel('Second', 'voice'));
  await ada.getByTestId('channel-Second').waitFor();
  await turnOn(ada);
  await waitFor('the camera to be told', () => olivia.getByTestId(`camera-tile-${a}`).isVisible());
  await ada.getByTestId('screen-share').click();
  await ada.getByTestId('screen-share-motion').click();
  await waitFor('the screen to be told', () => olivia.getByTestId(`screen-watch-${a}`).isVisible());
  await waiting(ada);
  // (The answer itself: an offer of the call before can be the first that is held, and an answer
  // let through before the press would begin both where they were turned on.)
  await waitFor('the answer', () => ada.evaluate(() => window.__held.some(([what]) => what === 'onAnswer')));
  await ada.evaluate(() => (delete window.__schatter.voice.onAnswer, delete window.__schatter.voice.onOffer));
  sent = ada.sent.length;
  await ada.getByTestId('channel-Second').dblclick();
  await connected(ada);
  await ada.waitForTimeout(1200);
  if (begun(ada).length) throw new Error(`on in a channel nobody turned it on in: ${begun(ada)}`);
  if ((await running(ada)) !== 0 || (await camera(ada).getAttribute('aria-pressed')) !== 'false') throw new Error('the camera runs on in another channel');
  step('another channel joined while the call is made anew gets neither the camera nor the screen');

  // The way to the server gone: off, said, and not on again when it is back.
  await join(ada);
  await turnOn(ada);
  await waitFor('the camera to be told', () => olivia.getByTestId(`camera-tile-${a}`).isVisible());
  sent = ada.sent.length;
  await ada.evaluate(() => window.__schatter.voice.conn.ws.close());
  await waitFor('the camera to go off', async () => (await running(ada)) === 0);
  await waitFor('the call to be back', async () => ada.sent.slice(sent).some((f) => f.includes('"t":"voice_join"')));
  await connected(ada);
  await ada.waitForTimeout(800);
  if (begun(ada).length || (await running(ada)) !== 0) throw new Error('the way came back, and the camera with it');
  await ada.getByTestId('voice-panel').getByText('so your camera is off').waitFor();
  step('a connection that was lost ends the camera, and says so');

  // The question: one that is busy, and another chosen instead; one chosen while another is opened;
  // and one unplugged while it is looked at.
  const shows = () => mo.evaluate(() => window.__schatter.voice.camera.preview?.getVideoTracks()[0].getSettings().deviceId ?? null);
  await mo.evaluate(() => (window.__opens = (video) => (video.deviceId ? null : Promise.reject(new DOMException('busy', 'NotReadableError')))));
  await camera(mo).click();
  await mo.getByTestId('camera-look').getByRole('alert').waitFor();
  const device = await mo.getByTestId('camera-device-ask').locator('option').last().getAttribute('value');
  await mo.getByTestId('camera-device-ask').selectOption(device);
  await waitFor('the camera chosen instead', async () => (await shows()) === device);
  // Opening takes its time, and is asked of one camera after the other.
  await mo.evaluate(() => {
    window.__asked = [];
    window.__opens = async (video) => {
      window.__asked.push(video.deviceId ? 'chosen' : 'any');
      if (window.__opening) window.__asked.push('two at once');
      window.__opening = true;
      await new Promise((r) => setTimeout(r, 600));
      window.__opening = false;
    };
  });
  await mo.getByTestId('camera-device-ask').selectOption('');
  await mo.waitForTimeout(100);
  if (!(await mo.getByTestId('camera-go').isDisabled())) throw new Error('a yes to a camera that is not shown');
  await mo.getByTestId('camera-device-ask').selectOption(device);
  await waitFor('a picture', async () => (await shows()) !== null);
  const asked = await mo.evaluate(() => window.__asked.join());
  if (asked !== 'any,chosen') throw new Error(`the cameras asked for: ${asked}`);
  if ((await running(mo)) !== 1) throw new Error(`${await running(mo)} cameras run in the question`);
  await mo.evaluate(() => {
    window.__opens = null;
    const track = window.__schatter.voice.camera.preview.getVideoTracks()[0];
    track.stop();
    track.dispatchEvent(new Event('ended'));
  });
  await mo.getByTestId('camera-look').getByRole('alert').waitFor();
  if (!(await mo.getByTestId('camera-go').isDisabled())) throw new Error('a yes to a camera that is gone');
  await mo.keyboard.press('Escape');
  if (await mo.evaluate(() => window.__schatter.voice.camera.on)) throw new Error('a camera that is gone is said to be on');
  await mo.evaluate(() => (window.__schatter.settings.data.cameraDevice = ''));
  step('the question shows the camera chosen last, and none that is gone');

  // The settings: looked at there, and gone with them.
  await ada.getByTestId('open-settings').click();
  await ada.getByRole('tab', { name: 'Camera' }).click();
  await ada.getByTestId('camera-look-toggle').click();
  await waitFor('the picture in the settings', async () => (await running(ada)) === 1);
  await ada.keyboard.press('Escape');
  await waitFor('it to be let go of', async () => (await running(ada)) === 0);
  step('the settings show the picture, and let go of it when they close');

  // The window out of sight (in the tray, say): what only its owner looks at stops, with the
  // question; what is on for others goes on.
  const sight = (page, there) =>
    page.evaluate((there) => {
      Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => (there ? 'visible' : 'hidden') });
      document.dispatchEvent(new Event('visibilitychange'));
    }, there);
  const cleo = await someone('Cleo');
  const c = await idOf(cleo);
  await join(cleo);
  await camera(cleo).click();
  await waitFor('the picture to look at', async () => (await running(cleo)) === 1);
  await sight(cleo, false);
  await waitFor('the camera to stop', async () => (await running(cleo)) === 0, 3000);
  await sight(cleo, true);
  if (await cleo.getByTestId('camera-go').count()) throw new Error('the question is still there, without a picture');
  await turnOn(cleo);
  await waitFor('the camera to be told', () => olivia.getByTestId(`camera-tile-${c}`).isVisible());
  await sight(cleo, false);
  await cleo.waitForTimeout(500);
  if ((await running(cleo)) !== 1 || !(await cleo.evaluate(() => window.__schatter.voice.camera.on))) throw new Error('a camera that others see went off with the window');
  await sight(cleo, true);
  step('a camera that is only looked at stops with the window out of sight');

  // Another size is chosen, and the call breaks before the camera is open again: it is on after it.
  for (const chosenIn of ['the call', 'the wait']) {
    await cleo.evaluate(() => {
      window.__opens = () => new Promise((r) => (window.__open = r));
      const s = window.__schatter.settings;
      s.data.cameraRes = s.data.cameraRes === '360' ? '720' : '360';
      void window.__schatter.voice.camera.refresh();
    });
    await waitFor('the camera to be opened', () => cleo.evaluate(() => !!window.__open));
    await waiting(cleo);
    if ((await camera(cleo).getAttribute('aria-pressed')) !== 'true') throw new Error('it is not said to be on while it waits');
    if (chosenIn === 'the wait') await cleo.evaluate(() => void window.__schatter.voice.camera.refresh());
    sent = cleo.sent.length;
    await cleo.evaluate(() => ((window.__opens = null), window.__open(), (window.__open = null)));
    await back(cleo);
    await connected(cleo);
    await waitFor('the camera to go on', () => Promise.resolve(begun(cleo).length > 0));
    await waitFor('one camera', async () => (await running(cleo)) === 1);
    await cleo.waitForTimeout(800);
    if ((await running(cleo)) !== 1 || (await camera(cleo).getAttribute('aria-pressed')) !== 'true') throw new Error(`${chosenIn}: the camera is off after it`);
    const notice = await cleo.evaluate(() => window.__schatter.voice.notice);
    if (notice) throw new Error(`${chosenIn}: it is said that ${notice}`);
    await cleo.evaluate(() => new Promise((r) => setTimeout(r, 500)));
  }
  step('a camera exchanged as the call breaks goes on with what was chosen');

  // Another size is chosen and that comes to nothing: the camera is busy, or it is turned off or the
  // call left meanwhile. On again after that, the call made anew, and off: none is left running. Nor
  // where the call breaks once more while it is opened anew.
  const confirmed = (page) => waitFor('the camera to be on', () => page.evaluate(() => window.__schatter.voice.camera.confirmed));
  for (const how of ['busy', 'turned off', 'left', 'broken twice']) {
    const dora = await someone(`Dora ${how}`);
    await join(dora);
    await turnOn(dora);
    await confirmed(dora);
    const none = async (when) => {
      await dora.waitForTimeout(300);
      if ((await running(dora)) !== 0) throw new Error(`${how}: ${await running(dora)} cameras run ${when}`);
    };
    if (how === 'busy') {
      await dora.evaluate(async () => {
        window.__opens = () => Promise.reject(new DOMException('busy', 'NotReadableError'));
        await window.__schatter.voice.camera.refresh();
        window.__opens = null;
      });
      await none('after it could not be opened');
    } else {
      await dora.evaluate(() => {
        window.__opens = () => new Promise((r) => setTimeout(r, 500));
        void window.__schatter.voice.camera.refresh();
      });
      await dora.waitForTimeout(100);
      if (how === 'turned off') await camera(dora).click();
      else if (how === 'left') await dora.evaluate(() => window.__schatter.voice.leave());
      else {
        await waiting(dora);
        await back(dora);
        await waitFor('it to be opened anew', () => dora.evaluate(() => window.__schatter.voice.answered));
        await dora.evaluate(() => (window.__schatter.voice.rejoinUsed = false));
        await waiting(dora);
        await back(dora);
        await confirmed(dora);
        if ((await running(dora)) !== 1) throw new Error(`${await running(dora)} cameras run after the second break`);
      }
      if (how !== 'broken twice') await dora.waitForTimeout(700);
      if (how !== 'broken twice') await none('after it was given up');
      await dora.evaluate(() => (window.__opens = null));
      if (how === 'left') await join(dora);
    }
    if (how !== 'broken twice') {
      await turnOn(dora);
      await confirmed(dora);
    }
    await dora.evaluate(() => void window.__schatter.voice.recover(true, 'test'));
    await connected(dora);
    await confirmed(dora);
    if ((await running(dora)) !== 1) throw new Error(`${how}: ${await running(dora)} cameras run once the call was made anew`);
    await camera(dora).click();
    await none('after it was turned off');
    await dora.evaluate(() => window.__schatter.voice.leave());
    await none('after the call');
    await dora.close();
  }
  step('an exchange that came to nothing leaves no camera behind');

  // In the desktop app: the tray says what the others see.
  await olivia.addInitScript(() => {
    const none = () => {};
    window.schatterDesktop = {
      version: '99.0.0',
      setVoiceState: (s) => (window.__tray = s),
      setWords: (w) => (window.__words = w),
      setUnread: none,
      onKey: none,
      onOpen: none,
      setKeys: async () => [],
      shareAudio: async () => null,
    };
  });
  await olivia.reload();
  await join(olivia);
  const tray = () => olivia.evaluate(() => window.__words[window.__tray]);
  const trayIs = (words) => waitFor(`the tray to say "${words}"`, async () => (await tray()) === words);
  await trayIs('in voice');
  await turnOn(olivia);
  await trayIs('in voice, camera on');
  await olivia.getByTestId('screen-share').click();
  await olivia.getByTestId('screen-share-motion').click();
  await trayIs('in voice, camera and screen on');
  await olivia.evaluate(() => window.__schatter.voice.setMuted(true));
  await trayIs('muted, camera and screen on');
  await camera(olivia).click();
  await trayIs('muted, screen shared');
  for (const locale of ['en', 'de']) {
    const long = await olivia.evaluate((l) => (window.__schatter.settings.data.language = l), locale).then(tray);
    if (long.length > 40) throw new Error(`more than the app takes: ${long}`);
  }
  await olivia.evaluate(() => window.__schatter.voice.leave());
  await waitFor('the tray to say no more of it', async () => !(await tray()).includes(','));
  step('the tray of the desktop app says that the camera is on and the screen is shared');
  for (const context of contexts) await context.close();
  void o;
}

// ------------------------------------------------------------------------------------ pictures

// Someone in front of a camera, drawn: each with a room and clothes of their own, and a word on
// the wall that says which way round the picture is.
const person = (context, hue) =>
  context.addInitScript(
    ([hue]) => {
      const real = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
      navigator.mediaDevices.getUserMedia = async (c) => {
        if (!c.video) return real(c);
        const height = c.video.height?.ideal ?? 720;
        const canvas = document.createElement('canvas');
        canvas.width = Math.round((height * 16) / 9);
        canvas.height = height;
        const g = canvas.getContext('2d');
        let n = 0;
        const draw = () => {
          n++;
          const s = height / 720;
          g.setTransform(s, 0, 0, s, 0, 0);
          const wall = g.createLinearGradient(0, 0, 1280, 720);
          wall.addColorStop(0, `hsl(${hue} 28% 62%)`);
          wall.addColorStop(1, `hsl(${hue + 30} 24% 34%)`);
          g.fillStyle = wall;
          g.fillRect(0, 0, 1280, 720);
          g.fillStyle = `hsl(${hue + 180} 30% 78%)`;
          g.fillRect(90, 90, 230, 170);
          g.fillStyle = `hsl(${hue + 180} 30% 25%)`;
          g.font = '600 64px system-ui, sans-serif';
          g.fillText('ABC', 130, 198);
          const sway = 14 * Math.sin(n / 18);
          g.fillStyle = `hsl(${hue + 150} 38% 32%)`;
          g.beginPath();
          g.ellipse(660 + sway, 800, 330, 330, 0, 0, 7);
          g.fill();
          g.fillStyle = `hsl(${20 + (hue % 25)} 42% ${45 + (hue % 30)}%)`;
          g.fillRect(605 + sway, 420, 110, 110);
          g.beginPath();
          g.ellipse(660 + sway * 1.4, 330, 118, 150, 0, 0, 7);
          g.fill();
          g.fillStyle = `hsl(${25 + (hue % 20)} 45% ${14 + (hue % 22)}%)`;
          g.beginPath();
          g.ellipse(660 + sway * 1.4, 245, 134, 100, 0, Math.PI, 0);
          g.fill();
          g.fillStyle = '#1b1b1b';
          for (const x of [618, 702]) {
            g.beginPath();
            g.arc(x + sway * 1.6, 325, 9, 0, 7);
            g.fill();
          }
          g.lineWidth = 7;
          g.strokeStyle = '#5a2a22';
          g.beginPath();
          g.arc(660 + sway * 1.6, 375, 42, 0.35, 2.8);
          g.stroke();
        };
        draw();
        const timer = setInterval(draw, 66);
        const stream = canvas.captureStream(15);
        const track = stream.getVideoTracks()[0];
        const stop = track.stop.bind(track);
        track.stop = () => (clearInterval(timer), stop());
        return stream;
      };
    },
    [hue],
  );

async function pictures(claim) {
  mkdirSync(shots, { recursive: true });
  const names = ['Olivia', 'Mo', 'Ada', 'Ben', 'Carla', 'Dilan', 'Esra', 'Finn', 'Greta'];
  const people = [];
  let invite = '';
  const invited = async (page) => {
    await page.getByTestId('server-menu').click();
    await page.getByTestId('menu-invite').click();
    await page.getByTestId('invite-create').click();
    const link = await waitFor('an invite link', async () => {
      const value = await page.getByTestId('invite-link').inputValue();
      return value.includes('#invite=') ? value : null;
    });
    await page.keyboard.press('Escape');
    return link;
  };
  for (const [i, name] of names.entries()) {
    const first = i === 0;
    const context = await browser.newContext({ viewport: first ? { width: 1360, height: 860 } : { width: 1000, height: 640 }, colorScheme: 'dark' });
    await person(context, i * 41);
    const page = await enter(context, name, first ? claim : invite);
    people.push({ name, page, id: await idOf(page) });
    if (first) invite = await invited(page);
  }
  const [me, ...others] = people;
  const shot = (name) => me.page.screenshot({ path: `${shots}/${name}.png` });
  const settings = (page, change) =>
    page.evaluate((change) => {
      const s = window.__schatter.settings;
      Object.assign(s.data, change);
      s.save();
    }, change);
  await me.page.getByTestId('composer').fill('Good evening, everyone.');
  await me.page.getByTestId('composer').press('Enter');

  await join(me.page);
  // The question before it goes on, in either language, light and dark, wide and narrow.
  for (const [language, theme] of [['en', 'moss-dark'], ['de', 'moss-light']]) {
    await settings(me.page, { language, theme });
    await camera(me.page).click();
    await waitFor('the picture', () => me.page.getByTestId('camera-own-picture').evaluate((v) => v.videoWidth > 0).catch(() => false));
    await me.page.waitForTimeout(300);
    await shot(`web-ask-${language}`);
    await me.page.keyboard.press('Escape');
  }
  await settings(me.page, { language: 'de', theme: 'moss-dark' });
  await me.page.getByTestId('open-settings').click();
  await me.page.getByRole('tab', { name: 'Kamera' }).click();
  await me.page.getByTestId('camera-look-toggle').click();
  await me.page.waitForTimeout(600);
  await shot('web-settings-de');
  await me.page.keyboard.press('Escape');
  await settings(me.page, { language: 'en' });

  await turnOn(me.page);
  await me.page.waitForTimeout(500);
  await shot('web-1-own');
  const on = async (n) => {
    for (const p of others.slice(0, n)) {
      if (await p.page.evaluate(() => window.__schatter.voice.camera.on)) continue;
      await settings(p.page, { cameraRes: '360', cameraFps: 15 });
      await join(p.page);
      await turnOn(p.page);
      await me.page.getByTestId(`camera-still-${p.id}`).waitFor();
    }
  };
  const live = async (n) => {
    for (const p of others.slice(0, n)) {
      if ((await me.page.getByTestId(`camera-tile-${p.id}`).getAttribute('data-live')) === 'true') continue;
      await me.page.getByTestId(`camera-watch-${p.id}`).click();
    }
    for (const p of others.slice(0, n)) await waitFor(`${p.name}'s picture`, () => moves(me.page, p.id), 30000);
    await me.page.mouse.move(5, 5);
    await me.page.waitForTimeout(400);
  };
  const looks = async (name) => {
    await settings(me.page, { theme: 'moss-dark' });
    await me.page.setViewportSize({ width: 1360, height: 860 });
    await me.page.waitForTimeout(300);
    await shot(`${name}-dark`);
    await settings(me.page, { theme: 'moss-light' });
    await me.page.setViewportSize({ width: 820, height: 760 });
    await me.page.waitForTimeout(300);
    await shot(`${name}-narrow-light`);
    await me.page.setViewportSize({ width: 390, height: 844 });
    await me.page.waitForTimeout(300);
    await shot(`${name}-phone-light`);
    await settings(me.page, { theme: 'moss-dark' });
    await me.page.setViewportSize({ width: 1360, height: 860 });
  };
  await on(1);
  await looks('web-2-still');
  await live(1);
  await looks('web-2-live');
  await on(4);
  await looks('web-5-one-live');
  await live(4);
  await looks('web-5-live');
  await on(8);
  await looks('web-9-five-live');
  await live(8);
  await looks('web-9-live');
  // A screen on top: it gets the room, the people stand under it.
  await others[0].page.getByTestId('screen-share').click();
  await others[0].page.getByTestId('screen-share-detail').click();
  await me.page.getByTestId(`screen-watch-${others[0].id}`).click();
  await waitFor('the screen', () => me.page.getByTestId(`screen-tile-${others[0].id}`).locator('video').evaluate((v) => v.videoWidth > 0));
  for (const p of others) await waitFor(`${p.name}'s picture beside the screen`, () => moves(me.page, p.id), 30000);
  await looks('web-9-and-a-screen');
  for (const p of others) await me.page.evaluate((id) => window.__schatter.voice.camera.watch(id, false), p.id);
  await looks('web-9-stills-and-a-screen');
  await me.page.getByTestId(`screen-close-${others[0].id}`).click();
  await me.page.getByTestId('channel-Lounge').click();
  await me.page.waitForTimeout(400);
  await shot('web-9-stills-voice-channel');
  console.log(`pictures in ${shots}`);
}

try {
  const claim = await waitFor('the claim link', () => server.log.match(/https?:\/\/\S+#claim=\S+/)?.[0]);
  browser = await chromium.launch({ args: speech });
  await (shots ? pictures(claim) : checks(claim));
  if (!shots) console.log(`\n${steps.length} steps passed.`);
} catch (err) {
  console.error(`\nFailed after ${steps.length} steps.`);
  console.error(err);
  console.error(server.log.split('\n').slice(-20).join('\n'));
  process.exitCode = 1;
} finally {
  await browser?.close();
  server.stop();
  rmSync(soundDir, { recursive: true, force: true });
}
