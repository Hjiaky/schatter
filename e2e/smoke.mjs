// End-to-end smoke test: a real server, real browsers.
//
// Two people claim a server, invite, chat and talk; a third joins the voice
// channel; one shares a screen. Passes only if signed messages arrive
// verified and audio and video actually flow between browsers.
//
//   node e2e/smoke.mjs                 run the test
//   node e2e/smoke.mjs --shots DIR     also save screenshots to DIR
//   node e2e/smoke.mjs --scheme dark   colour scheme for the screenshots
//   node e2e/smoke.mjs --theme plum    theme for the screenshots (an id from client/src/lib/themes.ts)
//
// Needs Playwright with Chromium, and a built server (cargo build) with the
// client built (pnpm --dir client build). SCHATTER_BIN picks the binary;
// by default the release build is used if there is one, else the debug build.

import { randomBytes } from 'node:crypto';
import { mkdirSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { fan, mix, sentence, typing } from '../client/scripts/sounds.mjs';
import { askForHandle, channelMenu, chromium, connected, enter, hears, loudness, messageRow, microphone, say, soundDir, startServer, step, steps, waitFor } from './common.mjs';

const shotsAt = process.argv.indexOf('--shots');
const shots = shotsAt > 0 ? resolve(process.argv[shotsAt + 1]) : null;
if (shots) mkdirSync(shots, { recursive: true });
const schemeAt = process.argv.indexOf('--scheme');
const colorScheme = schemeAt > 0 ? process.argv[schemeAt + 1] : 'light';
const themeAt = process.argv.indexOf('--theme');
const theme = themeAt > 0 ? process.argv[themeAt + 1] : null;
// A browser that has never been here starts with the theme asked for.
// Whoever has just joined is a guest, and guests sit folded at the end of the member list: these
// steps reach people there, so the list starts unfolded unless a step folded it.
const wearTheme = async (context) => {
  await context.addInitScript(() => {
    if (localStorage.getItem('schatter.guestsOpen') === null) localStorage.setItem('schatter.guestsOpen', '1');
  });
  if (!theme) return;
  await context.addInitScript((id) => {
    if (!localStorage.getItem('schatter.settings')) localStorage.setItem('schatter.settings', JSON.stringify({ theme: id }));
  }, theme);
};

const server = startServer(['--name', 'Still Water']);
const { port, dataDir } = server;

// One browser gets made-up speech for its microphone (with pauses too short
// for anyone to count as silent) and another one made-up typing in a room
// with a fan.
const speaking = microphone('speech.wav', sentence(-26, 1, 0.2).samples);
const typingKeys = microphone('typing.wav', mix(typing(12, 6, -20), fan(12, -55)));

let browser;
let typist;

// Whoever joined with an invite is a guest, and guests sit folded at the
// bottom of the member list (Members.svelte) until it is opened; it stays
// open for the page from then on.
async function openGuests(page) {
  const fold = page.getByTestId('members-guests');
  await fold.waitFor();
  if ((await fold.getAttribute('aria-expanded')) !== 'true') await fold.click();
}

async function person(name, url, viewport = { width: 1280, height: 800 }, from = browser) {
  const context = await from.newContext({
    viewport,
    colorScheme,
    deviceScaleFactor: shots ? 2 : 1,
    // A picture shows things as they come to rest, not halfway through a fade.
    reducedMotion: shots ? 'reduce' : 'no-preference',
  });
  await wearTheme(context);
  return enter(context, name, url);
}

// Direct messages have their own place in the rail; a server's channels are under its icon.
const toDms = (page) => page.getByTestId('rail-dms').click();
const toServer = (page) => page.locator('nav.rail button.server:not(.dms):not(.add)').first().click();

async function shot(page, name) {
  if (shots) await page.screenshot({ path: join(shots, `${name}.png`) });
}

try {
  const claimLink = await waitFor(
    'the claim link',
    () => server.log.match(/https?:\/\/\S+#claim=\S+/)?.[0],
  );
  browser = await chromium.launch({ args: speaking });

  // Claiming and inviting.
  const olivia = await person('Olivia', claimLink);
  step('first visitor claims the server with the link from the log');

  // Every link made is a door that stays open, so the dialog makes none by being looked at:
  // not when it opens and not when its options are turned, only when its button is pressed.
  const invitesAsked = () => olivia.sent.filter((frame) => frame.includes('invite_create')).length;
  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-invite').click();
  await olivia.getByTestId('invite-uses').selectOption('1');
  await olivia.getByTestId('invite-uses').selectOption('0');
  await olivia.getByTestId('invite-create').waitFor();
  await olivia.waitForTimeout(200);
  if (invitesAsked() !== 0 || (await olivia.getByTestId('invite-link').inputValue()) !== '') {
    throw new Error('the invite dialog made a link nobody asked for');
  }
  await olivia.getByTestId('invite-create').click();
  const inviteLink = await waitFor('an invite link', async () => {
    const value = await olivia.getByTestId('invite-link').inputValue();
    return value.includes('#invite=') ? value : null;
  });
  await olivia.getByTestId('invite-copy').waitFor();
  await olivia.keyboard.press('Escape');
  step('owner creates an invite link, and only by asking for one');

  // Asking again hands out the one that is there, and only other options
  // make another: those turn the link shown back into the button.
  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-invite').click();
  const again = await waitFor('the invite link again', async () => {
    const value = await olivia.getByTestId('invite-link').inputValue();
    return value.includes('#invite=') ? value : null;
  });
  if (again !== inviteLink) throw new Error(`a second link was made: ${again} after ${inviteLink}`);
  await olivia.getByTestId('invite-expires').selectOption('3600');
  await olivia.getByTestId('invite-create').waitFor();
  if ((await olivia.getByTestId('invite-link').inputValue()) !== '') throw new Error('the link for other options is still shown');
  await olivia.getByTestId('invite-expires').selectOption('604800');
  await olivia.getByTestId('invite-copy').waitFor();
  if ((await olivia.getByTestId('invite-link').inputValue()) !== inviteLink || invitesAsked() !== 1) {
    throw new Error(`${invitesAsked()} links were asked for where one was made`);
  }
  step('opening the invite dialog again offers the same link');

  // The links one made stand under it, each to be ended by whoever made it.
  await olivia.getByTestId('my-invite').waitFor();
  await olivia.getByTestId('invite-expires').selectOption('3600');
  await olivia.getByTestId('invite-create').click();
  await waitFor('both links to be listed', async () => (await olivia.getByTestId('my-invite').count()) === 2);
  const short = await olivia.getByTestId('invite-link').inputValue();
  const shortCode = short.split('#invite=')[1];
  await shot(olivia, 'my-invites');
  await olivia.getByTestId('my-invite').filter({ hasText: shortCode }).getByTestId('my-invite-revoke').click();
  await waitFor('the ended link to leave the list', async () => (await olivia.getByTestId('my-invite').count()) === 1);
  // It lets nobody in, so it is not shown any more, nor handed out again.
  await olivia.getByTestId('invite-create').waitFor();
  if ((await olivia.getByTestId('invite-link').inputValue()) !== '') throw new Error('a link that was ended is still shown');
  await olivia.getByTestId('invite-expires').selectOption('604800');
  await olivia.getByTestId('invite-copy').waitFor();
  await olivia.getByTestId('invite-expires').selectOption('3600');
  await olivia.getByTestId('invite-create').waitFor();
  await olivia.keyboard.press('Escape');
  step('the links one made are listed where they are made, and one that is ended is offered no more');

  const stranger = await browser.newContext({ colorScheme, deviceScaleFactor: shots ? 2 : 1, reducedMotion: shots ? 'reduce' : 'no-preference' });
  await wearTheme(stranger);
  const strangerPage = await stranger.newPage();
  await strangerPage.goto(`http://127.0.0.1:${port}/`);
  // A woman and a laptop joined into one emoji: the joiner cannot be seen, and the server
  // takes no name with such a character. The page says so before anything is sent.
  await strangerPage.getByTestId('name-input').fill(`Ada ${String.fromCodePoint(0x1f469, 0x200d, 0x1f4bb)}`);
  await strangerPage.getByTestId('name-error').filter({ hasText: 'cannot be seen' }).waitFor();
  if (!(await strangerPage.getByTestId('name-submit').isDisabled())) throw new Error('a name the server refuses can be sent');
  await strangerPage.getByTestId('name-input').fill(`Ada ${String.fromCodePoint(0x1f469, 0x1f4bb)}`);
  await strangerPage.getByTestId('name-error').waitFor({ state: 'detached' });
  if (await strangerPage.getByTestId('name-submit').isDisabled()) throw new Error('a name with two plain emoji is refused');
  step('a name with a character nobody can see is refused where it is typed, with the reason');

  await strangerPage.getByTestId('name-input').fill('Nobody');
  await strangerPage.getByTestId('name-submit').click();
  await strangerPage.getByTestId('invite-input').waitFor();
  await shot(strangerPage, 'invite-required');
  const handle = await strangerPage.evaluate(() => typeof window.__schatter);
  await stranger.close();
  step('a stranger without an invite is asked for one');
  if (handle !== 'undefined') throw new Error('a page that did not ask for it has a handle on the app');
  if (!(await olivia.evaluate(() => !!window.__schatter))) throw new Error('the page of the test has no handle on the app');
  step('the app is within reach of the page only where the test asked for it');

  const gus = await person('Gus', inviteLink);
  step('a guest joins through the invite link');

  // Text.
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

  await say(olivia, 'Some **bold** words, `code` and <b>no markup</b>.');
  const formatted = messageRow(gus, 'no markup');
  await formatted.locator('strong', { hasText: 'bold' }).waitFor();
  await formatted.locator('code', { hasText: 'code' }).waitFor();
  if ((await formatted.locator('b').count()) !== 0) throw new Error('message text became markup');
  step('formatting is shown; markup in a message stays text');

  // The line of formats: folded until asked for, each button types its marks around the selection.
  if ((await olivia.getByTestId('formats').count()) !== 0) throw new Error('the formats are shown before anyone asked');
  await olivia.getByTestId('formats-toggle').click();
  await olivia.getByTestId('composer').fill('Still water');
  await olivia.getByTestId('composer').evaluate((el) => el.setSelectionRange(6, 11));
  await olivia.getByTestId('format-bold').click();
  await olivia.getByTestId('format-italic').click();
  const typed = await olivia.getByTestId('composer').evaluate((el) => [el.value, el.selectionStart, el.selectionEnd, document.activeElement === el]);
  if (JSON.stringify(typed) !== JSON.stringify(['Still ***water***', 9, 14, true])) throw new Error(`the formats typed ${JSON.stringify(typed)}`);
  await olivia.getByTestId('format-italic').click();
  await olivia.getByTestId('format-bold').click();
  await olivia.getByTestId('format-spoiler').click();
  if ((await olivia.getByTestId('composer').inputValue()) !== 'Still ||water||') throw new Error('a format did not take its marks away');
  await olivia.getByTestId('format-preview').locator('.spoiler', { hasText: 'water' }).waitFor();
  await shot(olivia, 'formats');
  await olivia.getByTestId('composer').fill('Still water');
  await olivia.getByTestId('format-preview').waitFor({ state: 'detached' });
  await olivia.getByTestId('composer').fill('');
  await olivia.getByTestId('formats-toggle').click();
  await olivia.getByTestId('formats').waitFor({ state: 'detached' });
  step('the formats type their marks around the selection, and take them away again');

  const copied = await gus.evaluate(() => {
    const texts = [...document.querySelectorAll('[data-testid="message"] .text')];
    const copy = () => {
      const data = new DataTransfer();
      document.querySelector('[role="log"]').querySelector('.text').dispatchEvent(
        new ClipboardEvent('copy', { clipboardData: data, bubbles: true, cancelable: true }),
      );
      return data.getData('text/plain');
    };
    const range = document.createRange();
    range.setStart(texts[0], 0);
    range.setEnd(texts[2], texts[2].childNodes.length);
    getSelection().removeAllRanges();
    getSelection().addRange(range);
    const many = copy();
    // A part of one message's text is left to the browser.
    const walker = document.createTreeWalker(texts[0], NodeFilter.SHOW_TEXT, (n) => (n.nodeValue.length > 7 ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_SKIP));
    const word = walker.nextNode();
    getSelection().setBaseAndExtent(word, 0, word, 7);
    const one = copy();
    getSelection().removeAllRanges();
    const style = (el) => getComputedStyle(el).userSelect;
    return {
      many,
      one,
      chrome: [document.querySelector('[data-testid="channel-title"]'), document.querySelector('.meta .author'), document.querySelector('[data-testid="composer"]')].map(style),
      text: style(texts[0]),
    };
  });
  const lines = copied.many.split('\n');
  const want = [/^Olivia \(.+\): Morning\. The water is calm today\.$/, /^Gus \(.+\): Then let us not disturb it\.$/, /^Olivia \(.+\): Some bold words, code and <b>no markup<\/b>\.$/];
  if (lines.length !== 3 || !want.every((re, i) => re.test(lines[i]))) throw new Error(`copied messages read ${JSON.stringify(copied.many)}`);
  if (copied.one !== '') throw new Error(`a part of one message was not left to the browser: ${JSON.stringify(copied.one)}`);
  if (copied.chrome.join() !== 'none,none,text' || copied.text !== 'text') throw new Error(`selectable: ${JSON.stringify(copied)}`);
  step('messages copy as "Name (time): text", one line each; names and labels cannot be selected');

  await formatted.hover();
  await formatted.getByTestId('message-reply').click();
  await gus.getByTestId('replying').waitFor();
  await say(gus, 'Noted.');
  await messageRow(olivia, 'Noted.').getByTestId('reply-quote').filter({ hasText: 'Olivia: Some bold words' }).waitFor();
  step('a reply shows what it answers');

  // A right click on a message: its menu, with what its toolbar does, and its entries do it.
  await formatted.locator('.text').click({ button: 'right' });
  const messageMenu = gus.getByTestId('message-menu');
  await messageMenu.waitFor();
  const entries = await messageMenu.getByRole('menuitem').evaluateAll((all) => all.map((b) => b.dataset.testid));
  if (entries.join() !== 'mm-copy-text,mm-select-all,mm-reply,mm-react') throw new Error(`the menu of someone else's message holds ${entries}`);
  await messageMenu.getByTestId('mm-reply').click();
  await messageMenu.waitFor({ state: 'detached' });
  await gus.getByTestId('replying').waitFor();
  await gus.getByTestId('replying').locator('button.link').click();
  await gus.getByTestId('replying').waitFor({ state: 'detached' });
  step('a right click on a message opens its menu, and Reply there answers it');

  await formatted.hover();
  await formatted.getByTestId('message-react').click();
  await gus.getByTestId('emoji-search').fill('thumbs up');
  await gus.getByTestId('emoji-picker').getByRole('button', { name: 'thumbs up' }).click();
  const chip = messageRow(olivia, 'no markup').getByTestId('reaction');
  await chip.filter({ hasText: '1' }).waitFor();
  await chip.click();
  await formatted.getByTestId('reaction').filter({ hasText: '2' }).waitFor();
  // The toolbar of the row below must not cover the reactions that hang above it.
  // Only a row that continues its author's last one lies close enough to do so.
  const noted = messageRow(gus, 'Noted.');
  await noted.hover();
  await noted.getByTestId('message-react').click();
  await gus.getByTestId('emoji-search').fill('thumbs up');
  await gus.getByTestId('emoji-picker').getByRole('button', { name: 'thumbs up' }).click();
  await noted.getByTestId('reaction').waitFor();
  await say(gus, 'And one more thing.');
  const below = gus.locator('.msg.reacted + .msg:not(.head)').first();
  await below.hover();
  const clash = await below.evaluate((row) => {
    const chips = row.previousElementSibling.querySelector('.reactions').getBoundingClientRect();
    const tools = row.querySelector('.tools').getBoundingClientRect();
    return tools.top < chips.bottom - 0.5 ? `${tools.top} < ${chips.bottom}` : '';
  });
  if (clash) throw new Error(`the toolbar covers the reactions of the row above: ${clash}`);
  await formatted.hover();
  await shot(gus, 'reactions');
  step('reactions are counted for everyone');

  // Olivia starts from a list with nothing unread, then looks elsewhere while Gus reacts.
  await olivia.getByTestId('inbox-bell').click();
  const readAll = olivia.getByTestId('inbox-read-all');
  if (await readAll.isEnabled()) await readAll.click();
  await olivia.getByTestId('inbox-count').waitFor({ state: 'detached' });
  await olivia.getByTestId('inbox-bell').click();
  await olivia.getByTestId('inbox').waitFor({ state: 'detached' });
  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-notifications').click();
  await formatted.hover();
  await formatted.getByTestId('message-react').click();
  await gus.getByTestId('emoji-search').fill('party popper');
  await gus.getByTestId('emoji-picker').getByRole('button', { name: 'party popper' }).click();
  await olivia.getByTestId('inbox-count').filter({ hasText: '1' }).waitFor();
  await olivia.keyboard.press('Escape');
  // Reading the channel reads what was said there, not a reaction to an older message.
  await olivia.waitForTimeout(300);
  await olivia.getByTestId('inbox-count').filter({ hasText: '1' }).waitFor();
  await olivia.getByTestId('inbox-bell').click();
  const reacted = olivia.getByTestId('inbox-entry').filter({ hasText: '🎉' });
  await reacted.filter({ hasText: 'Gus' }).filter({ hasText: 'no markup' }).waitFor();
  if ((await reacted.getAttribute('data-kind')) !== 'reaction') throw new Error('the entry is not a reaction');
  await shot(olivia, 'inbox');
  await olivia.getByTestId('inbox-read-all').click();
  await olivia.getByTestId('inbox-count').waitFor({ state: 'detached' });
  if (await olivia.getByTestId('inbox-read-all').isEnabled()) throw new Error('nothing is unread, yet all can be marked read');
  // Taken back, the reaction leaves the list.
  await formatted.getByTestId('reaction').filter({ hasText: '🎉' }).click();
  await reacted.waitFor({ state: 'detached' });
  await olivia.keyboard.press('Escape');
  await olivia.getByTestId('inbox').waitFor({ state: 'detached' });
  step('a reaction to my message is listed behind the bell, read with the rest, and gone when taken back');

  const mine = messageRow(olivia, 'no markup');
  await mine.hover();
  await mine.getByTestId('message-edit').click();
  await olivia.getByTestId('composer').fill('Some plain words.');
  await olivia.getByTestId('composer').press('Enter');
  const edited = messageRow(gus, 'Some plain words.');
  await edited.getByText('(edited)').waitFor();
  await waitFor('the edit to verify', async () => (await edited.getAttribute('data-verified')) === 'true');
  await messageRow(gus, 'Noted.').getByTestId('reply-quote').filter({ hasText: 'Olivia: Some plain words.' }).waitFor();
  step('an edit replaces the text everywhere and verifies');

  // Files.
  const png = Buffer.from(
    await olivia.evaluate(async () => {
      const c = document.createElement('canvas');
      c.width = 40;
      c.height = 30;
      const g = c.getContext('2d');
      g.fillStyle = '#c33';
      g.fillRect(0, 0, 40, 30);
      const blob = await new Promise((ok) => c.toBlob(ok, 'image/png'));
      return Array.from(new Uint8Array(await blob.arrayBuffer()));
    }),
  );
  await olivia.getByTestId('attach').waitFor();
  await olivia.getByTestId('attach-file').setInputFiles({ name: 'red.png', mimeType: 'image/png', buffer: png });
  await olivia.locator('[data-testid="chip"][data-state="done"]').waitFor();
  await olivia.getByTestId('composer').fill('A picture.');
  await olivia.getByTestId('composer').press('Enter');
  await olivia.getByTestId('chip').waitFor({ state: 'detached' });
  const pictured = messageRow(gus, 'A picture.');
  const img = pictured.getByTestId('file-image').locator('img');
  await waitFor('the thumbnail to load', async () => (await img.evaluate((i) => i.naturalWidth).catch(() => 0)) > 0);
  await waitFor('the picture message to verify', async () => (await pictured.getAttribute('data-verified')) === 'true');
  // Note which addresses the page lets go of.
  await gus.evaluate(() => {
    const revoke = URL.revokeObjectURL;
    window.revoked = [];
    URL.revokeObjectURL = (u) => (window.revoked.push(u), revoke(u));
  });
  await pictured.getByTestId('file-image').click();
  await gus.getByTestId('viewer').waitFor();
  const large = gus.getByTestId('viewer').locator('img[data-state="ready"]');
  await waitFor('the picture to open', async () => (await large.evaluate((i) => i.naturalWidth).catch(() => 0)) > 0);
  const largeSrc = await large.getAttribute('src');
  if (!largeSrc.startsWith('blob:')) throw new Error(`the viewer shows ${largeSrc}, not the checked picture`);
  // A picture smaller than the window shows at its own size, and zooms in place: by key and by wheel.
  const scale = () => gus.getByTestId('viewer-scale').innerText();
  if ((await scale()) !== '100%') throw new Error(`a small picture opens at ${await scale()}`);
  await gus.keyboard.press('+');
  await waitFor('the + key to zoom in', async () => (await scale()) === '125%');
  const box = await large.boundingBox();
  await gus.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await gus.mouse.wheel(0, -200);
  await waitFor('the wheel to zoom in', async () => parseInt(await scale(), 10) > 125);
  await gus.keyboard.press('0');
  await waitFor('0 to fit again', async () => (await scale()) === '100%');
  await large.dblclick();
  await waitFor('a double click to zoom to twice the size', async () => (await scale()) === '200%');
  if (!(await gus.getByTestId('viewer-external').getAttribute('href')).includes('/f/')) throw new Error('"open in browser" does not point at the file');
  await gus.keyboard.press('Escape');
  await gus.getByTestId('viewer').waitFor({ state: 'detached' });
  // The original is let go of when the viewer closes; only thumbnails are kept.
  const letGo = await gus.evaluate((u) => window.revoked.includes(u), largeSrc);
  if (!letGo) throw new Error('the opened picture stays in memory after the viewer closed');
  step('a picture attached to a message shows as a thumbnail for the others, and opens in a viewer that zooms');

  await olivia.getByTestId('attach-file').setInputFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('some notes\n') });
  await olivia.locator('[data-testid="chip"][data-state="done"]').waitFor();
  // A message with files and no text goes out as it is.
  await olivia.getByTestId('send').click();
  const noteTile = gus.getByTestId('file-tile').filter({ hasText: 'notes.txt' });
  await noteTile.waitFor();
  if (!(await noteTile.innerText()).includes('11 B')) throw new Error('the tile does not say how big the file is');
  const href = await noteTile.getByTestId('file-download').getAttribute('href');
  // A file of another server must not take the app's tab (and its call) away.
  if ((await noteTile.getByTestId('file-download').getAttribute('target')) !== '_blank') throw new Error('a download link opens in the app tab');
  const body = await gus.evaluate(async (u) => (await fetch(u)).text(), href);
  if (body !== 'some notes\n') throw new Error(`the download returned ${JSON.stringify(body)}`);
  step('a file that is no picture is offered for download');

  const notesMessage = gus.locator('[data-testid="message"]', { has: noteTile });
  await notesMessage.hover();
  await notesMessage.getByTestId('message-reply').click();
  await say(gus, 'Got the notes.');
  await messageRow(olivia, 'Got the notes.').getByTestId('reply-quote').filter({ hasText: 'Olivia: 📎 notes.txt' }).waitFor();
  step('a reply to a message that is only a file names the file');

  await olivia.getByTestId('attach-file').setInputFiles({ name: 'secret.png', mimeType: 'image/png', buffer: png });
  await olivia.getByTestId('chip-spoiler').click();
  await olivia.locator('[data-testid="chip"][data-state="done"]').waitFor();
  await olivia.getByTestId('composer').fill('Do not look.');
  await olivia.getByTestId('composer').press('Enter');
  const covered = messageRow(gus, 'Do not look.');
  await covered.getByTestId('file-spoiler').waitFor();
  if ((await covered.locator('[inert]').count()) !== 1) throw new Error('a covered spoiler can still be reached by keyboard');
  await covered.getByTestId('file-spoiler').click();
  await covered.getByTestId('file-spoiler').waitFor({ state: 'detached' });
  step('a spoiler stays covered until clicked');

  // More files than the server lets one member upload at once: the client takes turns.
  const chipsIn = (state) => olivia.locator(`[data-testid="chip"][data-state="${state}"]`).count();
  const parts = Array.from({ length: 6 }, (_, i) => ({ name: `part${i + 1}.txt`, mimeType: 'text/plain', buffer: Buffer.from(`part ${i + 1}\n`) }));
  await olivia.getByTestId('attach-file').setInputFiles(parts);
  await waitFor('the six uploads to end', async () => (await olivia.getByTestId('chip').count()) === 6 && (await chipsIn('uploading')) === 0);
  if ((await chipsIn('done')) !== 6) throw new Error(`${await chipsIn('failed')} of six uploads failed`);
  await olivia.getByTestId('composer').fill('Six parts.');
  await olivia.getByTestId('composer').press('Enter');
  const partTiles = messageRow(gus, 'Six parts.').getByTestId('file-tile');
  await waitFor('six files in one message', async () => (await partTiles.count()) === 6);
  step('six files attached at once all finish and arrive in one message');

  // A sound whose sender's system had no type for it: played by its name, the download still beside the player.
  {
    const flac = readFileSync(new URL('../native/tests/films/tone.flac', import.meta.url));
    await olivia.getByTestId('attach-file').setInputFiles({ name: 'tone.flac', mimeType: 'application/octet-stream', buffer: flac });
    await olivia.locator('[data-testid="chip"][data-state="done"]').waitFor();
    await olivia.getByTestId('composer').fill('Listen.');
    await olivia.getByTestId('composer').press('Enter');
    const listen = messageRow(gus, 'Listen.');
    await listen.getByTestId('file-play').click();
    await waitFor('the sound to be read', async () => (await listen.getByTestId('file-audio').evaluate((a) => a.duration)) > 0);
    const [kept] = await Promise.all([gus.waitForEvent('download'), listen.getByTestId('file-download').click()]);
    if (kept.suggestedFilename() !== 'tone.flac' || !readFileSync(await kept.path()).equals(flac)) throw new Error('what was saved beside the player is not the sound that was sent');
  }
  step('a sound sent without a type plays in its message, and is saved from beside its player');

  // Uploads removed half way give their place back: five in a row, more than the server's four.
  const held = [];
  await olivia.route('**/api/upload/**', (route) => held.push(route));
  for (let i = 0; i < 5; i++) {
    await olivia.getByTestId('attach-file').setInputFiles({ name: `stuck${i}.txt`, mimeType: 'text/plain', buffer: Buffer.from(`stuck ${i}\n`) });
    await waitFor('the upload to be under way', async () => held.length === i + 1);
    await olivia.getByTestId('chip-remove').click();
    await olivia.getByTestId('chip').waitFor({ state: 'detached' });
  }
  await olivia.unroute('**/api/upload/**');
  for (const route of held) await route.abort().catch(() => {});
  await olivia.getByTestId('attach-file').setInputFiles({ name: 'free.txt', mimeType: 'text/plain', buffer: Buffer.from('free\n') });
  await olivia.locator('[data-testid="chip"][data-state="done"]').waitFor();
  await olivia.getByTestId('chip-remove').click();
  await olivia.getByTestId('chip').waitFor({ state: 'detached' });
  step('uploads removed half way give their place back');

  const twice = { name: 'twice.txt', mimeType: 'text/plain', buffer: Buffer.from('twice\n') };
  await olivia.getByTestId('attach-file').setInputFiles(twice);
  await olivia.locator('[data-testid="chip"][data-state="done"]').waitFor();
  await olivia.getByTestId('attach-file').setInputFiles(twice);
  await olivia.getByText('That file is already attached.').waitFor();
  await waitFor('one chip for the same file', async () => (await olivia.getByTestId('chip').count()) === 1);

  // That notice fades after five seconds, and the line it stood on goes back to the messages:
  // they all move down by it. Not under a pointer that rests on one of them and was about to
  // press something there: the line stays, empty, until the pointer has left the messages.
  const rested = messageRow(olivia, 'Six parts.');
  const topOf = (row) => row.evaluate((el) => el.getBoundingClientRect().top);
  await rested.hover();
  const restedAt = await topOf(rested);
  await olivia.getByText('That file is already attached.').waitFor({ state: 'detached' });
  await olivia.getByTestId('notice-room').waitFor();
  if ((await topOf(rested)) !== restedAt) {
    throw new Error(`a notice that faded moved the message under the pointer from ${restedAt} to ${await topOf(rested)}`);
  }
  // Its toolbar, there only while the pointer is on the message, can still be pressed.
  await rested.getByTestId('message-reply').click({ trial: true, timeout: 5000 });
  await olivia.getByTestId('attach').hover();
  await olivia.getByTestId('notice-room').waitFor({ state: 'detached' });
  await waitFor('the messages to take the line back', async () => (await topOf(rested)) > restedAt);
  step('a notice that fades leaves the messages where they are under a pointer resting on them');

  await olivia.getByTestId('composer').fill('Once.');
  await olivia.getByTestId('composer').press('Enter');
  await messageRow(gus, 'Once.').getByTestId('file-tile').waitFor();
  step('the same file added twice is attached once');

  // File browser.
  await gus.getByTestId('server-menu').click();
  await gus.getByTestId('menu-notifications').waitFor();
  if ((await gus.getByTestId('open-files').count()) !== 0) throw new Error('a plain member is offered the file browser');
  await gus.keyboard.press('Escape');

  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('open-files').click();
  await olivia.getByTestId('files-tree').waitFor();
  // The owner starts at the files of all channels: a flat list that says where each one is.
  const placed = olivia.getByTestId('files-row').filter({ hasText: 'notes.txt' });
  await placed.waitFor();
  if ((await olivia.getByTestId('files-upload').count()) !== 0) throw new Error('an upload into all channels at once is offered');
  await olivia.getByTestId('files-filter').fill('no such file');
  await placed.waitFor({ state: 'detached' });
  await olivia.getByTestId('files-filter').fill('NOTES');
  await placed.getByTestId('files-channel').filter({ hasText: 'general' }).click();
  step('the owner finds a file among those of all channels and goes to its channel');
  await olivia.getByTestId('files-upload').waitFor();
  // No upload where the server takes none, nor where `attach` is missing: changed in the page's
  // own state for a moment, as the server would tell it.
  for (const change of ['uploads off', 'no attach']) {
    await olivia.evaluate((change) => {
      const conn = window.__schatter.servers[0];
      const [info, channels] = [conn.info, conn.channels];
      if (change === 'uploads off') conn.info = { ...info, limits: { ...info.limits, upload: 0 } };
      else conn.channels = channels.map((c) => ({ ...c, can: (c.can ?? ['view', 'send', 'manage_messages']).filter((p) => p !== 'attach') }));
      window.undoChange = () => ((conn.info = info), (conn.channels = channels));
    }, change);
    await olivia.getByTestId('files-upload').waitFor({ state: 'detached' });
    await olivia.evaluate(() => window.undoChange());
    await olivia.getByTestId('files-upload').waitFor();
  }
  step('the file browser offers no upload where uploads are off or not allowed');
  const notesRow = olivia.getByTestId('files-row').filter({ hasText: 'notes.txt' });
  await notesRow.waitFor();
  await notesRow.getByTestId('files-menu').click();
  if ((await olivia.getByTestId('files-download').getAttribute('target')) !== '_blank') throw new Error('the browser download opens in the app tab');
  await olivia.getByTestId('files-rename').click();
  await olivia.getByTestId('files-prompt-input').fill('todo.txt');
  await olivia.getByTestId('files-prompt-ok').click();
  await gus.getByTestId('file-tile').filter({ hasText: 'todo.txt' }).waitFor();
  const todoRow = olivia.getByTestId('files-row').filter({ hasText: 'todo.txt' });
  await todoRow.waitFor();
  await todoRow.getByTestId('files-menu').click();
  await olivia.getByTestId('files-move').click();
  await olivia.getByTestId('files-move-new').click();
  await olivia.getByTestId('files-prompt-input').fill('maps');
  await olivia.getByTestId('files-prompt-ok').click();
  await olivia.getByTestId('files-tree').getByText('maps').waitFor();
  step('a moderator finds the file in the browser, renames and moves it');

  await olivia.getByTestId('files-tree').getByText('maps').click();
  await olivia.getByTestId('files-input').setInputFiles({ name: 'dust.txt', mimeType: 'text/plain', buffer: Buffer.from('dust\n') });
  await olivia.getByTestId('files-row').filter({ hasText: 'dust.txt' }).waitFor();
  await gus.getByTestId('file-tile').filter({ hasText: 'dust.txt' }).waitFor();
  step('a file uploaded in the browser is announced in the channel');

  const goneBefore = await gus.getByTestId('file-gone').count();
  const goneRow = olivia.getByTestId('files-row').filter({ hasText: 'todo.txt' });
  await goneRow.getByTestId('files-menu').click();
  await olivia.getByTestId('files-delete').click();
  await olivia.getByTestId('files-confirm').click();
  await goneRow.waitFor({ state: 'detached' });
  await waitFor('the removed file to show in chat', async () => (await gus.getByTestId('file-gone').count()) === goneBefore + 1);
  step('a file deleted in the browser is marked as removed in chat');

  // While it is open the browser follows a message deleted in chat.
  await olivia.getByTestId('files-tree').getByText('general').click();
  await gus.getByTestId('attach-file').setInputFiles({ name: 'oops.txt', mimeType: 'text/plain', buffer: Buffer.from('oops\n') });
  await gus.locator('[data-testid="chip"][data-state="done"]').waitFor();
  await say(gus, 'Wrong file.');
  const oopsRow = olivia.getByTestId('files-row').filter({ hasText: 'oops.txt' });
  await oopsRow.waitFor();
  const wrong = messageRow(gus, 'Wrong file.');
  await wrong.hover();
  await wrong.getByTestId('message-delete').click();
  await gus.getByTestId('confirm-action').click();
  await oopsRow.waitFor({ state: 'detached' });
  await olivia.keyboard.press('Escape');
  await olivia.getByTestId('files-tree').waitFor({ state: 'detached' });
  // Closed, it asks for nothing more.
  const lists = () => olivia.sent.filter((f) => f.includes('"files_list"')).length;
  const listsBefore = lists();
  await gus.getByTestId('attach-file').setInputFiles({ name: 'later.txt', mimeType: 'text/plain', buffer: Buffer.from('later\n') });
  await gus.locator('[data-testid="chip"][data-state="done"]').waitFor();
  await say(gus, 'One more file.');
  await messageRow(olivia, 'One more file.').getByTestId('file-tile').waitFor();
  if (lists() !== listsBefore) throw new Error('the closed file browser still asks for files');
  step('the file browser follows deletions while open and asks for nothing once closed');

  // Files that go by themselves: chosen with the message, said under it, and asked anew each time.
  await gus.getByTestId('attach-file').setInputFiles({ name: 'hour.txt', mimeType: 'text/plain', buffer: Buffer.from('for an hour\n') });
  await gus.locator('[data-testid="chip"][data-state="done"]').waitFor();
  await gus.getByTestId('files-keep').selectOption('3600');
  await shot(gus, 'files-keep');
  await say(gus, 'Only for an hour.');
  const hourRow = messageRow(olivia, 'Only for an hour.');
  await hourRow.getByTestId('file-tile').waitFor();
  await hourRow.getByTestId('files-until').waitFor();
  if (await messageRow(olivia, 'One more file.').getByTestId('files-until').count()) throw new Error('a file kept for good says when it goes');
  await shot(olivia, 'files-until');
  await gus.getByTestId('attach-file').setInputFiles({ name: 'minute.txt', mimeType: 'text/plain', buffer: Buffer.from('for a minute\n') });
  await gus.locator('[data-testid="chip"][data-state="done"]').waitFor();
  if ((await gus.getByTestId('files-keep').inputValue()) !== '0') throw new Error('the next files would go by themselves too');
  // The shortest there is, which the menu does not offer; whether the server deleted it is looked at near the end.
  const minute = await gus.evaluate(() => {
    const conn = window.__schatter.servers[0];
    const file = window.__schatter.staged.of(conn.base, conn.activeChannel)[0].done;
    conn.sendMessage(conn.activeChannel, 'Only for a minute.', { files: [file], ttl: 60 });
    return { url: conn.fileUrl(file.h, file.n), at: Date.now() };
  });
  await gus.getByTestId('chip-remove').click();
  await messageRow(olivia, 'Only for a minute.').getByTestId('file-tile').waitFor();
  // Its time over, it reads as that and not as taken away.
  await olivia.evaluate(() => {
    const conn = window.__schatter.servers[0];
    const m = conn.logs[conn.activeChannel].items.find((x) => x.content === 'Only for an hour.');
    m.at -= 3600_000;
    m.files = [];
  });
  await hourRow.getByTestId('file-gone').filter({ hasText: 'File expired' }).waitFor();
  step('files can be sent for an hour only, say until when, and read as expired after it');

  // Gus looks elsewhere; Olivia mentions him.
  await gus.getByTestId('server-menu').click();
  await gus.getByTestId('menu-notifications').click();
  await olivia.getByTestId('composer').pressSequentially('Are you there @Gu');
  await olivia.getByTestId('mention-list').getByText('@Gus').waitFor();
  await olivia.getByTestId('composer').press('Enter');
  await olivia.getByTestId('composer').pressSequentially('?');
  await olivia.getByTestId('composer').press('Enter');
  await gus.getByTestId('mention-badge').filter({ hasText: '1' }).waitFor();
  await waitFor('the tab title to count the mention', async () => (await gus.title()) === '(1) Schatter');
  await gus.getByTestId('notify-server').selectOption('all');
  await gus.keyboard.press('Escape');
  const pinged = messageRow(gus, 'Are you there @Gus ?');
  await pinged.waitFor();
  await waitFor('the mention to be marked', async () => (await pinged.getAttribute('class')).includes('ping'));
  await gus.getByTestId('mention-badge').waitFor({ state: 'detached' });
  step('a mention is counted while away and marked when read');

  await gus.reload();
  await messageRow(gus, 'Are you there @Gus ?').waitFor();
  if ((await gus.getByTestId('mention-badge').count()) !== 0) throw new Error('read state was not kept');
  await gus.getByTestId('server-menu').click();
  await gus.getByTestId('menu-notifications').click();
  await waitFor('the setting to be kept', async () => (await gus.getByTestId('notify-server').inputValue()) === 'all');
  await gus.keyboard.press('Escape');
  step('what was read and the notification setting are kept by the server');

  await gus.getByTestId('user-menu').click();
  await gus.getByTestId('menu-dnd').click();
  await gus.getByTestId('dnd-on').waitFor();
  await gus.reload();
  await gus.getByTestId('dnd-on').waitFor();
  await gus.getByTestId('user-menu').click();
  if ((await gus.getByTestId('menu-dnd').getAttribute('aria-checked')) !== 'true') throw new Error('do not disturb is not shown as on');
  await gus.getByTestId('menu-dnd').click();
  await gus.getByTestId('dnd-on').waitFor({ state: 'detached' });
  await gus.keyboard.press('Escape');
  step('do not disturb is switched in the user panel and kept across a reload');

  // Enough messages that the first ones are no longer loaded, then jump back.
  await say(gus, 'An anchor far away.');
  await messageRow(olivia, 'An anchor far away.').hover();
  await messageRow(olivia, 'An anchor far away.').getByTestId('message-reply').click();
  const flood = (page, tag) =>
    page.evaluate(async (tag) => {
      const conn = window.__schatter.active;
      for (let i = 0; i < 35; i++) {
        conn.sendMessage(conn.activeChannel, `${tag} ${i}`);
        await new Promise((r) => setTimeout(r, i < 6 ? 30 : 520));
      }
    }, tag);
  await Promise.all([flood(olivia, 'filler-o'), flood(gus, 'filler-g')]);
  await say(olivia, 'Back to the anchor.');
  await gus.reload();
  // By its own text, not by a reply that quotes it.
  const anchor = gus
    .locator('[data-testid="message"]')
    .filter({ has: gus.locator('.text', { hasText: 'An anchor far away.' }) });
  const pointer = messageRow(gus, 'Back to the anchor.');
  await pointer.waitFor();
  if ((await anchor.count()) !== 0) throw new Error('the anchor should not be loaded');
  await pointer.getByTestId('reply-quote').filter({ hasText: 'Gus: An anchor far away.' }).click();
  await anchor.waitFor();
  await waitFor('the anchor to be in view', () => anchor.evaluate((el) => {
    const r = el.getBoundingClientRect();
    return r.top >= 0 && r.bottom <= window.innerHeight;
  }));
  await gus.getByTestId('jump-present').waitFor();
  await shot(gus, 'jump-present');
  if ((await messageRow(gus, 'Back to the anchor.').count()) !== 0) throw new Error('the view should be at the anchor');
  await gus.getByTestId('jump-present').click();
  await messageRow(gus, 'Back to the anchor.').waitFor();
  await gus.getByTestId('jump-present').waitFor({ state: 'detached' });
  step('a reply jumps to an original outside the loaded history, and back');

  // Scrolled up within what is loaded, the same line offers the way back. Until then a new
  // message leaves the view where it is.
  const newest = messageRow(gus, 'Back to the anchor.');
  const place = async () =>
    gus.evaluate((row) => {
      const log = document.querySelector('[role="log"]');
      return { row: row.getBoundingClientRect().top, fromEnd: log.scrollHeight - log.scrollTop - log.clientHeight };
    }, await newest.elementHandle());
  if ((await place()).fromEnd > 1) throw new Error('the view is not at the newest message to begin with');
  await gus.evaluate(() => (document.querySelector('[role="log"]').scrollTop -= 300));
  await gus.getByTestId('jump-present').waitFor();
  const reading = await place();
  await say(olivia, 'Anyone still here?');
  await messageRow(gus, 'Anyone still here?').waitFor({ state: 'attached' });
  await gus.waitForTimeout(300);
  const stayed = await place();
  if (stayed.row !== reading.row || stayed.fromEnd <= reading.fromEnd)
    throw new Error(`a new message moved the view of someone reading older ones: ${JSON.stringify({ reading, stayed })}`);
  await gus.getByTestId('jump-present').click();
  await gus.getByTestId('jump-present').waitFor({ state: 'detached' });
  const back = await place();
  if (back.fromEnd > 1) throw new Error(`"jump to present" left the view ${back.fromEnd} px above the newest message`);
  step('scrolled up, a line leads back to the newest message; until then new messages leave the view alone');

  const userId = (page) => page.evaluate(() => window.__schatter.identity.pub);
  const [oliviaId, gusId] = [await userId(olivia), await userId(gus)];

  // A server that lies.
  // Gus in another window, with what the server sends changed on the way. `lie` gets every
  // frame and rewrites it, and may take its time; the client has to tell by itself.
  const liedTo = async (lie) => {
    const context = await browser.newContext({ storageState: await gus.context().storageState(), colorScheme });
    await askForHandle(context);
    const page = await context.newPage();
    page.on('pageerror', (e) => {
      throw new Error(`[lied to] page error: ${e.message}`);
    });
    await page.routeWebSocket(/\/ws$/, (ws) => {
      const server = ws.connectToServer();
      // One after the other, so that a frame held back holds back those behind it.
      let turn = Promise.resolve();
      server.onMessage((data) => {
        turn = turn.then(async () => {
          const frame = JSON.parse(data);
          await lie(frame);
          try {
            ws.send(JSON.stringify(frame));
          } catch {
            /* the page has closed the connection or is gone */
          }
        });
      });
    });
    // The address Gus is at: what the browser keeps for him, his key included, it keeps by address.
    await page.goto(new URL(gus.url()).origin);
    return page;
  };

  // The challenge proves one id; `ready` then names another, for the client to pin and sign under.
  const pins = (page) => page.evaluate(() => localStorage.getItem('schatter.pins'));
  const posing = await liedTo((frame) => {
    if (frame.t === 'ready') frame.server.id = 'ab'.repeat(32);
  });
  await posing.getByText('then called itself another').waitFor();
  if ((await posing.getByTestId('composer').count()) !== 0) throw new Error('the client went on with a server that changed its id');
  if ((await pins(posing)) !== (await pins(gus))) throw new Error(`the pin was rewritten: ${await pins(posing)}`);
  await posing.context().close();
  step('a server that proves one identity and then names another is refused, and its pin stays');

  // The original of a reply that is not loaded comes by itself, in a `messages` frame; this
  // server gives it other words. The honest case is the reply to the anchor further up.
  const misquoted = await liedTo((frame) => {
    if (frame.t === 'messages') for (const m of frame.messages) m.content = 'I never said this.';
  });
  const misquote = messageRow(misquoted, 'Back to the anchor.').getByTestId('reply-quote');
  await misquote.filter({ hasText: 'could not be verified' }).waitFor();
  if ((await misquoted.getByText('I never said this.').count()) !== 0) throw new Error('words the server made up are shown as the author\'s');
  await misquoted.context().close();
  step('a reply does not show words the server made up for its original');

  // Reaction counts that come with history are the server's word until the client has fetched
  // the signed reactions and counted those. Olivia reacts; Gus loads the page anew.
  const praised = messageRow(olivia, 'Back to the anchor.');
  await praised.hover();
  await praised.getByTestId('message-react').click();
  await olivia.getByTestId('emoji-search').fill('thumbs up');
  await olivia.getByTestId('emoji-picker').getByRole('button', { name: 'thumbs up' }).click();
  await messageRow(gus, 'Back to the anchor.').getByTestId('reaction').filter({ hasText: '1' }).waitFor();
  const sentBefore = gus.sent.length;
  await gus.reload();
  const counted = messageRow(gus, 'Back to the anchor.');
  await counted.waitFor();
  await waitFor('the reactions to be checked', async () => (await counted.getAttribute('data-reactions')) === 'checked');
  const countedChip = counted.getByTestId('reaction');
  if (!(await countedChip.textContent()).includes('1')) throw new Error(`one reaction was given, the chip says ${await countedChip.textContent()}`);
  const giver = await countedChip.getAttribute('title');
  if (giver !== 'Olivia') throw new Error(`Olivia gave the reaction, the chip names ${giver}`);
  // Looking again, as every scroll does, asks for nothing a second time.
  await gus.locator('.messages').evaluate((el) => {
    el.scrollTop -= 200;
    el.scrollTop = el.scrollHeight;
  });
  await gus.waitForTimeout(500);
  const askedFor = gus.sent
    .slice(sentBefore)
    .map((f) => JSON.parse(f))
    .filter((f) => f.t === 'reactions_get')
    .map((f) => f.id);
  if (askedFor.length === 0 || new Set(askedFor).size !== askedFor.length)
    throw new Error(`the signed reactions were asked for ${askedFor.length} times: ${askedFor}`);
  step('reaction counts from history are counted again from the signed reactions, once, and name who reacted');

  // A server that counts more than were given, and adds a reaction nobody gave. While the signed
  // reactions are held back both show as the server's word; once they are counted both are gone.
  let letThrough;
  const heldBack = new Promise((ok) => (letThrough = ok));
  const inflated = await liedTo(async (frame) => {
    if (frame.t === 'history') {
      for (const m of frame.messages) {
        if (m.reactions) m.reactions = [...m.reactions.map((r) => ({ ...r, n: 99 })), { e: '🎉', n: 7, me: false }];
      }
    }
    if (frame.t === 'reactions') await heldBack;
  });
  const padded = messageRow(inflated, 'Back to the anchor.');
  await padded.getByTestId('reaction').filter({ hasText: '99' }).waitFor();
  const asServerSays = await padded.evaluate((row) => ({
    state: row.dataset.reactions,
    chips: [...row.querySelectorAll('[data-testid="reaction"]')].map((c) => ({
      text: c.textContent.replace(/\s+/g, ''),
      marked: c.classList.contains('unchecked') && c.title.startsWith('Counted by the server'),
    })),
  }));
  if (asServerSays.state !== 'unchecked' || asServerSays.chips.length !== 2 || asServerSays.chips.some((c) => !c.marked))
    throw new Error(`counts nobody checked are not marked as the server's word: ${JSON.stringify(asServerSays)}`);
  letThrough();
  await waitFor('the signed reactions to be counted', async () => (await padded.getAttribute('data-reactions')) === 'checked');
  const signedOnly = (await padded.getByTestId('reaction').allTextContents()).map((c) => c.replace(/\s+/g, ''));
  if (signedOnly.length !== 1 || !signedOnly[0].endsWith('1') || signedOnly[0].endsWith('99'))
    throw new Error(`one reaction was signed, the message shows ${signedOnly}`);
  await inflated.context().close();
  step('reactions a server made up are marked as its word, and gone once the signed ones are counted');

  // A private channel.
  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-groups').click();
  await olivia.getByTestId('group-name').fill('crew');
  await olivia.getByTestId('group-create').click();
  await olivia.getByText('0 members').waitFor();
  await olivia.keyboard.press('Escape');
  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-new-text').click();
  await olivia.getByTestId('channel-name-input').fill('hideout');
  await olivia.getByTestId('channel-create-submit').click();
  await gus.getByTestId('channel-hideout').waitFor();
  await channelMenu(olivia, 'hideout', 'cm-settings');
  await olivia.getByTestId('visible-to').selectOption('custom');
  await olivia.getByTestId('acl-group-crew').check();
  await olivia.getByTestId('acl-save').click();
  await olivia.getByTestId('acl-view').filter({ hasText: 'crew' }).waitFor();
  await olivia.getByTestId('channel-topic').fill('Only for the crew');
  await olivia.getByTestId('channel-save').click();
  await olivia.keyboard.press('Escape');
  await gus.getByTestId('channel-hideout').waitFor({ state: 'detached' });
  step('a channel restricted to a group disappears for everyone else');

  await olivia.getByTestId('channel-hideout').click();
  await say(olivia, 'Welcome to the hideout.');
  // What is done seldom is in a person's menu: a right click away.
  await openGuests(olivia);
  await olivia.getByTestId(`member-${gusId}`).click({ button: 'right' });
  await olivia.getByTestId('member-group-crew').check();
  await olivia.keyboard.press('Escape');
  await gus.getByTestId('channel-hideout').click();
  await messageRow(gus, 'Welcome to the hideout.').waitFor();
  await gus.getByTestId('topic').filter({ hasText: 'Only for the crew' }).waitFor();
  await say(gus, 'Glad to be in.');
  await messageRow(olivia, 'Glad to be in.').waitFor();
  for (const page of [olivia, gus]) await page.getByTestId('channel-general').click();
  step('joining the group opens the channel, with its history and topic');

  // A name picked from the list belongs to the draft it was picked in: something sent in
  // another channel in between does not turn it back into plain text.
  await gus.getByTestId('composer').pressSequentially('Held back for @Oli');
  await gus.getByTestId('mention-list').getByText('@Olivia').waitFor();
  await gus.getByTestId('composer').press('Enter');
  await gus.getByTestId('channel-hideout').click();
  await say(gus, 'Meanwhile in the hideout.');
  await messageRow(gus, 'Meanwhile in the hideout.').waitFor();
  await gus.getByTestId('channel-general').click();
  await waitFor('the draft to be back', async () => (await gus.getByTestId('composer').inputValue()) === 'Held back for @Olivia ');
  await gus.getByTestId('composer').press('Enter');
  await messageRow(olivia, 'Held back for').locator('.at.me').waitFor();
  step('a mention picked in a draft is still one after a message sent in another channel');

  // A direct message.
  // A third person is there before it is written, connected like the two: what they say to
  // each other must not reach her.
  const mei = await person('Mei', inviteLink);
  const meiId = await userId(mei);
  await gus.getByTestId(`member-${oliviaId}`).click();
  await gus.getByTestId('member-message').click();
  await gus.getByTestId('channel-title').filter({ hasText: 'Olivia' }).waitFor();
  await gus.getByTestId('dm-notice').waitFor();
  if ((await gus.getByTestId('attach').count()) !== 0) throw new Error('a direct message offers files');
  await say(gus, 'Psst, only for you.');
  // The server's icon does not count it; the direct messages' place does.
  await olivia.getByTestId('rail-dms').locator('.count').filter({ hasText: '1' }).waitFor();
  await toDms(olivia);
  if ((await olivia.locator('[data-testid="channel-general"]').count()) !== 0) throw new Error('the direct messages show channels');
  await olivia.getByTestId('dm-badge').filter({ hasText: '1' }).waitFor();
  // Whom to write to is chosen in the direct messages themselves, without going back to a server.
  await olivia.getByTestId('dm-new').click();
  await olivia.getByTestId('dm-new-search').fill('zzz');
  await olivia.getByTestId('dm-new-none').waitFor();
  await olivia.getByTestId('dm-new-search').fill('gu');
  if ((await olivia.getByTestId(`dm-new-${meiId}`).count()) !== 0) throw new Error('the search for someone to write to leaves in who does not match');
  await olivia.getByTestId(`dm-new-${gusId}`).click();
  await olivia.getByTestId('channel-title').filter({ hasText: 'Gus' }).waitFor();
  await messageRow(olivia, 'Psst, only for you.').waitFor();
  await waitFor('the direct message to verify', async () =>
    (await messageRow(olivia, 'Psst, only for you.').getAttribute('data-verified')) === 'true');
  await say(olivia, 'Heard.');
  await messageRow(gus, 'Heard.').waitFor();
  await olivia.getByTestId('dm-badge').waitFor({ state: 'detached' });
  await shot(gus, 'direct-message');
  // One conversation is made quiet, and heard again, from the menu of whom it is with: what comes
  // in is counted, and does not go on the list behind the bell.
  const quietly = async (page, id, label) => {
    await page.getByTestId(`dm-${id}`).click({ button: 'right' });
    await page.getByTestId('member-dm-mute').filter({ hasText: label }).waitFor();
  };
  const level = () => olivia.evaluate((id) => {
    const conn = window.__schatter.active ?? window.__schatter.servers[0];
    return conn.notifyLevel(conn.dmWith(id).id);
  }, gusId);
  const listed = () => olivia.evaluate(() => window.__schatter.inbox.entries.filter((e) => e.kind === 'dm').length);
  await quietly(olivia, gusId, /^Mute/);
  await olivia.getByTestId('member-dm-mute').click();
  await waitFor('the conversation to be quiet', async () => (await level()) === 'none');
  await toServer(olivia);
  await olivia.getByTestId('channel-general').click();
  const listedBefore = await listed();
  await say(gus, 'Said quietly.');
  await olivia.getByTestId('rail-dms').locator('.count').filter({ hasText: '1' }).waitFor();
  if ((await listed()) !== listedBefore) throw new Error('a muted conversation went on the list behind the bell');
  await toDms(olivia);
  await quietly(olivia, gusId, /^Unmute/);
  await olivia.getByTestId('member-dm-mute').click();
  await waitFor('the conversation to be heard again', async () => (await level()) === 'all');
  await olivia.getByTestId(`dm-${gusId}`).click();
  await messageRow(olivia, 'Said quietly.').waitFor();
  await olivia.getByTestId('dm-badge').waitFor({ state: 'detached' });
  step('one conversation is muted and heard again from the menu of whom it is with');
  // Mei asks the server something now. Its answer comes after everything it sent her before,
  // so by then whatever she was sent because of the conversation has arrived.
  const conversation = await gus.evaluate(() => window.__schatter.active.activeChannel);
  const answers = () => mei.received.filter((frame) => JSON.parse(frame).t === 'members').length;
  const answersBefore = answers();
  await mei.evaluate(() => window.__schatter.active.send({ t: 'members_get', ids: [] }));
  await waitFor('the server to answer Mei', () => answers() > answersBefore);
  const leaked = mei.received.find((frame) => [conversation, 'Psst, only for you.', 'Heard.'].some((part) => frame.includes(part)));
  if (leaked) throw new Error(`a direct message between two others was sent to a third: ${leaked.slice(0, 300)}`);
  if ((await mei.locator('[data-testid^="dm-"]').count()) > 0 || (await messageRow(mei, 'Psst, only for you.').count()) > 0) {
    throw new Error('a third person is shown a conversation between two others');
  }
  for (const page of [olivia, gus]) {
    await toServer(page);
    await page.getByTestId('channel-general').click();
  }
  step('a direct message reaches the other person; a third who is connected is sent nothing of it and shown nothing of it');

  // A poke.
  await gus.getByTestId(`member-${oliviaId}`).click();
  await gus.getByTestId('member-poke').click();
  await gus.getByTestId('poke-text').fill('The boat is here.');
  await gus.getByTestId('poke-send').click();
  const poke = olivia.getByTestId('poke');
  await poke.filter({ hasText: 'Gus pokes you' }).getByTestId('poke-message').filter({ hasText: 'The boat is here.' }).waitFor();
  if ((await gus.getByTestId('poke').count()) !== 0) throw new Error('the one who poked is shown the poke');
  await shot(olivia, 'poke');
  await poke.getByTestId('poke-dismiss').click();
  await poke.waitFor({ state: 'detached' });
  step('a poke reaches the one it is for, with its line, until dismissed');

  // --- an ephemeral message -------------------------------------------------
  // Text and a file large enough to go in pieces, to whoever is here, kept by nobody.
  const secret = randomBytes(300 * 1024);
  await olivia.getByTestId('eph-toggle').click();
  await olivia.getByTestId('eph-mode').waitFor();
  await olivia.getByTestId('attach-file').setInputFiles({ name: 'key.bin', mimeType: 'application/octet-stream', buffer: secret });
  await olivia.getByTestId('composer').fill('The door code is 4711.');
  await olivia.getByTestId('composer').press('Enter');
  const ephAtGus = gus.locator('[data-testid="eph"]', { hasText: 'The door code is 4711.' });
  await ephAtGus.locator('[data-testid="eph-file"][data-state="done"]').waitFor();
  const [download] = await Promise.all([gus.waitForEvent('download'), ephAtGus.getByTestId('eph-download').click()]);
  if (download.suggestedFilename() !== 'key.bin') throw new Error(`the ephemeral file is saved as ${download.suggestedFilename()}`);
  const arrived = readFileSync(await download.path());
  if (Buffer.compare(arrived, secret) !== 0) throw new Error('the ephemeral file arrived different');
  // Mei is here too, and gets it as well.
  await mei.locator('[data-testid="eph"]', { hasText: 'The door code is 4711.' }).waitFor();
  await olivia.getByTestId('eph-status').filter({ hasText: 'Reached 2 other people' }).waitFor();
  await shot(gus, 'ephemeral');
  // Neither its text nor its file lies anywhere in the server's data directory.
  const holds = (dir, needle) =>
    readdirSync(dir, { withFileTypes: true }).some((e) =>
      e.isDirectory() ? holds(join(dir, e.name), needle) : readFileSync(join(dir, e.name)).includes(needle),
    );
  if (holds(dataDir, 'door code is 4711') || holds(dataDir, secret.subarray(1000, 1064))) {
    throw new Error('an ephemeral message was written to the data directory');
  }
  if ((await messageRow(gus, 'door code is 4711').count()) !== 0) throw new Error('an ephemeral message became a message');
  await ephAtGus.getByTestId('eph-dismiss').click();
  await ephAtGus.waitFor({ state: 'detached' });
  await olivia.getByTestId('eph-toggle').click();
  await olivia.getByTestId('eph-mode').waitFor({ state: 'detached' });
  step('an ephemeral message and its file reach whoever is here, as signed, and are stored nowhere');

  // A sound and a film in one play in it, the download beside each player, and fall silent with it.
  await olivia.getByTestId('eph-toggle').click();
  await olivia.getByTestId('eph-mode').waitFor();
  const media = ['tone.flac', 'vp8-vorbis.webm'].map((name) => ({
    name,
    mimeType: 'application/octet-stream',
    buffer: readFileSync(new URL(`../native/tests/films/${name}`, import.meta.url)),
  }));
  await olivia.getByTestId('attach-file').setInputFiles(media);
  await olivia.getByTestId('composer').fill('Only for a moment.');
  await olivia.getByTestId('composer').press('Enter');
  const passing = gus.locator('[data-testid="eph"]', { hasText: 'Only for a moment.' });
  await waitFor('both files', async () => (await passing.locator('[data-testid="eph-file"][data-state="done"]').count()) === 2);
  await passing.getByTestId('eph-play').first().click();
  await passing.getByTestId('eph-play').click();
  await waitFor('the sound to be read', async () => (await passing.getByTestId('eph-audio').evaluate((a) => a.duration)) > 0);
  await waitFor('the film to be read', async () => (await passing.getByTestId('eph-video').evaluate((v) => v.videoWidth)) > 0);
  if ((await passing.getByTestId('eph-download').count()) !== 2) throw new Error('a file that plays lost its download');
  await shot(gus, 'ephemeral-playing');
  const player = await passing.getByTestId('eph-video').elementHandle();
  await player.evaluate((v) => ((v.loop = true), v.play()));
  await passing.getByTestId('eph-dismiss').click();
  await passing.waitFor({ state: 'detached' });
  await waitFor('the film to stop with its message', () => player.evaluate((v) => v.paused));
  await olivia.getByTestId('eph-toggle').click();
  await olivia.getByTestId('eph-mode').waitFor({ state: 'detached' });
  step('a sound and a film in an ephemeral message play there, and stop when it goes');

  // What was typed to be ephemeral is not kept as a draft: back in the channel, it would be sent
  // as an ordinary message.
  await olivia.getByTestId('eph-toggle').click();
  await olivia.getByTestId('composer').fill('The safe opens with 0815.');
  await olivia.getByTestId('channel-hideout').click();
  await olivia.getByTestId('channel-general').click();
  await olivia.getByTestId('composer').waitFor();
  if ((await olivia.getByTestId('composer').inputValue()) !== '' || (await olivia.getByTestId('eph-mode').count()) !== 0) {
    throw new Error('what was typed to be ephemeral came back as a draft');
  }
  step('what was typed to be ephemeral is not kept as a draft');

  // Putting conversations away, and folding the lists.
  const gusRow = olivia.getByTestId(`dm-${gusId}`);
  const dmsFold = olivia.getByTestId('dms-fold');
  const archiveFold = olivia.getByTestId('archive-fold');
  const folded = (fold, want) =>
    waitFor(`the list to be ${want ? 'folded' : 'open'}`, async () =>
      (await fold.getAttribute('aria-expanded')) === String(!want));
  const inChat = (page, name) => page.getByTestId('channel-title').filter({ hasText: name }).waitFor();

  // The button is reached with the keyboard and shows itself there, without a pointer over it.
  await toDms(olivia);
  await gusRow.focus();
  await olivia.keyboard.press('Tab');
  const reached = await olivia
    .getByTestId(`dm-archive-${gusId}`)
    .evaluate((el) => el === document.activeElement && getComputedStyle(el).opacity === '1');
  if (!reached) throw new Error('the archive button is not reached, or not shown, by keyboard');
  await olivia.keyboard.press('Enter');
  // The archive starts folded: one line under the channels' own lists.
  await folded(archiveFold, true);
  if ((await gusRow.count()) !== 0 || (await dmsFold.count()) !== 0) throw new Error('an archived conversation is still listed');
  await archiveFold.click();
  await folded(archiveFold, false);
  await olivia.getByTestId(`dm-unarchive-${gusId}`).waitFor();
  await shot(olivia, 'archive');
  step('an archived conversation leaves the list and waits in the archive');

  await gusRow.click();
  await inChat(olivia, 'Gus');
  await archiveFold.click();
  await folded(archiveFold, true);
  await gusRow.waitFor({ state: 'detached' });
  await inChat(olivia, 'Gus');
  await messageRow(olivia, 'Psst, only for you.').waitFor();
  await archiveFold.click();
  await folded(archiveFold, false);
  if ((await gusRow.getAttribute('aria-current')) !== 'page') throw new Error('the open conversation is not marked in the archive');
  await archiveFold.click();
  await folded(archiveFold, true);
  step('the archive folds and unfolds while a conversation in it is open, and the conversation stays open');

  await toServer(olivia);
  await olivia.getByTestId('channel-general').click();
  await toDms(gus);
  await gus.getByTestId(`dm-${oliviaId}`).click();
  await say(gus, 'Are you still there?');
  await olivia.getByTestId('rail-dms').locator('.count').filter({ hasText: '1' }).waitFor();
  await toDms(olivia);
  await gusRow.getByTestId('dm-badge').filter({ hasText: '1' }).waitFor();
  await archiveFold.waitFor({ state: 'detached' });
  step('a new message brings an archived conversation back into the list');

  await dmsFold.click();
  await folded(dmsFold, true);
  await gusRow.waitFor({ state: 'detached' });
  await olivia.getByTestId('dms-fold-badge').filter({ hasText: '1' }).waitFor();
  await olivia.reload();
  await olivia.getByTestId('composer').waitFor();
  await toDms(olivia);
  await folded(dmsFold, true);
  if ((await gusRow.count()) !== 0) throw new Error('the direct messages did not stay folded');
  await olivia.locator('[data-testid="dms-fold-badge"], [data-testid="dms-fold-unread"]').waitFor();
  await dmsFold.click();
  await folded(dmsFold, false);
  await gusRow.click();
  await messageRow(olivia, 'Are you still there?').waitFor();
  step('the direct messages fold away, say that something in them is unread, and stay folded over a reload');

  await olivia.getByTestId(`dm-archive-${gusId}`).click();
  await folded(archiveFold, true);
  await inChat(olivia, 'Gus');
  await say(olivia, 'I am.');
  await gusRow.waitFor();
  await archiveFold.waitFor({ state: 'detached' });
  await messageRow(gus, 'I am.').waitFor();
  step('writing into an archived conversation brings it back as well');

  await olivia.getByTestId(`dm-archive-${gusId}`).click();
  await archiveFold.click();
  await folded(archiveFold, false);
  await olivia.reload();
  await olivia.getByTestId('composer').waitFor();
  await toDms(olivia);
  await folded(archiveFold, false);
  if ((await dmsFold.count()) !== 0) throw new Error('the conversation did not stay archived');
  await olivia.getByTestId(`dm-unarchive-${gusId}`).click();
  await olivia.getByTestId(`dm-archive-${gusId}`).waitFor();
  await archiveFold.waitFor({ state: 'detached' });
  for (const page of [olivia, gus]) {
    await toServer(page);
    await page.getByTestId('channel-general').click();
  }
  step('the archive is kept over a reload, open as it was left, and a conversation is taken out of it by hand');

  // Clients before kept the archive in the browser, and the folded list as `dmFolded`.
  // What is unread is not put away, so the conversation is read first, as far as the server knows.
  await toDms(gus);
  await gus.getByTestId(`dm-${oliviaId}`).click();
  await say(gus, 'Still here.');
  await toServer(gus);
  await gus.getByTestId('channel-general').click();
  await toDms(olivia);
  await gusRow.click();
  await messageRow(olivia, 'Still here.').waitFor();
  const readTo = await olivia.evaluate((id) => window.__schatter.active.channel(id).last_seq, conversation);
  await waitFor('the server to know it is read', () =>
    olivia.received.some((frame) => frame.includes(`"t":"read","channel":"${conversation}","seq":${readTo}`)) || null);
  await toServer(olivia);
  await olivia.getByTestId('channel-general').click();
  const oldKey = await olivia.evaluate((gus) => {
    const conn = window.__schatter.active;
    const key = `schatter.archived.${conn.info.id}`;
    localStorage.setItem(key, JSON.stringify([conn.channels.find((c) => c.peer === gus).id]));
    return key;
  }, gusId);
  await olivia.reload();
  await olivia.getByTestId('composer').waitFor();
  await toDms(olivia);
  await archiveFold.waitFor();
  if ((await dmsFold.count()) !== 0) throw new Error('a conversation archived in the browser is not archived on the server');
  if ((await olivia.evaluate((key) => localStorage.getItem(key), oldKey)) !== null) throw new Error('the old archive is kept');
  // Open as it was left above.
  await olivia.getByTestId(`dm-unarchive-${gusId}`).click();
  await archiveFold.waitFor({ state: 'detached' });
  await olivia.evaluate(() => {
    const { dmsFolded, ...rest } = JSON.parse(localStorage.getItem('schatter.settings') ?? '{}');
    localStorage.setItem('schatter.settings', JSON.stringify({ ...rest, dmFolded: true }));
  });
  await olivia.reload();
  await olivia.getByTestId('composer').waitFor();
  await toDms(olivia);
  await folded(dmsFold, true);
  await dmsFold.click();
  await folded(dmsFold, false);
  step('the archive and the folded list of a client from before carry over');

  // Pictures and who is connected how.
  for (const page of [olivia, gus]) await toServer(page);
  const dot = {
    name: 'dot.png',
    mimeType: 'image/png',
    buffer: Buffer.from(
      'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==',
      'base64',
    ),
  };
  const shown = (page, selector) =>
    waitFor(`a picture at ${selector}`, () =>
      page.evaluate((sel) => (document.querySelector(sel)?.naturalWidth > 0 ? true : null), selector),
    );
  await gus.getByTestId('open-settings').click();
  await gus.getByTestId('avatar-file').setInputFiles(dot);
  await gus.getByTestId('avatar-remove').waitFor();
  await gus.keyboard.press('Escape');
  await shown(olivia, `[data-testid="member-${gusId}"] img`);
  await shown(gus, '[data-testid="open-settings"] img');
  step('a member sets a picture and the others see it');

  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-rename').click();
  await olivia.getByTestId('icon-file').setInputFiles(dot);
  await olivia.getByTestId('icon-remove').waitFor();
  await olivia.getByTestId('sound-slots-member').fill('3');
  await olivia.getByTestId('sound-slots-member').blur();
  await gus.waitForFunction(() => window.__schatter.active.soundboard.slots.member === 3);
  await olivia.keyboard.press('Escape');
  await shown(gus, 'nav[aria-label="Servers"] img');
  // The picture also heads the channel list, as wide as the list, and folds away.
  await shown(gus, '[data-testid="server-banner"] img');
  const banner = await gus.evaluate(() => {
    const img = document.querySelector('[data-testid="server-banner"] img').getBoundingClientRect();
    const list = document.querySelector('[data-testid="server-banner"]').parentElement.getBoundingClientRect();
    return [Math.round(img.width), Math.round(list.width)];
  });
  if (banner[0] < banner[1] - 24) throw new Error(`the server picture is ${banner[0]} wide in a list of ${banner[1]}`);
  await shot(gus, 'server-banner');
  await gus.getByTestId('server-banner').click();
  await gus.locator('[data-testid="server-banner"] img').waitFor({ state: 'detached' });
  await gus.getByTestId('server-banner').click();
  await shown(gus, '[data-testid="server-banner"] img');
  step('the owner gives the server a picture and says how many sounds members keep');

  // A server's name may be as long as the server says, which is longer than a person's: it
  // is typed and kept whole. A hidden character in it is refused where it is typed.
  const longName = 'Still Water, where nobody is in a hurry';
  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-rename').click();
  await olivia.getByTestId('server-name').fill(`Still${String.fromCodePoint(0x200b)}Water`);
  await olivia.getByTestId('name-error').waitFor();
  if (!(await olivia.getByTestId('server-name-save').isDisabled())) throw new Error('a name with a hidden character can be saved');
  await olivia.getByTestId('server-name').fill('');
  await olivia.getByTestId('server-name').pressSequentially(longName);
  await olivia.getByTestId('name-error').waitFor({ state: 'detached' });
  await olivia.getByTestId('server-name-save').click();
  await gus.getByTestId('server-menu').filter({ hasText: longName }).waitFor();
  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-rename').click();
  await olivia.getByTestId('server-name').fill('Still Water');
  await olivia.getByTestId('server-name-save').click();
  await waitFor('the name to be back', async () => (await gus.getByTestId('server-menu').innerText()).trim() === 'Still Water');
  step('a server name longer than a person\'s is kept whole; a hidden character in it is refused');

  // How someone is connected is asked of the server only once it is asked for here.
  const askedPresence = () => olivia.sent.filter((f) => f.includes('"presence_get"')).length;
  const askedBefore = askedPresence();
  await olivia.getByTestId(`member-${gusId}`).click({ button: 'right' });
  await olivia.getByTestId('presence-details').waitFor();
  if ((await olivia.getByTestId('presence').count()) > 0 || askedPresence() !== askedBefore) {
    throw new Error('the menu of a member asks how they are connected before anyone wanted to know');
  }
  await olivia.getByTestId('presence-details').click();
  await olivia.getByTestId('presence-online').waitFor();
  await olivia.getByText('Member since').waitFor();
  await shot(olivia, 'member-details');
  await olivia.keyboard.press('Escape');
  await olivia.getByTestId('person-menu').waitFor({ state: 'detached' });
  step('the menu of a member says since when someone is connected, with details, on request');

  // The settings are groups behind tabs: one is shown, the arrow keys move between them, and
  // the tab that has the focus is the one whose page is there.
  await olivia.getByTestId('open-settings').click();
  const tabState = (page) =>
    page.evaluate(() => {
      const tabs = [...document.querySelectorAll('[role="tablist"][aria-label="Settings"] [role="tab"]')];
      const on = tabs.filter((t) => t.getAttribute('aria-selected') === 'true');
      const pane = document.querySelector('[role="tabpanel"]');
      return {
        tabs: tabs.length,
        chosen: on.map((t) => t.dataset.testid).join(),
        reachable: tabs.filter((t) => t.tabIndex === 0).map((t) => t.dataset.testid).join(),
        focused: document.activeElement?.dataset.testid ?? '',
        names: on[0] && pane?.getAttribute('aria-labelledby') === on[0].id && on[0].getAttribute('aria-controls') === pane.id,
      };
    });
  const onTab = async (page, id, how) => {
    const t = await tabState(page);
    if (t.chosen !== `settings-tab-${id}` || t.reachable !== t.chosen || !t.names) {
      throw new Error(`${how}: expected the tab ${id} alone chosen, in the tab order and naming its page: ${JSON.stringify(t)}`);
    }
    return t;
  };
  if ((await onTab(olivia, 'profile', 'the settings open')).tabs < 5) throw new Error('the settings have fewer than five tabs');
  await olivia.getByTestId('settings-name').waitFor();
  if (await olivia.getByTestId('mic-test').count()) throw new Error('the voice settings are shown on the profile tab');
  await olivia.getByTestId('settings-tab-profile').focus();
  await olivia.keyboard.press('ArrowDown');
  if ((await onTab(olivia, 'voice', 'arrow down')).focused !== 'settings-tab-voice') throw new Error('the arrow key chose a tab and left the focus behind');
  await olivia.getByTestId('mic-test').waitFor();
  if (await olivia.getByTestId('settings-name').count()) throw new Error('the profile is still shown on the voice tab');
  await olivia.keyboard.press('End');
  await onTab(olivia, 'about', 'End');
  await olivia.getByTestId('version').waitFor();
  await olivia.keyboard.press('ArrowRight');
  await onTab(olivia, 'profile', 'arrow right on the last tab');
  await olivia.keyboard.press('ArrowLeft');
  await olivia.keyboard.press('Home');
  await onTab(olivia, 'profile', 'Home');
  await olivia.getByTestId('settings-tab-voice').click();
  await olivia.keyboard.press('Escape');
  await olivia.getByTestId('open-settings').click();
  await onTab(olivia, 'voice', 'the settings opened again');
  step('the settings are tabs: one page at a time, moved by arrow keys, and they open where they were left');

  // A word that needs explaining says so on hover and on keyboard focus, is tied to its
  // explanation for a screen reader, and the dialog does not cut the explanation off.
  const term = olivia.getByTestId('settings-panel').locator('.term').first();
  const tipOf = async (page, el) => {
    const id = await el.getAttribute('aria-describedby');
    const tip = page.locator(`[id="${id}"]`);
    if (!id || (await tip.getAttribute('role')) !== 'tooltip' || !(await tip.textContent()).trim()) {
      throw new Error('an explained term is not described by a tooltip with words in it');
    }
    return tip;
  };
  // All of it inside the window, and nothing lying over it.
  const whole = (tip) =>
    tip.evaluate((el) => {
      const r = el.getBoundingClientRect();
      const inside = r.left >= 0 && r.top >= 0 && r.right <= innerWidth && r.bottom <= innerHeight;
      // Its corners are round: looked at a little way in.
      const ends = [[r.left + 12, r.top + 6], [r.right - 12, r.bottom - 6]];
      return inside && ends.every(([x, y]) => el.contains(document.elementFromPoint(x, y)));
    });
  const tip = await tipOf(olivia, term);
  if (await tip.isVisible()) throw new Error('an explanation is shown before anyone asked');
  await term.hover();
  await tip.waitFor();
  if (!(await whole(tip))) throw new Error('the explanation is cut off or covered');
  await shot(olivia, 'settings-term');
  await olivia.mouse.move(2, 2);
  await tip.waitFor({ state: 'hidden' });
  await term.focus();
  await tip.waitFor();
  await olivia.keyboard.press('Escape');
  await tip.waitFor({ state: 'hidden' });
  if (!(await olivia.getByTestId('settings-panel').count())) throw new Error('Escape on an explanation closed the settings with it');
  // Asking for an explanation inside a label does not flip the switch the label belongs to.
  const switchTerm = olivia.locator('label:has([data-testid="noise-suppression"]) .term');
  await switchTerm.click();
  await (await tipOf(olivia, switchTerm)).waitFor();
  if (!(await olivia.getByTestId('noise-suppression').isChecked())) throw new Error('a click on an explained term switched its setting off');
  await olivia.keyboard.press('Escape');
  step('an explained term shows its explanation on hover and on focus, whole, and is described by it');

  // The microphone test in the settings works without a call.
  await olivia.getByTestId('mic-test').click();
  await olivia.locator('[data-testid="mic-meter"][data-open="true"]').waitFor();
  // The gate got its voice detector: WebAssembly loads under the page's content security policy.
  await olivia.waitForFunction(() => window.__schatter.voice.micVoice);
  await olivia.getByTestId('mic-meter').scrollIntoViewIfNeeded();
  await shot(olivia, 'mic-test');
  await olivia.keyboard.press('Escape');
  await olivia.waitForFunction(() => window.__schatter.voice.micLevel === null);
  // Nor does it go on unseen behind another tab.
  await olivia.getByTestId('open-settings').click();
  await olivia.getByTestId('mic-test').click();
  await olivia.waitForFunction(() => window.__schatter.voice.micLevel !== null);
  await olivia.getByTestId('settings-tab-about').click();
  await olivia.waitForFunction(() => window.__schatter.voice.micLevel === null);
  const version = await olivia.getByTestId('version').innerText();
  if (!/^Schatter \d+\.\d+\.\d+, build \w+$/.test(version.trim())) throw new Error(`no version in the settings: ${version}`);
  // Free software says where its source is.
  const source = await olivia.getByTestId('source-link').getAttribute('href');
  if (!/^https:\/\/\S+$/.test(source ?? '')) throw new Error(`the settings name no source: ${source}`);
  for (const id of ['profile', 'screen', 'messages', 'look', 'about']) {
    await olivia.getByTestId(`settings-tab-${id}`).click();
    await shot(olivia, `settings-${id}`);
  }
  await olivia.getByTestId('settings-tab-voice').click();
  await olivia.keyboard.press('Escape');
  step('the microphone test shows the level and ends with the settings or with their voice tab');

  // The server says which client it serves; a page that is another build offers a reload.
  if (await olivia.getByTestId('update-notice').count()) throw new Error('an update is offered for the build that is running');
  await olivia.route('**/api/info', async (route) => {
    const info = await (await route.fetch()).json();
    if (typeof info.build !== 'string') throw new Error('the server does not say which client it serves');
    await route.fulfill({ json: { ...info, build: 'another' } });
  });
  await olivia.evaluate(() => window.__schatter.checkUpdate());
  await olivia.getByTestId('update-notice').waitFor();
  await shot(olivia, 'update-notice');
  await olivia.getByTestId('update-notice').getByText('Later').click();
  await olivia.getByTestId('update-notice').waitFor({ state: 'detached' });
  await olivia.unroute('**/api/info');
  step('the settings name the version; a newer client on the server is announced');

  // Pool at a table. The module runs in every browser at the table, and a shot comes to
  // rest alike in each: the break gives the hash the desktop program's engine gives it
  // (client/scripts/game.check.mjs holds both to it).
  const panel = (page) => page.getByTestId('game-panel');
  const settled = async (page, n) =>
    page.locator(`[data-testid="game-panel"][data-settled^="settled ${n} "]`).getAttribute('data-settled', { timeout: 30000 });
  const trace = (page) => page.evaluate(() => window.__schatter.gameTrace.join('\n'));
  // Every game and everything about it is behind the Games button in the channel's header.
  const games = async (page) => {
    if (!(await page.getByTestId('games').count())) await page.getByTestId('games-menu').click();
    return page.getByTestId('games');
  };
  for (const page of [olivia, gus, mei]) await page.getByTestId('channel-general').click();
  await (await games(gus)).getByText('Games with others are switched off on this server.').waitFor();
  if (await gus.getByTestId('tables-on').count()) throw new Error('a member is offered to switch tables on');
  await gus.keyboard.press('Escape');
  await (await games(olivia)).getByTestId('tables-on').click();
  for (const page of [olivia, gus, mei]) {
    await (await games(page)).getByTestId('game-invite').waitFor();
    await page.keyboard.press('Escape');
  }
  step('the owner switches tables on where games were off; a member is only told they are off');

  await (await games(olivia)).getByTestId('game-invite').click();
  await (await games(olivia)).getByTestId('game-waiting').waitFor();
  await olivia.keyboard.press('Escape');
  const invitation = (page) => page.getByTestId('game-invitation').last();
  await invitation(olivia).getByText('Your invitation.').waitFor();
  await invitation(gus).getByTestId('game-join').click();
  await olivia.locator('[data-testid="game-panel"][data-turn="0"]').waitFor();
  await gus.getByText('Pool with Olivia').waitFor();
  // Mei joins from the Games button, which offers the newest invitation in the channel.
  await (await games(mei)).getByTestId('game-join-newest').click();
  await mei.getByText('Watching Pool: Olivia, Gus').waitFor();
  await invitation(gus).getByText('You are at this table.').waitFor();
  await shot(olivia, 'pool');
  step('an invitation to pool seats the one who joins; who comes after the two players watches, joining from the Games button');

  // Olivia breaks hard, from the keys: at four fifths of the power nothing goes down, and the turn passes.
  await panel(olivia).focus();
  for (let i = 0; i < 4; i++) await olivia.keyboard.press('ArrowUp');
  await olivia.keyboard.press(' ');
  const breaks = await Promise.all([olivia, gus, mei].map((page) => settled(page, 1)));
  if (breaks.some((b) => b !== 'settled 1 c36606acf1c221bb')) throw new Error(`the break came to rest differently: ${breaks}`);
  step('a break comes to rest alike in every browser at the table, as in the desktop program');

  // Gus aims with the pointer at the far end, presses and pulls back; Mei hears nothing of it.
  await mei.getByTestId('game-sound').click();
  await mei.getByTestId('game-sound').getByText('Sound off').waitFor();
  await gus.locator('[data-testid="game-panel"][data-turn="1"]').waitFor();
  const felt = await gus.locator('[data-testid="game-panel"] canvas').boundingBox();
  const aim = { x: felt.x + felt.width * 0.8, y: felt.y + felt.height * 0.45 };
  await gus.mouse.move(aim.x, aim.y);
  await gus.mouse.down();
  await gus.mouse.move(aim.x - felt.width * 0.15, aim.y, { steps: 8 });
  await gus.mouse.up();
  const seconds = await Promise.all([olivia, gus, mei].map((page) => settled(page, 2)));
  if (new Set(seconds).size !== 1) throw new Error(`the second shot came to rest differently: ${seconds}`);
  const klacks = await trace(olivia);
  if (!/^game sound cue \d+$/m.test(klacks) || !/^game sound ball \d+$/m.test(klacks)) throw new Error(`no klack heard:\n${klacks}`);
  const unheard = await trace(mei);
  if (!/^game sound cue \d+ off$/m.test(unheard) || /^game sound \w+ \d+$/m.test(unheard.split('game sounds off')[1])) {
    throw new Error(`sounds switched off are heard:\n${unheard}`);
  }
  step('a shot aimed with the pointer comes to rest alike everywhere, heard where the sound is on');

  // Switching tables off ends the game everywhere, and says why.
  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-rename').click();
  await olivia.getByTestId('tables-switch').uncheck();
  await olivia.keyboard.press('Escape');
  for (const page of [olivia, gus, mei]) {
    await page.getByTestId('game-status').getByText('Games were switched off on this server. The game ended.').waitFor();
  }
  await invitation(gus).getByText('Games are switched off on this server.').waitFor();
  for (const page of [olivia, gus, mei]) {
    await page.getByTestId('game-panel-close').click();
    await panel(page).waitFor({ state: 'detached' });
  }
  step('switching tables off ends the game for everyone at the table, with the reason');

  // The Games button lists every game. Schrottdrift is for as many as its invitation says:
  // three here, each with a team, and it starts once all three sit. Tables come back on first.
  const shut = async (page) => {
    if (await page.getByTestId('games').count()) await page.getByTestId('games-menu').click();
    await page.getByTestId('games').waitFor({ state: 'detached' });
  };
  await (await games(olivia)).getByTestId('tables-on').click();
  await (await games(olivia)).getByTestId('game-pick-schrottdrift').click();
  if ((await olivia.getByTestId('game-seats').innerText()) !== '2') throw new Error('Schrottdrift does not start at two players');
  await olivia.getByTestId('game-seats-more').click();
  await olivia.getByTestId('game-invite').click();
  await (await games(olivia)).getByTestId('game-waiting').getByText('1 of 3 are here').waitFor();
  await shut(olivia);
  await invitation(gus).getByText('Join the game').waitFor();
  if ((await invitation(gus).getAttribute('data-game')) !== 'schrottdrift') throw new Error('the invitation is not to Schrottdrift');
  await invitation(gus).getByTestId('game-join').click();
  await (await games(gus)).getByTestId('game-waiting').getByText('2 of 3 are here').waitFor();
  await shut(gus);
  if (await panel(olivia).count()) throw new Error('a game for three started with two');
  await invitation(mei).getByTestId('game-join').click();
  for (const page of [olivia, gus, mei]) await page.locator('[data-testid="game-panel"][data-game="schrottdrift"]').waitFor();
  await gus.getByText('Schrottdrift with Olivia, Mei').waitFor();
  // Each picks a team in the lobby (the one it starts with, here) and says ready; then one of
  // the three is to move, ends the turn, and the arena is the same in every browser.
  for (const page of [olivia, gus, mei]) {
    await page.locator('[data-testid="game-panel"]:not([data-turn=""])').waitFor();
    await panel(page).focus();
    await page.keyboard.press(' ');
  }
  const toMove = async () => {
    const turns = await Promise.all([olivia, gus, mei].map((page) => panel(page).getAttribute('data-turn')));
    return turns.filter((t) => t !== '').length === 1 ? [olivia, gus, mei][turns.findIndex((t) => t !== '')] : null;
  };
  const mover = await waitFor('one of the three to move', toMove);
  await shot(mover, 'schrottdrift');
  // It walks while the key is held, and stops when it is let go of.
  await mover.keyboard.down('d');
  await mover.waitForTimeout(400);
  await mover.keyboard.up('d');
  await mover.waitForTimeout(600);
  await mover.keyboard.press('p');
  const arenas = await Promise.all([olivia, gus, mei].map((page) => settled(page, 1)));
  if (new Set(arenas).size !== 1) throw new Error(`the arena differs after the first turn: ${arenas}`);
  if (!/^game log seat=\d settled 1 /m.test(await trace(mover))) throw new Error('the turn was not said');
  for (const page of [olivia, gus, mei]) {
    await shut(page);
    await page.getByTestId('game-panel-close').click();
    await panel(page).waitFor({ state: 'detached' });
  }
  step('the Games button lists the games; Schrottdrift starts once as many sit as it was invited for, and a turn ends alike everywhere');

  // One click with the mouse opens what is written there and joins nothing. Two join, and so does a key.
  await olivia.getByTestId('channel-Lounge').click();
  await olivia.getByTestId('channel-title').filter({ hasText: 'Lounge' }).waitFor();
  await olivia.waitForTimeout(600);
  if (await olivia.evaluate(() => window.__schatter.voice.status) !== 'idle') throw new Error('a single click joined a voice channel');
  await olivia.getByTestId('channel-Lounge').dblclick();
  await connected(olivia);
  await olivia.getByTestId('channel-general').click();
  await gus.getByTestId('channel-Lounge').press('Enter');
  await connected(gus);
  await hears(olivia, gusId);
  await hears(gus, oliviaId);
  const tabIcon = (page) => page.evaluate(() => document.getElementById('favicon').getAttribute('href'));
  if ((await tabIcon(gus)) !== '/favicon-live.svg') throw new Error('no red dot on the tab icon while in voice');
  // Olivia has no picture: her face in the voice list moves its mouth while she speaks.
  const mouths = new Set();
  for (let i = 0; i < 12; i++) {
    mouths.add(await gus.evaluate((id) => document.querySelector(`[data-testid="voice-user-${id}"] [data-face]`)?.dataset.face, oliviaId));
    await gus.waitForTimeout(90);
  }
  if (mouths.size < 2) throw new Error(`the face of someone speaking does not move: ${[...mouths]}`);
  step('two people in a voice channel hear each other');

  // A voice channel is written in as well. Its row still joins the call and says that something
  // there is unread; its menu opens what is written there. A row holds the name and no buttons.
  const viewing = (page) => page.evaluate(() => window.__schatter.active.activeChannel);
  const [oliviaWas, gusWas] = [await viewing(olivia), await viewing(gus)];
  for (const name of ['general', 'Lounge']) {
    const row = olivia.locator('.row', { has: olivia.getByTestId(`channel-${name}`) });
    await row.hover();
    if ((await row.locator('button').count()) !== 1) throw new Error(`the row of ${name} has buttons beside its name`);
  }
  const loungeUnread = gus.locator('.row.unread [data-testid="channel-Lounge"]');
  if ((await loungeUnread.count()) > 0) throw new Error('a voice channel nobody wrote in is unread');
  await channelMenu(olivia, 'Lounge', 'cm-chat');
  await olivia.getByTestId('channel-title').filter({ hasText: 'Lounge' }).waitFor();
  await say(olivia, 'Can you hear me now?');
  await loungeUnread.waitFor();
  await channelMenu(gus, 'Lounge', 'cm-chat');
  await messageRow(gus, 'Can you hear me now?').waitFor();
  await loungeUnread.waitFor({ state: 'detached' });
  await say(gus, 'Loud and clear.');
  await messageRow(olivia, 'Loud and clear.').waitFor();
  for (const page of [olivia, gus]) {
    await connected(page);
    await page.locator('[data-testid="message"][data-verified="true"]').first().waitFor();
  }
  await hears(olivia, gusId);
  // The page of a voice channel shows who is in it, and who of them speaks. Someone in the
  // call is not offered to join it.
  for (const id of [oliviaId, gusId]) await olivia.getByTestId(`stage-user-${id}`).waitFor();
  await olivia.locator(`[data-testid="stage-user-${gusId}"][data-speaking="true"]`).waitFor();
  if ((await olivia.getByTestId('stage-join').count()) > 0) throw new Error('someone in the call is offered to join it');
  await shot(olivia, 'voice-stage');
  // Whoever sits there opens their card, like anywhere: resting on them is enough, and for
  // someone in the same call it holds their volume.
  await olivia.getByTestId(`stage-user-${gusId}`).getByRole('button').hover();
  await olivia.locator(`[data-testid="person-card"][data-user="${gusId}"]`).getByTestId('voice-volume').waitFor();
  await olivia.getByTestId('card-status').filter({ hasText: 'In Lounge' }).waitFor();
  await shot(olivia, 'card-stage');
  await olivia.mouse.move(640, 790);
  await olivia.getByTestId('person-card').waitFor({ state: 'detached' });
  // The fire they sit around moves while they are there, and stands still where the settings
  // ask for less motion.
  const fire = () => olivia.getByTestId('stage-fire').textContent();
  const burns = async () => {
    const seen = new Set();
    for (let i = 0; i < 12; i++) {
      seen.add(await fire());
      await olivia.waitForTimeout(120);
    }
    return seen.size > 1;
  };
  if (!shots && !(await burns())) throw new Error('the fire does not move with people around it');
  await olivia.getByTestId('open-settings').click();
  await olivia.getByTestId('settings-tab-look').click();
  await olivia.getByTestId('less-motion-toggle').check();
  await olivia.keyboard.press('Escape');
  await olivia.waitForFunction(() => document.documentElement.hasAttribute('data-less-motion'));
  if (await burns()) throw new Error('the fire moves although less motion was asked for');
  await olivia.getByTestId('open-settings').click();
  await olivia.getByTestId('settings-tab-look').click();
  await olivia.getByTestId('less-motion-toggle').uncheck();
  await olivia.keyboard.press('Escape');
  await olivia.waitForFunction(() => !document.documentElement.hasAttribute('data-less-motion'));
  // Read is kept by the server for it as for a text channel: nothing is unread after a look.
  await waitFor('the server to be told what was read in the voice channel', async () => {
    const lounge = await viewing(gus);
    return gus.sent.map((f) => JSON.parse(f)).some((f) => f.t === 'read' && f.channel === lounge);
  });
  await olivia.evaluate((id) => window.__schatter.active.select(id), oliviaWas);
  await gus.evaluate((id) => window.__schatter.active.select(id), gusWas);
  for (const page of [olivia, gus]) await page.getByTestId('channel-title').filter({ hasNotText: 'Lounge' }).waitFor();
  step('a voice channel is written in beside the call: what is said there arrives, is unread until looked at, and the call goes on');

  // Cases and the picture behind a card have no screen of their own yet: this drives them
  // through the connection, as a screen will. The owner gives two cases, the server rolls
  // what is in one, what is worn and an uploaded picture are told to everyone, and what is
  // thrown away is gone for everyone.
  // When Gus last changed his card here, for the screens below to wait on his budget.
  let cardsSetAt = 0;
  {
    const mine = (page) => page.evaluate(() => JSON.parse(JSON.stringify(window.__schatter.active.cases)));
    // Opening a case is a game of chance: a new server has none until its owner switches them on.
    if (!(await olivia.evaluate(() => !window.__schatter.active.casesOn && window.__schatter.active.canSwitchCases))) {
      throw new Error('a new server has cases on, or the owner is not offered the switch');
    }
    if (await gus.evaluate(() => window.__schatter.active.casesOn)) throw new Error('a member is offered cases on a new server');
    await olivia.evaluate(() => window.__schatter.active.setCases(true));
    await gus.waitForFunction(() => window.__schatter.active.casesOn);
    // A member is not the owner: nothing is sent.
    if (await gus.evaluate((id) => window.__schatter.active.giftCases(id, 5), gusId)) throw new Error('a member sent a gift of cases');
    const before = (await mine(gus)).n;
    await olivia.evaluate((id) => window.__schatter.active.giftCases(id, 2), gusId);
    await gus.waitForFunction((n) => {
      const conn = window.__schatter.active;
      return conn.cases.n === n + 2 && conn.caseGain?.by === 'gift' && conn.caseGain.n === 2;
    }, before);
    if ((await mine(olivia)).n !== 0) throw new Error('the owner was told of cases that are someone else\'s');

    if (!(await gus.evaluate(() => window.__schatter.active.openCase()))) throw new Error('a case could not be asked for');
    await gus.waitForFunction((n) => {
      const conn = window.__schatter.active;
      return conn.caseOpened !== null && conn.cases.n === n + 1 && conn.cases.items.some((i) => i.id === conn.caseOpened.id);
    }, before);
    const item = await gus.evaluate(() => JSON.parse(JSON.stringify(window.__schatter.active.caseOpened)));
    const whole = (v, max) => Number.isInteger(v) && v >= 0 && v <= max;
    if (!whole(item.tier, 4) || !whole(item.seed, 0xffffffff) || !whole(item.heat, 1000)) {
      throw new Error(`what came out of the case is no item: ${JSON.stringify(item)}`);
    }

    await gus.evaluate((id) => window.__schatter.active.wearItem(id), item.id);
    for (const page of [olivia, gus]) {
      await page.waitForFunction(
        ([id, item]) => {
          const skin = window.__schatter.active.skinOf(id);
          return skin?.tier === item.tier && skin.seed === item.seed && skin.heat === item.heat;
        },
        [gusId, item],
      );
    }
    await gus.waitForFunction((id) => window.__schatter.active.cases.worn === id, item.id);

    // A picture of his own for the card, a band three times as wide as high.
    await gus.evaluate(() => {
      const canvas = document.createElement('canvas');
      canvas.width = 300;
      canvas.height = 100;
      const ctx = canvas.getContext('2d');
      ctx.fillStyle = '#335577';
      ctx.fillRect(0, 0, 300, 100);
      return window.__schatter.active.setCard(canvas.toDataURL('image/png'));
    });
    await olivia.waitForFunction((id) => window.__schatter.active.cardOf(id) !== undefined, gusId);
    const served = await olivia.evaluate(async (id) => {
      const response = await fetch(window.__schatter.active.cardOf(id));
      return `${response.status} ${response.headers.get('content-type')}`;
    }, gusId);
    if (served !== '200 image/png') throw new Error(`the picture behind a card is served as: ${served}`);
    // Both are told: which one a card shows is the card's business.
    if (!(await olivia.evaluate((id) => window.__schatter.active.skinOf(id) !== undefined, gusId))) {
      throw new Error('the item someone wears is no longer told once they uploaded a picture');
    }

    await gus.evaluate(() => window.__schatter.active.setCard(null));
    await olivia.waitForFunction((id) => window.__schatter.active.cardOf(id) === undefined, gusId);
    cardsSetAt = Date.now();
    await gus.evaluate((id) => window.__schatter.active.dropItem(id), item.id);
    await olivia.waitForFunction((id) => window.__schatter.active.skinOf(id) === undefined, gusId);
    await gus.waitForFunction((id) => !window.__schatter.active.cases.items.some((i) => i.id === id), item.id);

    // The owner's settings: off, nothing is opened and the case stays; and a group is named.
    await olivia.evaluate(() => window.__schatter.active.setCases(false));
    await gus.waitForFunction(() => !window.__schatter.active.casesOn);
    if (await gus.evaluate(() => window.__schatter.active.openCase())) throw new Error('a case was asked for while cases are off');
    await olivia.evaluate(() => window.__schatter.active.setCases(true));
    await gus.waitForFunction(() => window.__schatter.active.casesOn);
    if ((await mine(gus)).n !== before + 1) throw new Error('switching cases off and on changed what someone holds');
    const group = await olivia.evaluate(() => window.__schatter.active.groups[0]?.id ?? null);
    if (group !== null) {
      await olivia.evaluate((id) => window.__schatter.active.setCasesGroup(id), group);
      await gus.waitForFunction((id) => window.__schatter.active.casesGroup === id, group);
      await olivia.evaluate(() => window.__schatter.active.setCasesGroup(null));
      await gus.waitForFunction(() => window.__schatter.active.casesGroup === null);
    }
    const opens = gus.sent.map((f) => JSON.parse(f)).filter((f) => f.t === 'case_open');
    if (opens.length !== 1 || Object.keys(opens[0]).length !== 1) throw new Error(`opening a case sent: ${JSON.stringify(opens)}`);
  }
  step('cases are given, opened by the server\'s dice, worn and thrown away, and a card gets a picture of its own; the owner switches them');

  // The same through the screens: the owner's settings and a person's menu, the collection,
  // the opening, the shelf, and the picture in the settings.
  {
    const TIER_NAMES = ['grey', 'green', 'blue', 'purple', 'gold'];
    const opened = () => gus.received.filter((f) => f.includes('"case_opened"')).length;
    await olivia.getByTestId(`member-${gusId}`).click({ button: 'right' });
    await olivia.getByTestId('member-gift').click();
    await olivia.getByTestId('gift-count').fill('2');
    await olivia.getByTestId('gift-give').click();
    await olivia.getByTestId('gift-given').waitFor();
    await olivia.keyboard.press('Escape');
    await gus.locator('[data-testid="case-news"][data-by="gift"]').waitFor();
    step('the owner gives cases from a person\'s menu, and the member is told');

    // Nothing moves before the server has answered, and what is shown is what it sent.
    await gus.getByTestId('case-news-show').click();
    await gus.getByTestId('collection').waitFor();
    if ((await gus.getByTestId('unbox-won').count()) > 0) throw new Error('something is shown before a case was opened');
    const answers = opened();
    await gus.getByTestId('case-open').click();
    await gus.locator('[data-testid="case-stage"]:not([data-phase="idle"]):not([data-phase="asking"])').waitFor();
    if (opened() !== answers + 1) throw new Error('the opening began before the server had said what was in the case');
    await gus.getByTestId('unbox-won').waitFor({ timeout: 20000 });
    const sent = JSON.parse(gus.received.filter((f) => f.includes('"case_opened"')).at(-1)).item;
    const shown = await gus.getByTestId('unbox-won').evaluate((el) => ({ ...el.dataset }));
    if (shown.tier !== TIER_NAMES[sent.tier] || shown.seed !== sent.seed.toString(16) || Number(shown.heat) !== sent.heat / 1000) {
      throw new Error(`a case showed ${JSON.stringify(shown)}, the server sent ${JSON.stringify(sent)}`);
    }
    await shot(gus, 'case-reveal');
    step('a case is opened in the collection: nothing moves before the answer, and what is shown is what the server sent');

    await gus.getByTestId('case-wear').click();
    await gus.getByTestId('case-worn').waitFor();
    await gus.getByTestId('item-worn').waitFor();
    await olivia.waitForFunction((id) => !!window.__schatter.active.skinOf(id), gusId);
    await olivia.getByTestId(`member-${gusId}`).click();
    await olivia.getByTestId('person-card').waitFor();
    await shot(olivia, 'card-worn');
    await olivia.keyboard.press('Escape');

    // With less motion what was in the case is there at once.
    await gus.evaluate(() => (window.__schatter.settings.data.lessMotion = true));
    await gus.getByTestId('case-open').click();
    await gus.getByTestId('unbox-won').waitFor({ timeout: 2500 });
    await gus.evaluate(() => (window.__schatter.settings.data.lessMotion = false));

    const held = Number(await gus.getByTestId('items').getAttribute('data-count'));
    await gus.getByTestId('item-discard').click();
    await gus.getByTestId('item-discard-confirm').click();
    await gus.locator(`[data-testid="items"][data-count="${held - 1}"]`).waitFor();
    await gus.keyboard.press('Escape');
    step('an item is worn and seen on the card, comes at once with less motion, and is discarded after a confirming step');

    // A picture behind the card, chosen in the settings, seen by the owner, and taken away.
    const band = Buffer.from(
      await gus.evaluate(() => {
        const c = document.createElement('canvas');
        c.width = 800;
        c.height = 600;
        const g = c.getContext('2d');
        g.fillStyle = '#204060';
        g.fillRect(0, 0, 800, 600);
        g.fillStyle = '#e0b040';
        g.fillRect(100, 200, 600, 200);
        return c.toDataURL('image/png').split(',')[1];
      }),
      'base64',
    );
    // Choosing and removing a picture is two more on the member's profile budget (three, one
    // back every five seconds), two of which went just above. How long the opening in between
    // takes is the animation's business, so the budget is waited for rather than counted on.
    await gus.waitForTimeout(Math.max(0, cardsSetAt + 10_000 - Date.now()));
    await gus.getByTestId('open-settings').click();
    await gus.getByTestId('settings-tab-profile').click();
    await gus.getByTestId('card-file').setInputFiles({ name: 'band.png', mimeType: 'image/png', buffer: band });
    await gus.getByTestId('card-remove').waitFor();
    await olivia.waitForFunction((id) => !!window.__schatter.active.cardOf(id), gusId);
    await gus.getByTestId('card-remove').click();
    await olivia.waitForFunction((id) => !window.__schatter.active.cardOf(id), gusId);
    await gus.keyboard.press('Escape');

    // Switched off by the owner: nothing is offered to open, and the shelf stays.
    await olivia.getByTestId('server-menu').click();
    await olivia.getByTestId('menu-rename').click();
    await olivia.getByTestId('cases-switch').uncheck();
    await gus.waitForFunction(() => !window.__schatter.active.casesOn);
    await gus.getByTestId('open-collection').click();
    await gus.getByTestId('cases-off').waitFor();
    if ((await gus.getByTestId('case-open').count()) > 0) throw new Error('a case can be opened while cases are off');
    await gus.keyboard.press('Escape');
    await olivia.getByTestId('cases-switch').check();
    await gus.waitForFunction(() => window.__schatter.active.casesOn);
    await olivia.keyboard.press('Escape');
    step('a card picture is chosen and removed in the settings, and with cases off nothing is offered to open');
  }

  // The button of a popover closes it again, as its `aria-expanded` says it would: the press
  // that puts a popover away is not allowed to do so before the button's own click arrives.
  for (const [opener, inside] of [
    ['server-menu', 'menu-invite'],
    [`member-${gusId}`, 'member-message'],
    [`voice-user-${gusId}`, 'voice-volume'],
  ]) {
    await olivia.getByTestId(opener).click();
    await olivia.getByTestId(inside).waitFor();
    await olivia.getByTestId(opener).click();
    await olivia.getByTestId(inside).waitFor({ state: 'detached' });
    // Gone, and not back a moment later.
    await olivia.waitForTimeout(150);
    if ((await olivia.getByTestId(inside).count()) > 0) throw new Error(`a second click on ${opener} opened its popover again`);
  }
  step('a second click on the button of a popover closes it');

  // --- a person's card ------------------------------------------------------
  // One card for wherever someone is shown. Resting the pointer on them in a list opens it,
  // and it goes when the pointer does.
  const card = olivia.getByTestId('person-card');
  const cardOf = (id) => olivia.locator(`[data-testid="person-card"][data-user="${id}"]`);
  const menuOf = (id) => olivia.locator(`[data-testid="person-menu"][data-user="${id}"]`);
  const focusOn = () => olivia.evaluate(() => document.activeElement?.dataset.testid ?? document.activeElement?.tagName);
  const presenceAsked = olivia.sent.filter((f) => f.includes('"presence_get"')).length;
  await olivia.getByTestId(`member-${gusId}`).hover();
  await cardOf(gusId).waitFor();
  for (const inside of ['member-message', 'member-poke', 'member-menu', 'voice-volume']) await cardOf(gusId).getByTestId(inside).waitFor();
  if (!(await cardOf(gusId).innerText()).includes('Gus')) throw new Error('the card does not say whose it is');
  if ((await olivia.getByTestId(`member-${gusId}`).getAttribute('aria-expanded')) !== 'true') throw new Error('a member with their card open does not say so');
  // A card that only passes by asks the server nothing.
  if (olivia.sent.filter((f) => f.includes('"presence_get"')).length !== presenceAsked) throw new Error('a card opened by resting on someone asked the server how they are connected');
  await shot(olivia, 'card-member');
  // From the person onto their card: it stays.
  await cardOf(gusId).getByTestId('card-status').hover();
  await olivia.waitForTimeout(500);
  await cardOf(gusId).waitFor();
  // On the way from the person to their card the pointer may rest between the two.
  await olivia.getByTestId(`member-${gusId}`).hover();
  const between = await olivia.evaluate((id) => {
    const person = document.querySelector(`[data-testid="member-${id}"]`).getBoundingClientRect();
    const box = document.querySelector('[data-testid="person-card"]').getBoundingClientRect();
    return { x: (box.right + person.left) / 2, y: (person.top + person.bottom) / 2, gap: person.left - box.right };
  }, gusId);
  if (between.gap < 8) throw new Error(`the card stands ${between.gap}px from its person, which is no room for its arrow`);
  await olivia.mouse.move(between.x, between.y);
  await olivia.waitForTimeout(500);
  await cardOf(gusId).waitFor();
  await olivia.mouse.move(500, 400);
  await card.waitFor({ state: 'detached' });
  step('resting the pointer on a member opens their card, and leaving both closes it');

  // The author of a message: too many pass under the pointer for that, so a click it is.
  const author = olivia.locator(`[data-testid="message"][data-author="${gusId}"] [data-testid="author"]`).last();
  await author.hover();
  await olivia.waitForTimeout(900);
  if ((await card.count()) > 0) throw new Error('resting on the author of a message opened their card');
  await author.click();
  await cardOf(gusId).waitFor();
  await shot(olivia, 'card-author');
  // It was asked for, so it stays when the pointer goes.
  await olivia.mouse.move(640, 790);
  await olivia.waitForTimeout(500);
  await cardOf(gusId).waitFor();
  await olivia.keyboard.press('Escape');
  await card.waitFor({ state: 'detached' });
  if ((await focusOn()) !== 'author') throw new Error(`after Escape the focus is on ${await focusOn()}, not back on the author`);
  // Their picture is the same door.
  await olivia.locator(`[data-testid="message"][data-author="${gusId}"] [data-testid="author-face"]`).last().click();
  await cardOf(gusId).waitFor();
  await olivia.getByTestId('composer').click();
  await card.waitFor({ state: 'detached' });
  step('the author of a message opens their card on a click and not on hover; a click elsewhere closes it');

  // A right click: the menu, with what is done seldom, and without the card.
  await olivia.getByTestId(`member-${gusId}`).click({ button: 'right' });
  await menuOf(gusId).waitFor();
  for (const inside of ['member-card', 'member-copy-id', 'presence-details', 'member-block', 'make-admin', 'make-mod', 'mod-voice-mute', 'mod-timeout', 'mod-kick', 'mod-ban']) {
    await menuOf(gusId).getByTestId(inside).waitFor();
  }
  if ((await card.count()) > 0) throw new Error('a right click opened the card as well');
  if ((await olivia.locator('[data-testid="person-menu"] [data-testid="member-message"]').count()) > 0) throw new Error('the menu repeats what is in the card');
  await shot(olivia, 'card-menu');
  await olivia.keyboard.press('Escape');
  await menuOf(gusId).waitFor({ state: 'detached' });
  await author.click({ button: 'right' });
  await menuOf(gusId).waitFor();
  await olivia.getByTestId('member-card').click();
  await cardOf(gusId).waitFor();
  await olivia.keyboard.press('Escape');
  await card.waitFor({ state: 'detached' });
  step('a right click on a person opens their menu, and the menu leads to the card');

  // A contact is one's own: saved here, with a check on the card, and nobody is told.
  {
    const told = olivia.sent.length;
    await olivia.getByTestId(`member-${gusId}`).click();
    await cardOf(gusId).waitFor();
    const contact = async () => {
      await olivia.getByTestId('member-menu').click();
      await menuOf(gusId).getByTestId('member-contact').click();
      await menuOf(gusId).waitFor({ state: 'detached' });
    };
    const nameEnds = () => cardOf(gusId).locator('h3').evaluate((h) => h.getBoundingClientRect().right);
    const before = await nameEnds();
    await contact();
    const check = cardOf(gusId).getByTestId('card-contact');
    await check.waitFor();
    const at = await check.boundingBox();
    const edge = await cardOf(gusId).getByTestId('card-status').boundingBox();
    if (Math.abs(at.x + at.width - edge.x - edge.width) > 1) throw new Error('the check does not stand at the edge of the card');
    if ((await nameEnds()) !== before || at.x < before) throw new Error(`a name could reach the place of the check (${before}, ${at.x})`);
    await shot(olivia, 'card-contact');
    if ((await focusOn()) !== 'member-menu') throw new Error(`after the contact was saved the focus is on ${await focusOn()}`);
    if (olivia.sent.slice(told).some((f) => f.includes(gusId) && !f.includes('"presence_get"'))) throw new Error('the server was told something about a contact');
    // Called something else, the card says what they were saved as, until they have that name again.
    const savedAs = cardOf(gusId).getByTestId('card-saved-as');
    if (await savedAs.count()) throw new Error('a contact with the name they were saved with is said to have another');
    await gus.evaluate(() => window.__schatter.setName('Gustav'));
    await savedAs.filter({ hasText: 'Saved as Gus' }).waitFor();
    await shot(olivia, 'card-contact-renamed');
    await gus.evaluate(() => window.__schatter.setName('Gus'));
    await savedAs.waitFor({ state: 'detached' });
    // A browser that refuses to store it: still a contact, and that is said.
    await olivia.evaluate(() => {
      const set = Storage.prototype.setItem;
      window.__storeAgain = () => (Storage.prototype.setItem = set);
      Storage.prototype.setItem = () => {
        throw new Error('full');
      };
    });
    await contact();
    await olivia.getByText('The contact was not removed').waitFor();
    await check.waitFor();
    await olivia.evaluate(() => window.__storeAgain());
    await contact();
    await check.waitFor({ state: 'detached' });
    await olivia.keyboard.press('Escape');
    await card.waitFor({ state: 'detached' });
    if ((await olivia.evaluate(() => localStorage.getItem('schatter.contacts'))) !== '{}') throw new Error('a contact that was removed is still kept');
    step('someone is saved as a contact and let go of again, on this device alone');
  }

  // The keyboard: Enter on a person opens the card and the focus goes into it; its last button
  // opens the menu, the arrow keys walk it, and Escape closes the menu first, then the card,
  // and gives the focus back each time.
  await olivia.getByTestId(`member-${gusId}`).focus();
  await olivia.keyboard.press('Enter');
  await cardOf(gusId).waitFor();
  await waitFor('the focus to be in the card', () => olivia.evaluate(() => !!document.activeElement?.closest('[data-testid="person-card"]')));
  for (const want of ['member-message', 'member-poke', 'member-menu']) {
    await olivia.keyboard.press('Tab');
    if ((await focusOn()) !== want) throw new Error(`Tab in the card reached ${await focusOn()}, not ${want}`);
  }
  await olivia.keyboard.press('Enter');
  await menuOf(gusId).waitFor();
  await waitFor('the first entry of the menu to have the focus', async () => (await focusOn()) === 'member-copy-id');
  await olivia.keyboard.press('ArrowDown');
  if ((await focusOn()) !== 'presence-details') throw new Error(`the arrow key moved to ${await focusOn()}`);
  await olivia.keyboard.press('ArrowUp');
  await olivia.keyboard.press('ArrowUp');
  if ((await focusOn()) !== 'mod-ban') throw new Error(`the arrow key up from the first entry moved to ${await focusOn()}, not to the last`);
  await shot(olivia, 'card-with-menu');
  await olivia.keyboard.press('Escape');
  await menuOf(gusId).waitFor({ state: 'detached' });
  await cardOf(gusId).waitFor();
  if ((await focusOn()) !== 'member-menu') throw new Error(`after Escape in the menu the focus is on ${await focusOn()}`);
  await olivia.keyboard.press('Escape');
  await card.waitFor({ state: 'detached' });
  if ((await focusOn()) !== `member-${gusId}`) throw new Error(`after Escape in the card the focus is on ${await focusOn()}`);
  // The menu key on a person is a right click.
  await olivia.getByTestId(`member-${gusId}`).dispatchEvent('contextmenu', { button: 0 });
  await menuOf(gusId).waitFor();
  await olivia.keyboard.press('Escape');
  await menuOf(gusId).waitFor({ state: 'detached' });
  step('the keyboard opens the card and the menu, walks the menu, and Escape closes the menu first, then the card');

  // Someone in the same call: their volume is in the card.
  await olivia.getByTestId(`voice-user-${gusId}`).click();
  const slider = cardOf(gusId).getByTestId('voice-volume').locator('input');
  await slider.fill('50');
  await waitFor('the volume to be kept', () => olivia.evaluate((id) => window.__schatter.settings.volumeOf(id) === 0.5, gusId));
  await cardOf(gusId).getByTestId('voice-volume').filter({ hasText: '50 %' }).waitFor();
  await slider.fill('100');
  await waitFor('the volume to be back', () => olivia.evaluate((id) => window.__schatter.settings.volumeOf(id) === 1, gusId));
  // German words are longer: the card keeps them inside its padding all the same, the buttons
  // give way and the slider ends where the rest does. Its arrow points at whoever it is of.
  const language = (id) =>
    olivia.evaluate((id) => {
      window.__schatter.settings.data.language = id;
      window.__schatter.settings.save();
    }, id);
  await language('de');
  await cardOf(gusId).getByTestId('member-poke').filter({ hasText: 'Anstupsen' }).waitFor();
  const cramped = await waitFor('the card to stand by its person', () =>
    olivia.evaluate((id) => {
      const card = document.querySelector('[data-testid="person-card"]');
      const body = card.querySelector('article');
      if (body.scrollWidth > body.clientWidth) return `the card is ${body.scrollWidth}px wide inside and shows ${body.clientWidth}px`;
      const arrow = card.querySelector('[data-testid="card-arrow"]')?.getBoundingClientRect();
      if (!arrow) return null;
      const box = body.getBoundingClientRect();
      const pad = parseFloat(getComputedStyle(body).paddingLeft);
      for (const what of ['member-message', 'member-poke', 'member-menu', 'voice-volume'].flatMap((t) => [...card.querySelectorAll(`[data-testid="${t}"], [data-testid="${t}"] input`)])) {
        const b = what.getBoundingClientRect();
        if (b.left < box.left + pad - 0.5 || b.right > box.right - pad + 0.5) return `${what.dataset.testid ?? what.type} runs into the padding of the card`;
        if (what.matches('button.btn') && what.title !== what.textContent.trim()) return `${what.dataset.testid} does not say in full what may be cut short`;
      }
      const person = document.querySelector(`[data-testid="voice-user-${id}"]`).getBoundingClientRect();
      const middle = (arrow.top + arrow.bottom) / 2;
      if (card.querySelector('[data-testid="card-arrow"]').dataset.side !== 'left') return 'the arrow is not on the side of the person';
      // It is a square on its corner, and the half of it outside the card is the arrow.
      if (Math.abs((arrow.left + arrow.right) / 2 - box.left) > 1 || arrow.left < person.right) return 'the arrow is not between the card and its person';
      if (middle < person.top || middle > person.bottom) return 'the arrow points past the person';
      return 'ok';
    }, gusId),
  );
  if (cramped !== 'ok') throw new Error(`in German: ${cramped}`);
  await shot(olivia, 'card-voice-german');
  await language('system');
  await cardOf(gusId).getByTestId('member-poke').filter({ hasText: 'Poke' }).waitFor();
  await olivia.keyboard.press('Escape');
  await card.waitFor({ state: 'detached' });
  // One's own card: nothing to write or poke oneself with, and the way to one's profile.
  await olivia.getByTestId(`member-${oliviaId}`).click();
  await cardOf(oliviaId).getByTestId('card-profile').waitFor();
  for (const absent of ['member-message', 'member-poke', 'voice-volume']) {
    if ((await card.getByTestId(absent).count()) > 0) throw new Error(`one's own card offers ${absent}`);
  }
  await shot(olivia, 'card-own');
  await olivia.getByTestId('card-profile').click();
  await olivia.locator('[data-testid="settings-tab-profile"][aria-selected="true"]').waitFor();
  if ((await card.count()) > 0) throw new Error('the card stays open over the settings');
  await olivia.keyboard.press('Escape');
  await olivia.getByTestId('settings-panel').waitFor({ state: 'detached' });
  step("the card of someone in the same call holds their volume; one's own leads to the profile");

  // A threshold nothing reaches: the gate closes and the other one hears nothing.
  const gate = (page, db) =>
    page.evaluate((db) => {
      window.__schatter.settings.data.gateThreshold = db;
      window.__schatter.voice.applyGate();
    }, db);
  await gate(gus, 0);
  await olivia.locator(`[data-testid="voice-user-${gusId}"][data-speaking="false"]`).waitFor();
  await olivia.waitForTimeout(1500);
  if ((await olivia.locator(`[data-testid="voice-user-${gusId}"][data-speaking="true"]`).count()) > 0) {
    throw new Error('the closed gate let sound through');
  }
  await gate(gus, -45);
  await hears(olivia, gusId);
  step('the voice gate cuts what is below the threshold and lets speech through');

  // Soundboard.
  // A few seconds of a 440 Hz tone as a WAV file.
  const tone = (name, seconds) => {
    const rate = 8000;
    const data = Buffer.alloc(seconds * rate * 2);
    for (let i = 0; i < seconds * rate; i++) {
      data.writeInt16LE(Math.round(16000 * Math.sin((2 * Math.PI * 440 * i) / rate)), i * 2);
    }
    const head = Buffer.alloc(44);
    head.write('RIFF', 0);
    head.writeUInt32LE(36 + data.length, 4);
    head.write('WAVEfmt ', 8);
    head.writeUInt32LE(16, 16);
    head.writeUInt16LE(1, 20);
    head.writeUInt16LE(1, 22);
    head.writeUInt32LE(rate, 24);
    head.writeUInt32LE(rate * 2, 28);
    head.writeUInt16LE(2, 32);
    head.writeUInt16LE(16, 34);
    head.write('data', 36);
    head.writeUInt32LE(data.length, 40);
    return { name, mimeType: 'audio/wav', buffer: Buffer.concat([head, data]) };
  };
  const quiet = (page, id) =>
    page.locator(`[data-testid="voice-user-${id}"][data-speaking="false"]`).waitFor();
  await olivia.getByTestId('open-soundboard').click();
  await olivia.getByTestId('sound-file-server').setInputFiles(tone('Horn.wav', 4));
  await olivia.getByTestId('sound-server').waitFor();
  await olivia.getByTestId('sound-close').click();

  // Gus keeps his microphone shut, so what the others hear of him is the sound alone.
  await gate(gus, 0);
  await quiet(olivia, gusId);
  await gus.getByTestId('open-soundboard').click();
  await gus.getByTestId('sound-server').click();
  await hears(olivia, gusId);
  await gus.getByTestId('sound-server').click();
  await gus.waitForFunction(() => window.__schatter.voice.playing === null);
  await quiet(olivia, gusId);
  step('a server sound is heard by the others; a second click stops it');

  await gus.getByTestId('sound-file-mine').setInputFiles(tone('Mine.wav', 4));
  await gus.getByTestId('sound-mine').click();
  await hears(olivia, gusId);
  await shot(gus, 'soundboard');
  await gus.getByTestId('sound-mine').click();
  await quiet(olivia, gusId);
  // A click anywhere else puts the board away; its button brings it back and closes it again.
  await gus.getByTestId('composer').click();
  await gus.getByTestId('soundboard').waitFor({ state: 'detached' });
  await gus.getByTestId('open-soundboard').click();
  await gus.getByTestId('soundboard').waitFor();
  await gus.getByTestId('open-soundboard').click();
  await gus.getByTestId('soundboard').waitFor({ state: 'detached' });
  await gate(gus, -45);
  await hears(olivia, gusId);
  step('a sound of one\'s own, kept in the browser, plays the same way');

  // From the page of the voice channel one sees who is there before joining, and joins.
  await channelMenu(mei, 'Lounge', 'cm-chat');
  for (const id of [oliviaId, gusId]) await mei.getByTestId(`stage-user-${id}`).waitFor();
  if ((await mei.locator('[data-testid^="stage-user-"][data-speaking="true"]').count()) > 0) {
    throw new Error('someone outside the call is shown who speaks in it');
  }
  await mei.getByTestId('stage-join').click();
  await connected(mei);
  await mei.getByTestId(`stage-user-${meiId}`).waitFor();
  await mei.getByTestId('stage-join').waitFor({ state: 'detached' });
  await mei.getByTestId('channel-general').click();
  await mei.getByTestId('voice-stage').waitFor({ state: 'detached' });
  await hears(mei, oliviaId);
  await hears(mei, gusId);
  await hears(olivia, meiId);
  step('a third person joins mid-call and audio flows all ways');

  await say(mei, 'Arrived. Nothing to add.');
  await messageRow(olivia, 'Nothing to add').waitFor();
  await olivia.waitForTimeout(400);
  await shot(olivia, 'main');
  await shot(mei, 'main-member');

  // Screen sharing.
  const tile = (page, id) => page.getByTestId(`screen-tile-${id}`);
  const playing = (page, id) =>
    waitFor('the shared screen to play', () =>
      page.evaluate((testId) => {
        const video = document.querySelector(`[data-testid="${testId}"] video`);
        return video && video.videoWidth > 0 && video.currentTime > 0.5
          ? `${video.videoWidth}x${video.videoHeight}`
          : null;
      }, `screen-tile-${id}`),
    );

  // What the share and the microphone are sent with, as the browser was told.
  const sending = (page) =>
    waitFor('the share to be sent', () =>
      page.evaluate(() => {
        const voice = window.__schatter.voice;
        const video = voice.screenVideo?.sender;
        // The last one is the large one, where it is sent in several sizes.
        const { maxBitrate, maxFramerate } = video?.getParameters().encodings.at(-1) ?? {};
        if (!video?.track || !maxBitrate) return null;
        return {
          hint: video.track.contentHint,
          fps: maxFramerate,
          mbit: maxBitrate / 1e6,
          voice: voice.sender.getParameters().encodings[0].maxBitrate,
        };
      }),
    );
  const shareAs = async (page, kind) => {
    await page.getByTestId('screen-share').click();
    await page.getByTestId(`screen-share-${kind}`).click();
    await page.locator('[data-testid="screen-share"][aria-pressed="true"]').waitFor();
  };

  await shareAs(olivia, 'motion');
  await gus.getByTestId(`screen-watch-${oliviaId}`).click();
  const size = await playing(gus, oliviaId);
  const meiGetsVideo = await mei.evaluate(() => Object.keys(window.__schatter.voice.screens).length);
  if (meiGetsVideo !== 0) throw new Error('someone who did not ask received the screen');
  step(`a shared screen plays for the person who clicked watch (${size}), and only for them`);

  const game = await sending(olivia);
  if (game.hint !== 'motion' || game.fps !== 60 || game.mbit !== 12 || game.voice !== 32000)
    throw new Error(`a game is not sent as one: ${JSON.stringify(game)}`);
  const line = await waitFor('what the share sends', () =>
    olivia.evaluate(() => document.querySelector('[data-testid="share-stats"]')?.textContent.trim()),
  );
  if (!/^\d+p · \d+ fps · [\d.,]+ Mbit\/s$/.test(line)) throw new Error(`the share says it sends "${line}"`);
  step(`shared as a game it is sent at 60 fps with room to move, and says what it sends (${line})`);

  // A game that shrinks too far is held at two thirds of its size. Nothing is short here, so
  // the browser is made to say that it sends a small picture, as it would on a weak uplink.
  const encoding = (page) =>
    page.evaluate(() => {
      const params = window.__schatter.voice.screenVideo?.sender.getParameters();
      const e = params?.encodings.at(-1);
      return e ? { scale: e.scaleResolutionDownBy ?? 1, fps: e.maxFramerate, keeps: params.degradationPreference } : null;
    });
  const heightSeen = (page, id) =>
    page.evaluate((id) => document.querySelector(`[data-testid="screen-tile-${id}"] video`)?.videoHeight ?? 0, oliviaId);
  const wholeHeight = await heightSeen(gus, oliviaId);
  await olivia.evaluate(() => {
    const sender = window.__schatter.voice.screenVideo.sender;
    const real = sender.getStats.bind(sender);
    window.__realStats = real;
    sender.getStats = async () => {
      const report = await real();
      return {
        forEach: (fn) =>
          report.forEach((s) => fn(s.type === 'outbound-rtp' && s.kind === 'video' ? { ...s, frameWidth: 320, frameHeight: 180 } : s)),
      };
    };
  });
  const heldAs = await waitFor('the share to be held', async () => {
    const e = await encoding(olivia);
    return e?.scale === 1.5 ? e : null;
  }, 20000);
  if (heldAs.fps !== 30 || heldAs.keeps !== 'maintain-resolution') throw new Error(`a share held at the floor is sent as ${JSON.stringify(heldAs)}`);
  // The picture at two thirds, not the first smaller one. On a machine that is short (a runner
  // with two cores) the browser has shrunk the share by itself before it is held, and that
  // picture, smaller still, is what arrives while the hold takes effect.
  let arrives = 0;
  const heldHeight = await waitFor('the picture at two thirds of its size', async () => {
    arrives = await heightSeen(gus, oliviaId);
    return Math.abs(arrives - wholeHeight / 1.5) <= 2 ? arrives : null;
  }).catch(() => {
    throw new Error(`held at two thirds of ${wholeHeight}, the picture arrives ${arrives} high`);
  });
  // Back to what it was, for what follows.
  await olivia.evaluate(async () => {
    const voice = window.__schatter.voice;
    voice.screenVideo.sender.getStats = window.__realStats;
    voice.floor = { held: false, since: 0, holds: 0, goodSince: null, lowSince: null };
    await voice.applyScreenEncoding();
  });
  const freeAs = await encoding(olivia);
  if (freeAs.scale !== 1 || freeAs.fps !== 60) throw new Error(`a share let go is sent as ${JSON.stringify(freeAs)}`);
  // The whole picture comes back where the machine has room for it. Where it has none (a runner
  // with two cores), the browser goes on sending a smaller one: that is its choice once a share
  // is let go, and what the floor is there for. Wrong is only a picture that is sent whole and
  // arrives smaller.
  let cameBack = `${wholeHeight}`;
  try {
    await waitFor('the whole picture to arrive again', async () => (await heightSeen(gus, oliviaId)) === wholeHeight);
  } catch (e) {
    const sent = await olivia.evaluate(async () => {
      let height = 0;
      (await window.__schatter.voice.screenVideo.sender.getStats()).forEach((s) => {
        if (s.type === 'outbound-rtp' && s.kind === 'video') height = s.frameHeight ?? 0;
      });
      return height;
    });
    const seen = await heightSeen(gus, oliviaId);
    if (!(sent > 0 && sent < wholeHeight)) throw new Error(`${e.message}: ${sent} lines are sent, ${seen} arrive`);
    cameBack = `${seen}, which is what this machine sends of ${wholeHeight}`;
  }
  step(`a game that the browser shrinks too far is held at two thirds of its size and 30 fps (${wholeHeight} → ${heldHeight} → ${cameBack}), giving up frames from then on`);

  // The made-up screen has its sound on the left only.
  const sides = await waitFor('the sound of the screen', () =>
    gus.evaluate(async (id) => {
      const stream = window.__schatter.voice.screens[id];
      if (!stream?.getAudioTracks().length) return null;
      const ctx = (window.__sides ??= new AudioContext());
      if (!window.__ears) {
        const split = ctx.createChannelSplitter(2);
        ctx.createMediaStreamSource(new MediaStream(stream.getAudioTracks())).connect(split);
        window.__ears = [0, 1].map((side) => {
          const ear = ctx.createAnalyser();
          split.connect(ear, side);
          return ear;
        });
      }
      const [left, right] = window.__ears.map((ear) => {
        const data = new Float32Array(ear.fftSize);
        ear.getFloatTimeDomainData(data);
        return Math.sqrt(data.reduce((sum, v) => sum + v * v, 0) / data.length);
      });
      return left > 0.05 ? { left, right } : null;
    }, oliviaId),
  );
  if (sides.right > sides.left / 10)
    throw new Error(`the sound of a screen arrives in one channel: left ${sides.left}, right ${sides.right}`);
  step('the sound of a shared screen keeps its left and right');

  // Turned up past 100 %: the choice is kept, and the sound arrives that much louder than it came.
  const screenSound = (page, id) =>
    page.evaluate(async (id) => {
      const voice = window.__schatter.voice;
      const boost = voice.screenBoosts.get(id);
      const video = document.querySelector(`[data-testid="screen-tile-${id}"] video`);
      const state = {
        kept: JSON.parse(localStorage.getItem('schatter.settings')).screenVolumes?.[id],
        element: video.muted ? 0 : video.volume,
        gain: null,
      };
      if (!boost) return state;
      // Before and after the gain node, heard at the same moments.
      const ears = [boost.source, boost.gain].map((node) => {
        const ear = voice.ctx.createAnalyser();
        node.connect(ear);
        return ear;
      });
      await new Promise((r) => setTimeout(r, 300));
      const [came, plays] = ears.map((ear) => {
        const data = new Float32Array(ear.fftSize);
        ear.getFloatTimeDomainData(data);
        return Math.sqrt(data.reduce((sum, v) => sum + v * v, 0) / data.length);
      });
      boost.source.disconnect(ears[0]);
      boost.gain.disconnect(ears[1]);
      return came > 0.01 ? { ...state, gain: plays / came } : null;
    }, id);
  await tile(gus, oliviaId).hover();
  await gus.getByTestId(`screen-volume-${oliviaId}`).fill('150');
  const loud = await waitFor('the sound of the screen, turned up', () => screenSound(gus, oliviaId));
  if (loud.kept !== 1.5 || loud.element !== 0 || !(Math.abs(loud.gain - 1.5) < 0.05))
    throw new Error(`a screen at 150 % is not kept and played at that: ${JSON.stringify(loud)}`);
  await gus.getByTestId(`screen-volume-${oliviaId}`).fill('100');
  const usual = await screenSound(gus, oliviaId);
  if (usual.kept !== 1 || usual.element !== 1 || usual.gain !== null)
    throw new Error(`a screen back at 100 % does not play as it came: ${JSON.stringify(usual)}`);
  step('the sound of a shared screen can be turned up past 100 %');

  await mei.getByTestId(`screen-watch-${oliviaId}`).click();
  await playing(mei, oliviaId);
  step('a second viewer joining later gets the picture too');

  // Everyone who sees the screen sees who watches it; so does the person sharing, on their preview.
  for (const page of [gus, mei, olivia]) {
    const badge = page.getByTestId(`viewers-${oliviaId}`);
    await page.waitForFunction((el) => el?.textContent.trim().startsWith('2'), await badge.elementHandle());
    const label = await badge.getAttribute('aria-label');
    if (!/^Watching: .+, .+$/.test(label)) throw new Error(`the viewers are not named: ${label}`);
  }
  // On hover the names show whole, however long: Mei takes a name as long as a name may be.
  const longViewerName = 'Mei of the Long and Winding Name';
  await mei.evaluate((name) => window.__schatter.setName(name), longViewerName);
  const viewerNames = gus.getByTestId(`viewer-names-${oliviaId}`);
  await gus.getByTestId(`viewers-${oliviaId}`).hover();
  await viewerNames.getByText(longViewerName).waitFor();
  const cutOff = await viewerNames.evaluate((el) => {
    const cut = [...el.children].filter((name) => name.scrollWidth > name.clientWidth).map((name) => name.textContent);
    const box = el.getBoundingClientRect();
    const around = el.closest('figure').getBoundingClientRect();
    if (cut.length) return `cut off: ${cut.join(', ')}`;
    return box.left < around.left || box.right > around.right || box.bottom > around.bottom ? 'they run out of the tile' : '';
  });
  if (cutOff) throw new Error(`the names of the viewers are ${cutOff}`);
  await shot(gus, 'screen-viewers');
  await gus.mouse.move(2, 2);
  await viewerNames.waitFor({ state: 'hidden' });
  await mei.evaluate(() => window.__schatter.setName('Mei'));
  await gus.waitForFunction((id) => window.__schatter.active.memberName(id) === 'Mei', meiId);
  step('the names of the viewers show whole on hover, however long');
  await olivia.waitForFunction(() => {
    const c = document.querySelector('[data-testid="share-preview"] canvas');
    return c && c.width > 16 && c.getContext('2d').getImageData(0, 0, c.width, c.height).data.some((v, i) => i % 4 !== 3 && v > 0);
  });
  await shot(olivia, 'share-preview');
  await olivia.getByTestId('share-preview').click();
  await olivia.waitForFunction(() => document.querySelector('[data-testid="share-preview-live"]')?.videoWidth > 0);
  await olivia.keyboard.press('Escape');
  await mei.getByTestId(`screen-close-${oliviaId}`).click({ force: true });
  await olivia.waitForFunction((id) => document.querySelector(`[data-testid="viewers-${id}"]`)?.textContent.trim().startsWith('1'), oliviaId);
  await mei.getByTestId(`screen-watch-${oliviaId}`).click();
  await playing(mei, oliviaId);
  step('the viewers of a screen are counted and named; the sharer sees a preview and can open it');
  await gus.waitForTimeout(600);
  await shot(gus, 'screen-share');

  // Full screen on a window wider than the picture: all of it stays visible.
  await gus.setViewportSize({ width: 1600, height: 600 });
  await tile(gus, oliviaId).hover();
  await gus.getByTestId(`screen-full-${oliviaId}`).click();
  await gus.waitForFunction(() => !!document.fullscreenElement);
  await gus.waitForTimeout(300);
  const cut = await gus.evaluate((testId) => {
    const video = document.querySelector(`[data-testid="${testId}"] video`);
    const box = video.getBoundingClientRect();
    return box.bottom > innerHeight + 1 || box.top < -1
      ? `video ${Math.round(box.top)}..${Math.round(box.bottom)}, window 0..${innerHeight}`
      : null;
  }, `screen-tile-${oliviaId}`);
  await shot(gus, 'screen-full');
  await gus.evaluate(() => document.exitFullscreen());
  await gus.setViewportSize({ width: 1280, height: 800 });
  if (cut) throw new Error(`the screen is cut off in full screen: ${cut}`);
  step('full screen shows the whole picture');

  // Taken out into a window of its own: gone from the page, whole at any size, in the page's look;
  // back in the page however that window closes; and ceasing to watch in it closes it.
  const takeOut = async () => {
    await tile(gus, oliviaId).hover();
    const [out] = await Promise.all([gus.waitForEvent('popup'), gus.getByTestId(`screen-apart-${oliviaId}`).click()]);
    out.on('pageerror', (e) => {
      throw new Error(`[screen window] page error: ${e.message}`);
    });
    await tile(gus, oliviaId).waitFor({ state: 'detached' });
    await playing(out, oliviaId);
    return out;
  };
  // The window goes with the press, which the browser then cannot say went well.
  const closedBy = (page, id) => Promise.all([page.waitForEvent('close'), page.getByTestId(id).click().catch(() => {})]);
  // Silent before it is taken out, silent there and silent when it is back.
  const silent = async (page) => {
    await tile(page, oliviaId).hover();
    return (await page.getByTestId(`screen-mute-${oliviaId}`).getAttribute('aria-pressed')) === 'true';
  };
  await tile(gus, oliviaId).hover();
  await gus.getByTestId(`screen-mute-${oliviaId}`).click();
  let out = await takeOut();
  if (!(await silent(out))) throw new Error('a silenced screen is heard again in its window');
  // Full screen in it is not tried here: headless Chromium refuses it to a window a page opened,
  // where one with a screen grants it. desktop/check.mjs asks for it, docs/testing.md has it by hand.
  if (await gus.getByTestId('screen-stage').count()) throw new Error('the stage stays though its only screen was taken out');
  for (const size of [{ width: 420, height: 500 }, { width: 900, height: 240 }]) {
    await out.setViewportSize(size);
    await out.waitForTimeout(200);
    const fits = await out.evaluate(() => {
      const b = document.querySelector('video').getBoundingClientRect();
      const page = document.documentElement;
      return {
        fills: Math.abs(b.width - innerWidth) < 2 && Math.abs(b.height - innerHeight) < 2 && b.top > -1 && b.left > -1,
        still: page.scrollHeight <= innerHeight && page.scrollWidth <= innerWidth,
      };
    });
    if (!fits.fills || !fits.still) throw new Error(`the screen in a window of ${size.width}x${size.height}: ${JSON.stringify(fits)}`);
  }
  await tile(out, oliviaId).hover();
  await shot(out, 'screen-apart');
  const looks = (page) => page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue('--accent').trim());
  if (!(await looks(out)) || (await looks(out)) !== (await looks(gus))) throw new Error("the screen's window does not look like the page");
  await out.close();
  await playing(gus, oliviaId);
  if (!(await silent(gus))) throw new Error('a silenced screen is heard again when it is back');
  await gus.getByTestId(`screen-mute-${oliviaId}`).click();
  out = await takeOut();
  await tile(out, oliviaId).hover();
  await closedBy(out, `screen-back-${oliviaId}`);
  await playing(gus, oliviaId);
  out = await takeOut();
  await tile(out, oliviaId).hover();
  await closedBy(out, `screen-close-${oliviaId}`);
  await gus.waitForTimeout(300);
  if (await gus.evaluate(() => Object.keys(window.__schatter.voice.watching).length)) throw new Error('still watched after it was stopped in its window');
  await gus.getByTestId(`screen-watch-${oliviaId}`).click();
  await playing(gus, oliviaId);
  step('a watched screen moves into a window of its own, of any size, and back');

  // Two shared screens, and both on the full screen together.
  await shareAs(gus, 'detail');
  const text = await sending(gus);
  if (text.hint !== 'detail' || text.fps !== 30 || text.mbit !== 4)
    throw new Error(`text is not sent as text: ${JSON.stringify(text)}`);
  await mei.getByTestId(`screen-watch-${gusId}`).click();
  await playing(mei, gusId);
  await tile(mei, gusId).hover();
  await mei.getByTestId('screen-full-all').first().click();
  await mei.waitForFunction(() => document.fullscreenElement?.dataset.testid === 'screen-stage');
  await mei.waitForTimeout(300);
  const both = await mei.evaluate(() =>
    [...document.querySelectorAll('[data-testid="screen-stage"] video')].map((v) => {
      const b = v.getBoundingClientRect();
      return b.height > 100 && b.top >= -1 && b.bottom <= innerHeight + 1 && b.left >= -1 && b.right <= innerWidth + 1;
    }),
  );
  await shot(mei, 'screen-full-all');
  await mei.evaluate(() => document.exitFullscreen());
  if (both.length !== 2 || both.includes(false)) throw new Error(`two screens in full screen: ${both}`);
  await gus.getByTestId('screen-share').click();
  await tile(mei, gusId).waitFor({ state: 'detached' });
  step('two screens fill the full screen side by side');

  // What a share is called. A browser has no window title to offer, so Olivia's share began
  // with none; she gives it one, changes it and takes it away, and everyone reads it at once.
  const captionOf = (page, id) => page.getByTestId(`screen-caption-${id}`);
  const listedAs = (page, id) => page.getByTestId(`screen-title-${id}`);
  // The title stands in its sentence set apart from it (U+2068, U+2069); read without those.
  const plain = (text) => text.replace(/[⁨⁩]/g, '').trim();
  const called = (page, id, want) =>
    waitFor(`the share to be called ${JSON.stringify(want)}`, () =>
      page.evaluate(({ id, want }) => (window.__schatter.active.voice[id]?.title ?? null) === want, { id, want }),
    );
  const titleField = olivia.getByTestId('share-title');
  if (plain(await captionOf(gus, oliviaId).innerText()) !== 'Olivia' || (await listedAs(mei, oliviaId).count()))
    throw new Error('a share from a browser starts with a title');
  if ((await titleField.inputValue()) !== '' || (await olivia.getByTestId('share-title-hint').count()))
    throw new Error('the sharer is shown a title where there is none');
  await titleField.fill('  Factorio ');
  await titleField.press('Enter');
  for (const page of [gus, mei]) await called(page, oliviaId, 'Factorio');
  const onTile = plain(await captionOf(gus, oliviaId).innerText());
  const inList = plain(await listedAs(mei, oliviaId).innerText());
  if (onTile !== 'Olivia is showing: Factorio' || inList !== 'showing: Factorio')
    throw new Error(`a share called Factorio is shown as "${onTile}" and listed as "${inList}"`);
  // The sharer goes on seeing what everyone reads, and that the server reads it too.
  await olivia.getByTestId('share-title-hint').waitFor();
  if ((await titleField.inputValue()) !== 'Factorio') throw new Error('the sharer does not see the title of their own share');
  await shot(olivia, 'share-title');
  await gus.waitForTimeout(300);
  await shot(gus, 'screen-title');
  step('a share gets a title from its sharer, read on the tile and in the list');

  // The same title again is not sent: nobody is told what they know.
  await olivia.evaluate(() => {
    const conn = window.__schatter.active;
    window.__sent = [];
    window.__send = conn.send;
    conn.send = (frame) => (window.__sent.push(frame.t), window.__send.call(conn, frame));
  });
  await titleField.fill('Factorio  ');
  await titleField.press('Enter');
  // What a window may be called: more than a line, markup, far too long. It is text, cut to an end.
  await titleField.fill('Kontoauszug\t–   Firefox');
  await titleField.press('Enter');
  await called(gus, oliviaId, 'Kontoauszug – Firefox');
  const markupTitle = '<img src=x onerror=alert(1)> **bold** [a](https://example.org)';
  await titleField.fill(markupTitle);
  await titleField.press('Enter');
  await called(gus, oliviaId, markupTitle);
  const titleRead = await captionOf(gus, oliviaId).evaluate((el) => ({ text: el.textContent, made: el.querySelectorAll('*').length }));
  if (plain(titleRead.text) !== `Olivia is showing: ${markupTitle}` || titleRead.made) throw new Error(`a title was read as markup: ${JSON.stringify(titleRead)}`);
  const longTitle = 'A window title that goes on and on and on. '.repeat(8);
  // The field takes no more than a title holds; a window's name comes as long as it likes.
  await titleField.fill(longTitle);
  if ((await titleField.inputValue()).length !== 64) throw new Error('the field for a title takes more than a title holds');
  // Counted in characters, without the white space a pasted line begins with.
  await titleField.fill('🦀'.repeat(70));
  if ((await titleField.inputValue()) !== '🦀'.repeat(64)) throw new Error('the field for a title counts an emoji as more than one character');
  await titleField.fill(`${' '.repeat(70)}Factorio`);
  if ((await titleField.inputValue()) !== 'Factorio') throw new Error('the field for a title keeps the white space of a pasted line and loses the rest');
  await titleField.press('Escape');
  await olivia.evaluate((title) => window.__schatter.voice.setShareTitle(title), longTitle);
  const shortened = `${[...longTitle].slice(0, 63).join('').trimEnd()}…`;
  for (const page of [gus, mei]) await called(page, oliviaId, shortened);
  for (const [page, el] of [[gus, captionOf(gus, oliviaId)], [mei, listedAs(mei, oliviaId)], [olivia, listedAs(olivia, oliviaId)]]) {
    const titleFit = await el.evaluate((el) => {
      const box = el.getBoundingClientRect();
      const around = (el.closest('figure') ?? el.closest('nav, aside') ?? document.body).getBoundingClientRect();
      return { inside: box.left >= around.left - 1 && box.right <= around.right + 1, wide: innerWidth >= document.documentElement.scrollWidth, whole: el.title };
    });
    if (!titleFit.inside || !titleFit.wide || plain(titleFit.whole) !== `Olivia is showing: ${shortened}`)
      throw new Error(`a long title does not fit where it is shown: ${JSON.stringify(titleFit)}`);
  }
  await shot(gus, 'screen-title-long');
  // Escape leaves the title as it is; the cross takes it away, for everyone.
  await titleField.fill('Not this');
  await titleField.press('Escape');
  if ((await titleField.inputValue()) !== shortened) throw new Error('Escape did not put back the title that is shown');
  // Without a connection nothing is sent, and the sharer goes on seeing what the others read.
  const unsent = await olivia.evaluate(() => {
    const { active: conn, voice } = window.__schatter;
    const send = conn.send;
    conn.send = () => false;
    voice.setShareTitle('Never sent');
    conn.send = send;
    return voice.shareTitle;
  });
  if (unsent !== shortened) throw new Error(`a title that was not sent is shown to the sharer: ${JSON.stringify(unsent)}`);
  // Pressed while something new stands in the field, the cross does not send that first (counted below).
  await titleField.fill('Not this either');
  await olivia.getByTestId('share-title-remove').click();
  for (const page of [gus, mei]) await called(page, oliviaId, null);
  await listedAs(mei, oliviaId).waitFor({ state: 'detached' });
  if (plain(await captionOf(gus, oliviaId).innerText()) !== 'Olivia') throw new Error('a title that was taken away is still on the tile');
  if ((await titleField.inputValue()) !== '' || (await olivia.getByTestId('share-title-hint').count()))
    throw new Error('the sharer still sees a title that was taken away');
  const titlesSent = await olivia.evaluate(() => {
    window.__schatter.active.send = window.__send;
    return window.__sent.filter((t) => t === 'screen_title').length;
  });
  if (titlesSent !== 4) throw new Error(`three changes and one removal were sent as ${titlesSent} requests`);
  step('a title is changed and taken away for everyone; it is text, cut to an end, and sent only when it changes');

  // The desktop app hands over what the picked window is called, once: the share starts with
  // it. Played here by a stand-in for the app's bridge, since a browser has no such thing.
  const asDesktop = (page, name) =>
    page.evaluate((name) => {
      window.__windowTitle = name;
      const bridge = {
        version: '0.0.0',
        canUpdate: false,
        gpuEncoding: () => null,
        shareTitle: async () => {
          const title = window.__windowTitle;
          window.__windowTitle = null;
          return title;
        },
      };
      window.schatterDesktop = new Proxy(bridge, { get: (t, k) => (k in t ? t[k] : async () => null) });
    }, name);
  const shareIs = (page, id, on) =>
    waitFor(`the share to be ${on ? 'there' : 'over'}`, () =>
      page.evaluate(({ id, on }) => window.__schatter.active.voice[id]?.screen === on, { id, on }),
    );
  await asDesktop(gus, '  Satisfactory‮ –\tSession 4 ');
  await shareAs(gus, 'detail');
  await called(mei, gusId, 'Satisfactory – Session 4');
  if ((await gus.getByTestId('share-title').inputValue()) !== 'Satisfactory – Session 4') throw new Error('the sharer is not shown the title their share began with');
  await gus.getByTestId('share-title-hint').waitFor();
  await gus.getByTestId('screen-share').click();
  await shareIs(mei, gusId, false);
  await called(mei, gusId, null);
  if (await listedAs(mei, gusId).count()) throw new Error('a share that ended is still listed with its title');
  // Switched off in the settings, the window's title stays where it is: the share starts
  // without one (and the app is still asked, so that it forgets), and one can be typed.
  await gus.getByTestId('open-settings').click();
  await gus.getByTestId('settings-tab-screen').click();
  await gus.getByTestId('send-window-title').uncheck();
  await gus.keyboard.press('Escape');
  await gus.evaluate(() => (window.__windowTitle = 'Kontoauszug – Firefox'));
  await shareAs(gus, 'detail');
  await shareIs(mei, gusId, true);
  const titleKept = await gus.evaluate(() => ({ left: window.__windowTitle, mine: window.__schatter.voice.shareTitle }));
  const titleSeen = await mei.evaluate((id) => window.__schatter.active.voice[id]?.title ?? null, gusId);
  if (titleKept.left !== null || titleKept.mine !== '' || titleSeen !== null)
    throw new Error(`with the setting off: the app keeps ${titleKept.left}, the share is called ${JSON.stringify(titleKept.mine)} and seen as ${titleSeen}`);
  await gus.getByTestId('share-title').fill('Rechnungen');
  await gus.getByTestId('share-title').press('Enter');
  await called(mei, gusId, 'Rechnungen');
  await gus.getByTestId('screen-share').click();
  await shareIs(mei, gusId, false);
  await gus.getByTestId('open-settings').click();
  await gus.getByTestId('settings-tab-screen').click();
  await gus.getByTestId('send-window-title').check();
  await gus.getByTestId('settings-tab-voice').click();
  await gus.keyboard.press('Escape');
  await gus.evaluate(() => {
    delete window.schatterDesktop;
    window.__schatter.voice.notice = null;
  });
  step('the desktop app\'s share starts with the window\'s title, unless that is switched off; it ends with the share');

  // A viewer who cannot show the codec of a share. Gus's browser claims a graphics card that
  // encodes H.264, so that is what he sends; Mei's takes VP8 and nothing else.
  const codecOf = (page) => page.evaluate(() => window.__schatter.voice.shareStats?.codec ?? null);
  await gus.evaluate(() => {
    navigator.mediaCapabilities.encodingInfo = async () => ({ supported: true, smooth: true, powerEfficient: true });
  });
  await mei.evaluate(() => {
    const answer = RTCPeerConnection.prototype.createAnswer;
    RTCPeerConnection.prototype.createAnswer = function (...args) {
      const vp8 = RTCRtpReceiver.getCapabilities('video').codecs.filter((c) => /\/(VP8|rtx)$/i.test(c.mimeType));
      for (const tr of this.getTransceivers()) {
        if (tr.receiver.track.kind === 'video' && tr.currentDirection === null && !tr.sender.track) tr.setCodecPreferences(vp8);
      }
      return answer.apply(this, args);
    };
  });
  await shareAs(gus, 'detail');
  await olivia.getByTestId(`screen-watch-${gusId}`).click();
  await playing(olivia, gusId);
  const first = await waitFor('the codec of the share', () => codecOf(gus));
  if (first !== 'H.264 Main') throw new Error(`a browser that encodes H.264 well sends ${first}`);
  await mei.getByTestId(`screen-watch-${gusId}`).click();
  await playing(mei, gusId);
  const second = await waitFor('the share to change its codec', async () => ((await codecOf(gus)) === 'VP8' ? 'VP8' : null));
  // Whoever was watching already keeps watching through the change. The picture stands still
  // until the first whole one in the new codec is here, and a slow machine (a runner with two
  // cores) takes longer over that than a second and a half: what counts is that it moves again.
  // Moving is new pictures on the element, not only its clock: a share has sound, and in some
  // versions of the browser the clock of the element goes on with the sound while the picture
  // stands still.
  await playing(olivia, gusId);
  const moving = () =>
    olivia.evaluate(async (testId) => {
      const video = document.querySelector(`[data-testid="${testId}"] video`);
      if (!video) return 0;
      const before = video.currentTime;
      const shown = video.getVideoPlaybackQuality().totalVideoFrames;
      await new Promise((r) => setTimeout(r, 1000));
      return video.getVideoPlaybackQuality().totalVideoFrames - shown >= 2 ? video.currentTime - before : 0;
    }, `screen-tile-${gusId}`);
  // What a call receives or sends as video, read twice two seconds apart: when a picture stands
  // still this says whether nothing arrives, nothing is decoded, or no whole picture was sent,
  // and under which payload type and codec; with what the track was agreed to take.
  const videoStats = (page, way) =>
    page.evaluate(async (way) => {
      const pc = window.__schatter.voice.pc;
      const read = async () => {
        const out = [];
        const report = await pc.getStats();
        report.forEach((s) => {
          if (s.type !== `${way}-rtp` || s.kind !== 'video') return;
          const codec = report.get(s.codecId);
          const common = { mid: s.mid, ssrc: s.ssrc, pt: codec?.payloadType, codec: codec?.mimeType ?? '?', pli: s.pliCount ?? 0, nack: s.nackCount ?? 0, fir: s.firCount ?? 0 };
          out.push(
            way === 'inbound'
              ? { ...common, packets: s.packetsReceived, lost: s.packetsLost, discarded: s.packetsDiscarded, frames: s.framesReceived, decoded: s.framesDecoded ?? 0, key: s.keyFramesDecoded ?? 0, dropped: s.framesDropped ?? 0, emitted: s.jitterBufferEmittedCount, decoder: s.decoderImplementation, height: s.frameHeight }
              : { ...common, packets: s.packetsSent, resent: s.retransmittedPacketsSent, encoded: s.framesEncoded ?? 0, key: s.keyFramesEncoded ?? 0, encoder: s.encoderImplementation, height: s.frameHeight },
          );
        });
        return out;
      };
      const first = await read();
      await new Promise((r) => setTimeout(r, 2000));
      const second = await read();
      // What each video track of this kind was agreed to carry, from the descriptions.
      const agreed = pc.getTransceivers()
        .filter((t) => (way === 'inbound' ? t.receiver : t.sender).track?.kind === 'video' && t.mid !== null)
        .map((t) => ({
          mid: t.mid,
          direction: t.currentDirection,
          codecs: (way === 'inbound' ? t.receiver : t.sender).getParameters().codecs.map((c) => `${c.payloadType}=${c.mimeType.replace('video/', '')}`).join(' '),
        }));
      return JSON.stringify({ first, second, agreed });
    }, way);
  await waitFor('the earlier viewer to see the picture move again', async () => (await moving()) >= 0.5).catch(async () => {
    const [olivias, meis, sends] = await Promise.all([videoStats(olivia, 'inbound'), videoStats(mei, 'inbound'), videoStats(gus, 'outbound')]);
    throw new Error(`the earlier viewer lost the picture when the codec changed; she receives ${olivias}; the later viewer receives ${meis}; the share sends ${sends}`);
  });
  await gus.getByTestId('screen-share').click();
  await tile(mei, gusId).waitFor({ state: 'detached' });
  await tile(olivia, gusId).waitFor({ state: 'detached' });
  step(`a share sent as ${first} changes to ${second} when a viewer cannot show it, for everyone`);

  await olivia.getByTestId('screen-share').click();
  await tile(gus, oliviaId).waitFor({ state: 'detached' });
  await tile(mei, oliviaId).waitFor({ state: 'detached' });
  await hears(gus, oliviaId);
  await olivia.getByTestId('share-preview').waitFor({ state: 'detached' });
  step('stopping the share removes it for everyone; voice continues');

  // Listen only.
  // Mei shares; then only the crew may speak in the Lounge, and she is not in it.
  const speakIn = async (testId) => {
    await channelMenu(olivia, 'Lounge', 'cm-settings');
    await olivia.getByTestId('acl-change-speak').click();
    if (testId === 'acl-save') await olivia.getByTestId('acl-group-crew').check();
    await olivia.getByTestId(testId).click();
    await olivia.getByTestId('acl-speak').filter({ hasText: testId === 'acl-save' ? 'crew' : 'Everyone' }).waitFor();
    await olivia.keyboard.press('Escape');
  };
  await shareAs(mei, 'detail');
  await olivia.getByTestId(`screen-watch-${meiId}`).waitFor();
  await speakIn('acl-save');
  await mei.locator('[data-testid="voice-panel"][data-silenced="channel"]').waitFor();
  await mei.getByTestId('voice-panel').getByRole('status').filter({ hasText: 'May not speak here' }).waitFor();
  // Her share ended with it: nothing of hers is passed on, and nothing on her side says otherwise.
  await olivia.getByTestId(`screen-watch-${meiId}`).waitFor({ state: 'detached' });
  await mei.getByTestId('share-preview').waitFor({ state: 'detached' });
  const pretends = await mei.evaluate(() => {
    const voice = window.__schatter.voice;
    const off = (id) => document.querySelector(`[data-testid="${id}"]`).disabled;
    return {
      capture: !!voice.capture,
      sharing: voice.sharing,
      microphone: voice.mic.out.enabled,
      muteButton: !off('voice-mute'),
      shareButton: !off('screen-share'),
    };
  });
  const pretended = Object.keys(pretends).filter((what) => pretends[what]);
  if (pretended.length > 0) throw new Error(`may not speak, but still on: ${pretended.join(', ')}`);
  await waitFor('the tab icon to lose its red dot', async () => (await tabIcon(mei)) === '/favicon.svg');
  for (const page of [olivia, gus, mei]) {
    await page.locator(`[data-testid="voice-user-${meiId}"][data-silenced="channel"][data-speaking="false"]`).waitFor();
  }
  await mei.getByTestId('open-soundboard').click();
  await mei.getByTestId('sound-idle').filter({ hasText: 'Nobody hears you' }).waitFor();
  await mei.getByTestId('sound-close').click();
  // Allowed to speak again, she is heard again, without having to do anything.
  await speakIn('acl-default');
  await mei.locator('[data-testid="voice-panel"]:not([data-silenced])').waitFor();
  await hears(olivia, meiId);
  if ((await tabIcon(mei)) !== '/favicon-live.svg') throw new Error('no red dot on the tab icon when allowed to speak again');
  step('someone a channel lets only listen is told so, as are the others; their share ends and nothing pretends to send');

  // What the two others receive of Gus, counted by their browsers where his voice is decoded.
  // The mark at his name is no measure: it goes quiet on the server's word that he is muted,
  // whether or not his voice still arrives.
  const fromGus = (ms) => Promise.all([olivia, mei].map((page) => loudness(page, gusId, ms)));
  // How many packets of his voice have reached each of the two, by the same statistics.
  const packetsFromGus = () =>
    Promise.all(
      [olivia, mei].map((page) =>
        page.evaluate(async (id) => {
          const voice = window.__schatter.voice;
          const track = voice.remotes.get(id)?.stream.getAudioTracks()[0];
          if (!track || !voice.pc) return null;
          for (const stat of (await voice.pc.getStats()).values()) {
            if (stat.type === 'inbound-rtp' && stat.kind === 'audio' && stat.trackIdentifier === track.id) return stat.packetsReceived;
          }
          return null;
        }, gusId),
      ),
    );
  const spoken = await waitFor('Gus to be heard before he mutes', async () => {
    const levels = await fromGus(1500);
    return levels.every((level) => level > 0.05) ? levels : null;
  });
  await gus.getByTestId('voice-mute').click();
  await olivia
    .locator(`[data-testid="voice-user-${gusId}"][data-speaking="false"]`)
    .waitFor();
  if ((await tabIcon(gus)) !== '/favicon.svg') throw new Error('red dot on the tab icon while muted');
  // A second for what was on its way. After it not one packet of his voice may arrive: the
  // server passes none on from the moment it takes his word that he is muted.
  await olivia.waitForTimeout(1000);
  const gotByThen = await packetsFromGus();
  // What the others play is silence only once their browsers have let go of him. His voice
  // ends in mid-word for them, and a browser covers that as it covers packets lost on the
  // way: it plays out what it holds, draws the last sound on and lets it fade. Where that was
  // measured it took 0.8 to 1.1 s from his last packet, and longer where a browser held more
  // of him back because it had been kept waiting. So the two seconds in which his track is
  // still there, still played and a thousand times quieter than speech at the most begin when
  // that is over.
  let muted;
  for (const start = Date.now(); ; ) {
    muted = await fromGus(2000);
    if (muted.includes(null)) throw new Error(`Gus is muted and one of the others no longer plays his track at all, so nothing was measured: ${muted}`);
    if (muted.every((level) => level <= 0.001)) break;
    if (Date.now() - start > 10000) throw new Error(`Gus is muted and the others still play sound from him: ${muted} (speaking: ${spoken})`);
  }
  const gotByNow = await packetsFromGus();
  if (gotByThen.includes(null) || gotByNow.some((count, i) => count !== gotByThen[i])) {
    throw new Error(`Gus is muted and the others still receive his voice: ${gotByThen} packets a second after he muted, ${gotByNow} later`);
  }
  step('muting stops the audio for everyone else');

  await mei.getByTestId('voice-leave').click();
  await olivia.getByTestId(`voice-user-${meiId}`).waitFor({ state: 'detached' });
  await hears(gus, oliviaId);
  step('leaving removes the person; the call continues');

  await olivia.getByTestId(`member-${meiId}`).waitFor();
  await mei.getByTestId('server-menu').click();
  await mei.getByTestId('menu-leave').click();
  await mei.getByTestId('confirm-action').click();
  await olivia.getByTestId(`member-${meiId}`).waitFor({ state: 'detached' });
  await mei.getByTestId('composer').waitFor({ state: 'detached' });
  step('leaving the server ends the membership; the others see it');

  // Moderation.
  await say(gus, 'please delete me');
  const doomed = messageRow(olivia, 'please delete me');
  await doomed.waitFor();
  await doomed.hover();
  await doomed.getByTestId('message-delete').click();
  await olivia.getByTestId('confirm-action').click();
  await messageRow(gus, 'please delete me').waitFor({ state: 'detached' });
  step('a moderator deletes a message; it disappears for its author too');

  await olivia.getByTestId(`member-${gusId}`).click({ button: 'right' });
  await olivia.getByTestId('mod-voice-kick').click();
  await olivia.getByTestId(`voice-user-${gusId}`).waitFor({ state: 'detached' });
  await gus.waitForTimeout(3000); // an automatic rejoin would have happened by now
  const gusVoice = await gus.evaluate(() => window.__schatter.voice.status);
  if (gusVoice !== 'idle' || (await olivia.getByTestId(`voice-user-${gusId}`).count()) > 0) {
    throw new Error(`disconnected from voice by a moderator, but voice is ${gusVoice}`);
  }
  await gus.getByTestId('channel-Lounge').press('Enter');
  await connected(gus);
  await olivia.getByTestId(`voice-user-${gusId}`).waitFor();
  step('a moderator disconnects someone from voice; they stay out until they join again');

  await olivia.getByTestId(`member-${gusId}`).click({ button: 'right' });
  await olivia.getByTestId('mod-timeout').click();
  await olivia.getByTestId('mod-reason').fill('a short break');
  await olivia.getByTestId('mod-submit').click();
  await gus.getByTestId('timed-out').waitFor();
  await gus.getByTestId(`voice-user-${gusId}`).waitFor({ state: 'detached' });
  // The place to write is put away, and the way to attach a file with it.
  for (const control of ['composer', 'attach', 'send']) {
    if (await gus.getByTestId(control).isVisible()) throw new Error(`a timed-out person is still offered "${control}"`);
  }
  // A message sent all the same, on the page's own connection and past what the page offers:
  // the server refuses it, the page says so at the message, and Olivia is not shown it.
  const toldBefore = gus.received.length;
  await gus.evaluate(() => {
    const conn = window.__schatter.active;
    conn.sendMessage(conn.activeChannel, 'Written while timed out.');
  });
  const answer = await waitFor('the server to answer a message from someone timed out', () =>
    gus.received
      .slice(toldBefore)
      .map((frame) => JSON.parse(frame))
      .find((frame) => frame.t === 'error' || (frame.t === 'message' && frame.m.content === 'Written while timed out.')),
  );
  if (answer.code !== 'timed_out') throw new Error(`a timed-out person wrote, and the server answered ${JSON.stringify(answer)}`);
  await gus.locator('[data-testid="message"].failed', { hasText: 'Written while timed out.' }).waitFor();
  await olivia.waitForTimeout(300);
  if ((await messageRow(olivia, 'Written while timed out.').count()) > 0) throw new Error('the message of a timed-out person reached someone else');
  step('a timed-out person is told so, has no place to write, is refused by the server when writing all the same, and is out of voice');

  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-moderation').click();
  await olivia.getByTestId('mod-tab-audit').click();
  await olivia
    .locator('[data-testid="audit-entry"]', { hasText: 'timed out Gus' })
    .filter({ hasText: 'a short break' })
    .filter({ hasText: 'signed', hasNotText: 'not signed' })
    .waitFor();
  await olivia
    .locator('[data-testid="audit-entry"]', { hasText: 'deleted a message by Gus' })
    .filter({ hasText: 'signed', hasNotText: 'not signed' })
    .waitFor();
  await shot(olivia, 'moderation-audit');
  await olivia.keyboard.press('Escape');
  step('the audit log shows who did what, with verified signatures');

  await olivia.getByTestId(`member-${gusId}`).click({ button: 'right' });
  await olivia.getByTestId('mod-kick').click();
  await olivia.getByTestId('mod-reason').fill('enough');
  await olivia.getByTestId('mod-submit').click();
  await olivia.getByTestId(`member-${gusId}`).waitFor({ state: 'detached' });
  await gus.getByText('You were removed from this server. Reason: enough').waitFor();
  step('a kicked person is disconnected and told why');

  // The browser Gus sat at takes another identity. The picture kept in it was chosen for
  // Gus: the newcomer does not wear it, here or for the others, and it is not sent for them.
  const sentAsGus = gus.sent.length;
  await gus.getByTestId('open-settings').click();
  await gus.getByTestId('settings-tab-profile').click();
  await gus.getByTestId('avatar-remove').waitFor();
  await gus.getByTestId('identity-file').setInputFiles({
    name: 'hedda.json',
    mimeType: 'application/json',
    buffer: Buffer.from(JSON.stringify({ type: 'schatter-identity', v: 1, secret: '5a'.repeat(32), name: 'Hedda' })),
  });
  // Replacing an identity is asked first; until then nothing has changed.
  await gus.getByTestId('identity-replace').click();
  await gus.getByTestId('avatar-remove').waitFor({ state: 'detached' });
  await gus.keyboard.press('Escape');
  await gus.getByTestId('invite-input').fill(inviteLink);
  await gus.getByTestId('invite-submit').click();
  await gus.getByTestId('composer').waitFor();
  const heddaId = await userId(gus);
  if (heddaId === gusId) throw new Error('the identity was not replaced');
  // A message there and back: whatever the page sends on arriving has been sent by then.
  await say(gus, 'A new face.');
  await messageRow(olivia, 'A new face.').waitFor();
  if (gus.sent.slice(sentAsGus).some((frame) => frame.includes('"set_avatar"'))) {
    throw new Error('the picture of the identity before was sent for the imported one');
  }
  if ((await gus.locator('[data-testid="open-settings"] img').count()) > 0 || (await olivia.locator(`[data-testid="member-${heddaId}"] img`).count()) > 0) {
    throw new Error('the imported identity is shown with the picture of the one before');
  }
  step('an imported identity does not get the picture of the one before');

  // Someone whose microphone hears nothing but a keyboard: the level passes
  // the threshold again and again, and the gate stays shut all the same, or
  // nearly: Chromium's noise suppression makes a click now and then look like
  // a voice, so a short opening is allowed for. By loudness alone the gate
  // would be open all the time.
  typist = await chromium.launch({ args: typingKeys });
  const kit = await person('Kit', inviteLink, undefined, typist);
  await kit.getByTestId('open-settings').click();
  await kit.getByTestId('settings-tab-voice').click();
  await kit.getByTestId('mic-test').click();
  await kit.waitForFunction(() => window.__schatter.voice.micVoice);
  const heard = await kit.evaluate(async () => {
    const { voice, settings } = window.__schatter;
    const seen = { looks: 0, loud: 0, open: 0 };
    for (const end = Date.now() + 12000; Date.now() < end; seen.looks++) {
      if (voice.micLevel > settings.data.gateThreshold + 10) seen.loud++;
      if (voice.micOpen) seen.open++;
      await new Promise((r) => setTimeout(r, 50));
    }
    return seen;
  });
  if (heard.loud < heard.looks / 4) throw new Error(`the typing was not loud enough to test anything: ${JSON.stringify(heard)}`);
  if (heard.open > heard.looks / 5) throw new Error(`typing opened the voice gate: ${JSON.stringify(heard)}`);
  await kit.keyboard.press('Escape');
  step('typing louder than the threshold does not keep the voice gate open');

  // A theme is worn the moment it is chosen, and after a reload it is there
  // before the app is: theme.js sets it while the page is still being read.
  const worn = (page) => page.evaluate(() => document.documentElement.dataset.theme);
  const ground = (page) => page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  const other = (await worn(kit)) === 'moss-dark' ? 'moss-light' : 'moss-dark';
  const before = await ground(kit);
  await kit.getByTestId('open-settings').click();
  await kit.getByTestId('settings-tab-look').click();
  await kit.getByTestId(`theme-${other}`).click();
  if ((await worn(kit)) !== other) throw new Error(`chose ${other}, the page wears ${await worn(kit)}`);
  if ((await ground(kit)) === before) throw new Error('the theme changed and the page looks the same');
  // An accent of one's own starts at the theme's and then follows the slider.
  const hue = (page) => page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue('--accent-h').trim());
  const themeHue = await hue(kit);
  await kit.getByTestId('accent-own').check();
  if (Math.abs((await hue(kit)) - themeHue) > 1) throw new Error(`an own accent started at hue ${await hue(kit)}, the theme's is ${themeHue}`);
  // A quick pick is worn as it is chosen; red is one of them.
  await kit.getByTestId('accent-pick-red').click();
  if ((await hue(kit)) !== '27') throw new Error(`picked red, the accent's hue is ${await hue(kit)}`);
  if ((await kit.getByTestId('accent-pick-red').getAttribute('aria-pressed')) !== 'true') throw new Error('red was picked and is not shown as picked');
  await kit.getByTestId('accent-hue').fill('250');
  if ((await hue(kit)) !== '250') throw new Error(`the accent's hue is ${await hue(kit)}, the slider says 250`);
  await kit.getByTestId('accent-hue').scrollIntoViewIfNeeded();
  await shot(kit, 'appearance');
  await kit.keyboard.press('Escape');
  await kit.addInitScript(() => {
    document.addEventListener('readystatechange', () => {
      window.__early ??= [document.documentElement.dataset.theme, document.documentElement.style.getPropertyValue('--accent-h')];
    });
  });
  await kit.reload();
  await kit.getByTestId('composer').waitFor();
  const early = await kit.evaluate(() => window.__early);
  if (early?.[0] !== other || early?.[1] !== '250') throw new Error(`before the app started the page wore ${early}, not ${other} with hue 250`);
  step('a theme and an accent of one\'s own are worn at once, and after a reload before the app starts');

  {
    const phone = await browser.newContext({
      viewport: { width: 390, height: 780 },
      deviceScaleFactor: 2,
      colorScheme: 'light',
      hasTouch: true,
      isMobile: true,
    });
    await wearTheme(phone);
    await askForHandle(phone);
    const page = await phone.newPage();
    await page.goto(inviteLink);
    await shot(page, 'welcome-phone-light');
    await page.getByTestId('name-input').fill('Lin');
    await page.getByTestId('name-submit').click();
    await page.getByTestId('composer').waitFor();
    await messageRow(page, 'Nothing to add').waitFor();
    await shot(page, 'main-phone-light');
    const last = messageRow(page, 'Nothing to add');
    await last.getByTestId('message-react').click();
    await page.getByTestId('emoji-search').fill('thumbs up');
    await page.getByTestId('emoji-picker').getByRole('button', { name: 'thumbs up' }).click();
    const reacted = page.locator('.msg.reacted').first();
    await reacted.waitFor();
    const clash = await reacted.evaluate((row) => {
      if (!matchMedia('(hover: none)').matches) return 'this is not a touch page';
      const chips = row.querySelector('.reactions').getBoundingClientRect();
      const tools = row.querySelector('.tools').getBoundingClientRect();
      return tools.top < chips.bottom - 0.5 ? 'the toolbar overlaps the reactions' : '';
    });
    if (clash) throw new Error(`on a phone: ${clash}`);
    step('on a phone the toolbar sits under the reactions');

    // A person on a phone: a tap opens the card, inside the window, and its last button
    // stands in for the right click.
    const inWindow = (what) =>
      page.getByTestId(what).evaluate((el) => {
        const box = el.getBoundingClientRect();
        return box.left >= 0 && box.top >= 0 && box.right <= innerWidth && box.bottom <= innerHeight && box.width > 0;
      });
    await page.locator('[data-testid="message"] [data-testid="author"]').last().tap();
    await page.getByTestId('person-card').waitFor();
    if (!(await inWindow('person-card'))) throw new Error('on a phone the card of an author does not fit the window');
    await shot(page, 'card-phone-light');
    await page.getByTestId('member-menu').tap();
    await page.getByTestId('person-menu').getByTestId('member-copy-id').waitFor();
    if (!(await inWindow('person-menu'))) throw new Error('on a phone the menu of a person does not fit the window');
    if (shots) await page.waitForTimeout(300); // the menu fades in
    await shot(page, 'card-menu-phone-light');
    // A tap elsewhere puts both away.
    await page.getByTestId('channel-title').tap();
    await page.getByTestId('person-card').waitFor({ state: 'detached' });
    await page.getByTestId('person-menu').waitFor({ state: 'detached' });
    // In the drawer of the members too.
    await page.locator('.members-toggle').tap();
    await page.locator('[data-testid^="member-"]').first().tap();
    await page.getByTestId('person-card').waitFor();
    if (!(await inWindow('person-card'))) throw new Error('on a phone the card of a member does not fit the window');
    if (shots) await page.waitForTimeout(300); // the card fades in
    await shot(page, 'card-drawer-phone-light');
    await page.keyboard.press('Escape');
    await page.getByTestId('person-card').waitFor({ state: 'detached' });
    await page.evaluate(() => (window.__schatter.drawer = 'none'));
    step('on a phone a tap opens the card, its button the menu, and both fit the window');

    // The settings on a phone: every tab in view without scrolling sideways, and an
    // explanation opens on a tap and stays inside the window.
    await page.keyboard.press('Escape');
    await page.evaluate(() => (window.__schatter.dialog = { kind: 'settings' }));
    await page.getByTestId('settings-tab-profile').waitFor();
    if (shots) await page.waitForTimeout(300); // the dialog fades in
    await shot(page, 'settings-phone-light');
    await page.getByTestId('settings-tab-voice').tap();
    const tabsFit = () => {
      const nav = document.querySelector('[role="dialog"] [role="tablist"]');
      const box = nav.getBoundingClientRect();
      const out = [...nav.children].filter((t) => {
        const r = t.getBoundingClientRect();
        return r.left < box.left - 0.5 || r.right > box.right + 0.5 || t.scrollWidth > t.clientWidth || t.scrollHeight > t.clientHeight;
      });
      const pane = document.querySelector('[role="tabpanel"]').parentElement.parentElement;
      return out.length ? `tabs cut off: ${out.map((t) => t.textContent.trim())}` : pane.scrollWidth > pane.clientWidth ? 'the settings scroll sideways' : '';
    };
    const cramped = await page.evaluate(tabsFit);
    if (cramped) throw new Error(`on a phone: ${cramped}`);
    const tapped = page.getByTestId('settings-panel').locator('.term').first();
    await tapped.scrollIntoViewIfNeeded();
    await tapped.tap();
    const phoneTip = await tipOf(page, tapped);
    await phoneTip.waitFor();
    if (!(await whole(phoneTip))) throw new Error('on a phone the explanation is cut off or covered');
    await shot(page, 'settings-term-phone-light');
    await page.getByRole('heading', { name: 'Settings' }).tap();
    await phoneTip.waitFor({ state: 'hidden' });
    step('on a phone the settings tabs fit and an explanation opens on a tap');

    // Another language: the words change while the app runs, without a reload, dates follow, and
    // the longer German tab names still fit a phone. The choice is kept.
    await page.getByTestId('settings-tab-look').tap();
    await page.getByTestId('language').selectOption('de');
    await page.getByRole('heading', { name: 'Einstellungen' }).waitFor();
    await page.getByTestId('settings-tab-look').getByText('Aussehen').waitFor();
    const german = await page.evaluate(() => ({
      lang: document.documentElement.lang,
      kept: JSON.parse(localStorage.getItem('schatter.settings')).language,
      composer: document.querySelector('[data-testid="composer"]')?.getAttribute('placeholder') ?? '',
    }));
    if (german.lang !== 'de' || german.kept !== 'de' || !german.composer.startsWith('Nachricht an'))
      throw new Error(`German did not take everywhere: ${JSON.stringify(german)}`);
    const crampedDe = await page.evaluate(tabsFit);
    if (crampedDe) throw new Error(`on a phone, in German: ${crampedDe}`);
    await shot(page, 'settings-phone-german');
    await page.getByTestId('language').selectOption('system');
    await page.getByRole('heading', { name: 'Settings' }).waitFor();
    step('the language changes while the app runs, and German fits a phone');
    await phone.close();
  }

  // Two changes of a microphone setting in a row fetch the microphone twice, and the first
  // fetch may come back last. The microphone that stays is the one the settings describe.
  await connected(olivia);
  const fetched = await olivia.evaluate(async () => {
    const { voice, settings } = window.__schatter;
    const real = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
    const calls = [];
    navigator.mediaDevices.getUserMedia = async (constraints) => {
      const call = { noise: constraints.audio.noiseSuppression, track: null };
      // The first fetch comes back late, the second at once.
      if (calls.push(call) === 1) await new Promise((r) => setTimeout(r, 600));
      const stream = await real(constraints);
      call.track = stream.getAudioTracks()[0];
      return stream;
    };
    const was = settings.data.noiseSuppression;
    try {
      settings.data.noiseSuppression = !was;
      const first = voice.refreshInput();
      settings.data.noiseSuppression = was;
      await Promise.all([first, voice.refreshInput()]);
    } finally {
      navigator.mediaDevices.getUserMedia = real;
    }
    return { wanted: was, calls: calls.map((c) => ({ noise: c.noise, live: c.track?.readyState === 'live' })) };
  });
  const kept = fetched.calls.filter((c) => c.live);
  if (fetched.calls.length !== 2 || kept.length !== 1 || kept[0].noise !== fetched.wanted) {
    throw new Error(`two quick changes of a microphone setting left the microphone like this: ${JSON.stringify(fetched)}`);
  }
  // And that microphone runs: its level keeps moving.
  const levels = new Set();
  for (let i = 0; i < 10; i++) {
    levels.add(await olivia.evaluate(() => window.__schatter.voice.micLevel));
    await olivia.waitForTimeout(60);
  }
  if (levels.size < 2) throw new Error(`after the changes the microphone's level stands still: ${[...levels]}`);
  step('two quick changes of a microphone setting leave the microphone as the settings say');

  // The file sent for a minute: swept within ten seconds after it.
  await gus.waitForTimeout(Math.max(0, minute.at + 72_000 - Date.now()));
  const left = await gus.evaluate((url) => fetch(url, { cache: 'no-store' }).then((r) => r.status), minute.url);
  if (left !== 404) throw new Error(`a file whose time is over is still handed out: ${left}`);
  step('a file sent for a minute is gone from the server after it');

  // Leaving voice while a sound is still being fetched: nothing stays marked as playing, here
  // or in the next call.
  await connected(olivia);
  const leftLoading = await olivia.evaluate(async (bytes) => {
    const { voice } = window.__schatter;
    void voice.playSound('mine:slow', () => new Promise((r) => setTimeout(() => r(new Uint8Array(bytes).buffer), 400)));
    const loading = voice.playing;
    voice.leave();
    await new Promise((r) => setTimeout(r, 800));
    return { loading, later: voice.playing };
  }, [...tone('Slow.wav', 1).buffer]);
  if (leftLoading.loading !== 'mine:slow') throw new Error(`the sound did not start to load: ${JSON.stringify(leftLoading)}`);
  if (leftLoading.later !== null) throw new Error(`voice was left while a sound loaded, and it still counts as playing: ${JSON.stringify(leftLoading)}`);
  await olivia.getByTestId('channel-Lounge').press('Enter');
  await connected(olivia);
  await olivia.getByTestId('open-soundboard').waitFor();
  if (await olivia.locator('[data-testid="open-soundboard"].sharing').count()) throw new Error('back in voice, the soundboard shows a sound as playing');
  step('leaving voice while a sound loads leaves nothing marked as playing');

  {
    // A browser without AudioWorklet cannot run the voice gate: "When I speak" then does what
    // "Always" does. The settings say so where the two sliders would be, before the microphone
    // runs and while it does.
    const context = await browser.newContext({ colorScheme });
    await context.addInitScript(() => delete window.AudioWorkletNode);
    await askForHandle(context);
    await wearTheme(context);
    const nell = await context.newPage();
    nell.on('pageerror', (e) => {
      throw new Error(`[Nell] page error: ${e.message}`);
    });
    await nell.goto(inviteLink);
    await nell.getByTestId('name-input').fill('Nell');
    await nell.getByTestId('name-submit').click();
    await nell.getByTestId('composer').waitFor();
    await nell.getByTestId('open-settings').click();
    await nell.getByTestId('settings-tab-voice').click();
    const noSliders = async (when) => {
      await nell.getByTestId('no-gate').waitFor();
      const sliders = await nell.locator('[data-testid="gate-threshold"], [data-testid="gate-hold"]').count();
      if (sliders) throw new Error(`no voice gate, and ${when} the settings show ${sliders} sliders for it`);
    };
    await noSliders('before the microphone runs');
    await nell.getByTestId('mic-test').click();
    await nell.waitForFunction(() => window.__schatter.voice.testing);
    await noSliders('while the microphone runs');
    // The other two ways of being heard need no gate and say nothing of it.
    await nell.getByTestId('mode-open').click();
    await nell.getByTestId('no-gate').waitFor({ state: 'detached' });
    await nell.getByTestId('mode-vad').click();
    await nell.getByTestId('no-gate').waitFor();
    await shot(nell, 'settings-no-gate');
    await nell.keyboard.press('Escape');
    step('a browser without AudioWorklet says that the microphone stays open, in place of the sliders');

    // Voice waits for a server connection that broke for as long as that connection keeps
    // trying. One that gives up (here: the server is not the one this browser remembers) ends
    // the wait. The socket is closed from inside the page; there is no other way to drop it.
    await nell.getByTestId('channel-Lounge').press('Enter');
    await connected(nell);
    await nell.evaluate(() => {
      const conn = window.__schatter.voice.conn;
      const pins = JSON.parse(localStorage.getItem('schatter.pins'));
      pins[conn.base] = 'f'.repeat(64);
      localStorage.setItem('schatter.pins', JSON.stringify(pins));
      conn.ws.close();
    });
    await nell.locator('[data-testid="voice-panel"][data-status="reconnecting"]').waitFor();
    await nell.getByTestId('voice-panel').waitFor({ state: 'detached' });
    await nell.getByText('Voice ended: Still Water is no longer connected.').waitFor();
    step('voice stops waiting for a server connection that has given up');
    await context.close();
  }

  console.log(`\nAll ${steps.length} steps passed.`);
} catch (error) {
  console.error(`\nFAILED after "${steps.at(-1) ?? 'start'}":\n${error.stack ?? error}`);
  console.error(`\n--- server log ---\n${server.log}`);
  process.exitCode = 1;
} finally {
  await browser?.close();
  await typist?.close();
  server.stop();
  rmSync(soundDir, { recursive: true, force: true });
}
