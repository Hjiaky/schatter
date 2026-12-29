// Guest mode in a browser: what someone who only has an invite sees, and what changes when a
// moderator makes them a member (docs/design/guests.md).
//
// A real server as a new one starts, with guest mode on, and Chromium with made-up speech for a
// microphone. That the server itself lets a guest no further is server/tests/protocol.rs; this is
// about the page: that it shows a guest what they have and nothing else, asks the server for
// nothing it would refuse, and follows when their role or the mode changes.
//
//   node e2e/guests.mjs                      # exits non-zero on failure
//   SCREENSHOTS=dir node e2e/guests.mjs      # also writes PNGs
//
// Needs the same as e2e/smoke.mjs: `pnpm --dir client build` and `cargo build`.

import { mkdirSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { sentence } from '../client/scripts/sounds.mjs';
import { askForHandle, channelMenu, chromium, connected, enter, hears, loudness, messageRow, microphone, say, soundDir, startServer, step, steps, waitFor } from './common.mjs';

const shots = process.env.SCREENSHOTS && resolve(process.env.SCREENSHOTS);
if (shots) mkdirSync(shots, { recursive: true });

const server = startServer(['--name', 'Still Water', '--guest-mode', 'on']);
let browser;

const contextFor = (options = {}) =>
  browser.newContext({
    viewport: { width: 1280, height: 800 },
    locale: 'en-US',
    deviceScaleFactor: shots ? 2 : 1,
    reducedMotion: shots ? 'reduce' : 'no-preference',
    ...options,
  });
const person = async (name, url, options) => enter(await contextFor(options), name, url);

const shot = async (page, name) => {
  if (shots) await page.screenshot({ path: join(shots, `${name}.png`) });
};
const gone = (page, id) => page.getByTestId(id).waitFor({ state: 'detached' });
const idOf = (page) => page.evaluate(() => window.__schatter.identity.pub);
const language = (page, id) =>
  page.evaluate((id) => {
    window.__schatter.settings.data.language = id;
    window.__schatter.settings.save();
  }, id);

// Everything a page is made of, what is folded away or only read out included.
const everything = (page) => page.evaluate(() => document.documentElement.outerHTML);
async function holdsNothingOf(page, words, when) {
  const html = await everything(page);
  for (const word of words) if (html.includes(word)) throw new Error(`${when}, the page of a guest holds "${word}"`);
  const sent = page.received.filter((f) => words.some((word) => f.includes(word)));
  if (sent.length) throw new Error(`${when}, the server told a guest: ${sent[0].slice(0, 200)}`);
}

// What a server refused is a request the page should not have made.
const refusals = (page) => page.received.filter((f) => f.startsWith('{"t":"error"'));
function askedForNothingRefused(page, who) {
  const refused = refusals(page);
  if (refused.length) throw new Error(`${who} was refused something: ${refused.join(' ')}`);
}

async function openSettings(owner) {
  await owner.getByTestId('server-menu').click();
  await owner.getByTestId('menu-rename').click();
  await owner.getByTestId('guests-switch').waitFor();
}

// `visible`: what is picked under "Visible to"; null leaves it as it is offered.
async function newChannel(owner, kind, name, visible) {
  await owner.getByTestId('server-menu').click();
  await owner.getByTestId(`menu-new-${kind}`).click();
  await owner.getByTestId('channel-name-input').fill(name);
  const offered = await owner.getByTestId('visible-to').inputValue();
  if (visible) await owner.getByTestId('visible-to').selectOption(visible);
  await owner.getByTestId('channel-create-submit').click();
  await owner.getByTestId(`channel-${name}`).waitFor();
  return offered;
}

async function role(owner, id, action) {
  await owner.getByTestId(`member-${id}`).click({ button: 'right' });
  await owner.getByTestId(action).click();
  await gone(owner, 'person-menu');
}

try {
  const claim = await waitFor('the claim link', () => server.log.match(/https?:\/\/\S+#claim=\S+/)?.[0]);
  browser = await chromium.launch({ args: microphone('speech.wav', sentence(-26, 1, 0.2).samples) });

  const olivia = await person('Olivia', claim);
  for (const name of ['general', 'Lounge', 'Lobby']) await olivia.getByTestId(`channel-${name}`).waitFor();
  await olivia.getByTestId('guests-Lobby').waitFor();
  for (const name of ['general', 'Lounge'])
    if (await olivia.getByTestId(`guests-${name}`).count()) throw new Error(`${name} is marked as open to guests`);
  step('a new server has a lobby, and members are told that guests read and listen there');

  // Something from before, in both places, and an invite.
  await olivia.getByTestId('channel-general').click();
  await say(olivia, 'The members talk about the harbour.');
  await messageRow(olivia, 'about the harbour').waitFor();
  await channelMenu(olivia, 'Lobby', 'cm-chat');
  await say(olivia, 'Said in the lobby before anyone came.');
  await messageRow(olivia, 'before anyone came').waitFor();
  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-invite').click();
  await olivia.getByTestId('invite-create').click();
  const invite = await waitFor('an invite link', async () => {
    const value = await olivia.getByTestId('invite-link').inputValue();
    return value.includes('#invite=') ? value : null;
  });
  await olivia.keyboard.press('Escape');

  // The guest.
  const gus = await person('Gus', invite);
  const gusId = await idOf(gus);
  await gus.getByTestId('channel-title').filter({ hasText: 'Lobby' }).waitFor();
  await gus.getByTestId('guest-start').waitFor();
  await gus.getByTestId('guest-note').filter({ hasText: 'You are a guest here' }).waitFor();
  if (await gus.getByTestId('message').count()) throw new Error('a guest is shown messages from before they came');
  if ((await gus.evaluate(() => window.__schatter.voice.status)) !== 'idle') throw new Error('a guest was put into voice');
  const SECRET = ['Lounge', '"general"', 'channel-general', 'about the harbour', 'before anyone came'];
  await holdsNothingOf(gus, SECRET, 'after joining');
  step('a guest comes in through an invite, lands in the lobby, and finds nothing from before');

  for (const id of ['attach', 'attach-file']) {
    if (await gus.getByTestId(id).count()) throw new Error(`a guest is offered ${id}`);
  }
  await gus.getByTestId('server-menu').click();
  await gus.locator('.server-menu[role="menu"]').waitFor();
  for (const id of ['menu-invite', 'open-files', 'menu-groups', 'menu-moderation', 'menu-new-text', 'menu-rename'])
    if (await gus.getByTestId(id).count()) throw new Error(`a guest is offered ${id}`);
  await gus.keyboard.press('Escape');
  await gus.getByTestId('open-settings').click();
  await gus.getByTestId('picture-hint').filter({ hasText: 'As a guest' }).waitFor();
  for (const id of ['avatar-choose', 'card-choose']) {
    const button = gus.getByTestId(id);
    if ((await button.count()) && (await button.isEnabled())) throw new Error(`a guest is offered ${id}`);
  }
  await gus.keyboard.press('Escape');
  const oliviaId = await idOf(olivia);
  await gus.getByTestId(`member-${oliviaId}`).click();
  await gus.getByTestId('person-card').waitFor();
  for (const id of ['member-message', 'member-poke'])
    if (await gus.getByTestId(id).count()) throw new Error(`a guest is offered ${id}`);
  await gus.keyboard.press('Escape');
  await gus.getByTestId(`member-${oliviaId}`).click({ button: 'right' });
  await gus.getByTestId('person-menu').waitFor();
  if (await gus.getByTestId('presence-details').count()) throw new Error('a guest is offered presence-details');
  await gus.keyboard.press('Escape');
  step('a guest is offered no upload, no picture, no invite, no conversation and no look at who is connected how');

  // Text both ways.
  await say(gus, 'Hello, may I come in?');
  await messageRow(olivia, 'may I come in').waitFor();
  await say(olivia, 'Take a seat, Gus.');
  await messageRow(gus, 'Take a seat').waitFor();
  await messageRow(gus, 'Take a seat').hover();
  await messageRow(gus, 'Take a seat').getByTestId('message-reply').click();
  await say(gus, 'Thank you.');
  await messageRow(olivia, 'Thank you.').getByTestId('reply-quote').filter({ hasText: 'Take a seat' }).waitFor();
  await messageRow(gus, 'Thank you.').waitFor();
  await shot(gus, 'guest-lobby');
  step('a guest writes in the lobby, is answered, and replies');

  // An old message changes: a member sees its new text, the guest hears nothing of it.
  await messageRow(olivia, 'before anyone came').hover();
  await messageRow(olivia, 'before anyone came').getByTestId('message-edit').click();
  await say(olivia, 'Said in the lobby before anyone came, and corrected.');
  await messageRow(olivia, 'and corrected').waitFor();
  await say(olivia, 'After the correction.');
  await messageRow(gus, 'After the correction.').waitFor();
  await holdsNothingOf(gus, SECRET, 'after an old message was edited');
  step('an edit of a message from before says nothing to the guest');

  // Voice in the lobby.
  await gus.getByTestId('channel-Lobby').dblclick();
  await connected(gus);
  if (await gus.getByTestId('screen-share').count()) throw new Error('a guest is offered to share a screen');
  await olivia.getByTestId('channel-Lobby').dblclick();
  await connected(olivia);
  await hears(olivia, gusId);
  await hears(gus, oliviaId);
  const heard = await waitFor('sound of the guest', async () => ((await loudness(olivia, gusId)) ?? 0) > 0.001);
  if (!heard) throw new Error('the guest is not heard');
  await shot(gus, 'guest-lobby-voice');
  step('a guest talks in the lobby and is heard, and is not offered to share a screen');
  // A move into a room the guest cannot see looks to them like leaving, and names no room.
  await olivia.getByTestId('channel-Lounge').dblclick();
  await gone(gus, `voice-user-${oliviaId}`);
  await holdsNothingOf(gus, SECRET, 'after a member went to another voice channel');
  step('a member who goes on to another room has simply left, as the guest sees it');

  // Channels made meanwhile.
  const offered = await newChannel(olivia, 'text', 'quarters', null);
  if (offered !== 'regular') throw new Error(`a new channel is offered as visible to "${offered}"`);
  await newChannel(olivia, 'text', 'noticeboard', 'all');
  await olivia.getByTestId('guests-noticeboard').waitFor();
  await gus.getByTestId('channel-noticeboard').waitFor();
  await holdsNothingOf(gus, [...SECRET, 'quarters'], 'after channels were made');
  await channelMenu(olivia, 'noticeboard', 'cm-settings');
  await waitFor('the choice as made', async () => (await olivia.getByTestId('visible-to').inputValue()) === 'all');
  await shot(olivia, 'visible-to');
  await olivia.getByTestId('visible-to').selectOption('regular');
  await gone(gus, 'channel-noticeboard');
  await olivia.getByTestId('visible-to').selectOption('all');
  await gus.getByTestId('channel-noticeboard').waitFor();
  await olivia.keyboard.press('Escape');
  step('a new channel is for members unless it is opened to everyone, and follows when that is changed');

  // Made a member, live: with a message half written, and in a call.
  await channelMenu(gus, 'Lobby', 'cm-chat');
  await gus.getByTestId('composer').fill('half a thought');
  await role(olivia, gusId, 'make-regular');
  await gus.getByTestId('channel-general').waitFor();
  await gone(gus, 'guest-note');
  await messageRow(gus, 'before anyone came, and corrected').waitFor();
  if (await gus.getByTestId('guest-start').count()) throw new Error('a member is told that they see no older messages');
  if ((await gus.getByTestId('composer').inputValue()) !== 'half a thought') throw new Error('the draft went with the role');
  if ((await gus.evaluate(() => window.__schatter.voice.status)) !== 'connected') throw new Error('the call ended with the role');
  await gus.getByTestId('attach').waitFor();
  await gus.getByTestId('screen-share').waitFor();
  await gus.getByTestId('channel-general').click();
  await messageRow(gus, 'about the harbour').waitFor();
  await gus.getByTestId('channel-quarters').waitFor();
  step('made a member, everything is there at once: the channels, what was said before, files and screens');

  // And a guest again.
  await role(olivia, gusId, 'remove-regular');
  await gone(gus, 'channel-general');
  await gus.getByTestId('channel-title').filter({ hasText: /Lobby|noticeboard/ }).waitFor();
  for (const id of ['channel-Lounge', 'channel-quarters', 'attach', 'screen-share']) await gone(gus, id);
  await channelMenu(gus, 'Lobby', 'cm-chat');
  await messageRow(gus, 'Take a seat').waitFor();
  await waitFor('what was before to be gone', async () => !(await everything(gus)).includes('before anyone came'));
  const left = await everything(gus);
  for (const word of ['channel-general', 'Lounge', 'quarters', 'about the harbour'])
    if (left.includes(word)) throw new Error(`a guest again, their page still holds "${word}"`);
  await gus.getByTestId('voice-leave').click();
  step('made a guest again, all of that is gone from the page');

  // German, and a phone.
  await language(gus, 'de');
  await gus.getByTestId('guest-note').filter({ hasText: 'Du bist hier Gast' }).waitFor();
  await gus.getByTestId('guest-start').filter({ hasText: 'seit deinem Beitritt' }).waitFor();
  await shot(gus, 'guest-lobby-de');
  await language(gus, 'en');
  const phone = await person('Pia', invite, { viewport: { width: 390, height: 780 }, hasTouch: true, isMobile: true, locale: 'de-DE' });
  await phone.getByTestId('guest-note').filter({ hasText: 'Du bist hier Gast' }).waitFor();
  // Where there is a text channel for guests, that is what they come to first.
  await phone.getByTestId('channel-title').filter({ hasText: 'noticeboard' }).waitFor();
  await say(phone, 'Vom Telefon aus.');
  await gus.getByTestId('channel-noticeboard').click();
  await messageRow(gus, 'Vom Telefon aus.').waitFor();
  const wide = await phone.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  if (wide > 0) throw new Error(`on a phone the page is ${wide} px wider than the screen`);
  await holdsNothingOf(phone, SECRET, 'on a phone');
  await phone.evaluate(() => (window.__schatter.drawer = 'nav'));
  // A finger held on the row opens its menu, and joins nothing when it is lifted: here with no
  // `contextmenu`, as in Safari on an iPhone.
  const lobby = await phone.getByTestId('channel-Lobby').boundingBox();
  const finger = await phone.context().newCDPSession(phone);
  await phone.evaluate(() => addEventListener('contextmenu', (e) => (e.stopImmediatePropagation(), e.preventDefault()), true));
  const spot = { x: lobby.x + lobby.width / 2, y: lobby.y + lobby.height / 2 };
  await finger.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [spot] });
  await phone.getByTestId('channel-menu').waitFor();
  await finger.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
  await shot(phone, 'channel-menu-phone');
  await phone.getByTestId('cm-chat').tap();
  if ((await phone.evaluate(() => window.__schatter.voice.status)) !== 'idle') throw new Error('holding a voice channel joined it');
  await phone.getByTestId('channel-title').filter({ hasText: 'Lobby' }).waitFor();
  await phone.waitForTimeout(400);
  await shot(phone, 'guest-phone');
  askedForNothingRefused(phone, 'Pia');
  await phone.context().close();
  step('it says so in German too, and fits on a phone');

  // No channel for guests at all.
  for (const name of ['Lobby', 'noticeboard']) {
    await channelMenu(olivia, name, 'cm-settings');
    await waitFor('the choice as it stands', async () => (await olivia.getByTestId('visible-to').inputValue()) === 'all');
    await olivia.getByTestId('visible-to').selectOption('regular');
    await gone(olivia, `guests-${name}`);
    await olivia.keyboard.press('Escape');
  }
  await gus.getByTestId('guest-wait').filter({ hasText: 'no channel is open to guests' }).waitFor();
  await shot(gus, 'guest-wait');
  const lost = await (await contextFor()).newPage();
  lost.received = [];
  lost.on('websocket', (ws) => ws.on('framereceived', (f) => lost.received.push(String(f.payload))));
  await askForHandle(lost.context());
  await lost.goto(invite);
  await lost.getByTestId('name-input').fill('Lea');
  await lost.getByTestId('name-submit').click();
  await lost.getByTestId('guest-wait').waitFor();
  askedForNothingRefused(lost, 'Lea');
  await lost.context().close();
  step('with no channel open to guests, a guest is told why there is nothing, also on arrival');

  // Off: everyone sees what no list closes. On again, with everyone made a member and a lobby.
  await openSettings(olivia);
  await olivia.getByTestId('guests-switch').click();
  await olivia.getByTestId('confirm-action').click();
  await gus.getByTestId('channel-general').click();
  await messageRow(gus, 'about the harbour').waitFor();
  await gone(gus, 'guest-note');
  await gone(olivia, 'guests-Lobby');
  step('guest mode off, everyone sees the channels again');

  const settings = olivia.getByTestId('guests-switch');
  if (!(await settings.count())) await openSettings(olivia);
  await olivia.getByTestId('guests-switch').click();
  await olivia.getByTestId('guest-mode').waitFor();
  if (!(await olivia.getByTestId('guests-promote').isChecked()) || !(await olivia.getByTestId('guests-lobby').isChecked()))
    throw new Error('making members and a lobby are not offered as what goes with it');
  await olivia.getByTestId('guests-lobby-name').fill('Porch');
  await shot(olivia, 'guest-mode-dialog');
  await language(olivia, 'de');
  await olivia.getByTestId('guest-mode').filter({ hasText: 'Gäste' }).waitFor();
  await shot(olivia, 'guest-mode-dialog-de');
  await language(olivia, 'en');
  await olivia.getByTestId('guests-confirm').click();
  await olivia.getByTestId('guests-Porch').waitFor();
  await gus.getByTestId('channel-Porch').waitFor();
  await gone(gus, 'guest-note');
  await gus.getByTestId('channel-general').click();
  await messageRow(gus, 'about the harbour').waitFor();
  await gus.getByTestId('attach').waitFor();
  const nora = await person('Nora', invite);
  await nora.getByTestId('channel-title').filter({ hasText: 'Porch' }).waitFor();
  await holdsNothingOf(nora, [...SECRET, 'quarters', 'noticeboard'], 'after guest mode was switched on again');
  step('guest mode on again: those who were here are members, and who comes now finds the new lobby');

  for (const [page, who] of [[olivia, 'Olivia'], [gus, 'Gus'], [nora, 'Nora']]) askedForNothingRefused(page, who);
  step('no page asked for anything it was refused');

  console.log(`\nAll ${steps.length} steps passed.`);
} catch (e) {
  console.error(`\nFailed after "${steps.at(-1) ?? 'start'}":\n${e.stack ?? e}`);
  console.error(`\nServer log:\n${server.log.replace(/#claim=\S+/g, '#claim=…')}`);
  process.exitCode = 1;
} finally {
  await browser?.close();
  server.stop();
  rmSync(soundDir, { recursive: true, force: true });
}
