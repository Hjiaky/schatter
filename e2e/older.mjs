// The client against a server that lists fewer features: a real server, real browsers.
//
// One client talks to servers of many versions and offers only what a server lists in
// `features`. Everything newer in the client sits behind a look at that list, and
// e2e/smoke.mjs only ever takes the side where the server has it all. This takes the other
// side: no control for what is not listed, no request for it, and what is left still works.
//
//   node e2e/older.mjs
//
// Needs what e2e/smoke.mjs needs. The server is the one of this tree, started with
// `--only-features`: it then lists fewer features and is otherwise the same server, which
// still answers what it did not list. So no refusal tells this test that a page asked for too
// much. It reads what the pages send instead, and fails on a frame that a server without the
// feature would not know. A page error ends the run wherever it happens.
//
// Two servers, for the one thing this server cannot stand in for. Servers from before signed
// actions (`act`) took unsigned frames for an invite, a channel, a name, a role; this one
// refuses those whatever it lists. First a server that lists `act` and nothing else, the
// oldest that a server built from this tree can pass for: claim, invite, join, write, read,
// talk and share a screen. Then one that lists nothing: there the client asks the old way,
// and all that can be shown is that it does, and that it shows the refusal it gets here.

import { rmSync } from 'node:fs';
import { sentence } from '../client/scripts/sounds.mjs';
import { chromium, connected, enter, hears, loudness, messageRow, microphone, say, soundDir, startServer, step, steps, waitFor } from './common.mjs';

const speaking = microphone('speech.wav', sentence(-26, 1, 0.2).samples);

// What a client may send a server that lists nothing: the requests no feature stands for
// (logging in, text with its history, a name, voice, a shared screen), and the unsigned frames
// that changed a server before `act`.
const FIRST = ['hello', 'auth', 'history', 'send', 'set_name', 'voice_join', 'voice_sdp', 'voice_leave', 'voice_state', 'screen_start', 'screen_stop', 'screen_watch'];
const UNSIGNED = ['invite_create', 'channel_create', 'channel_delete', 'server_rename', 'set_role'];
// What a signed action may state where `act` is all that is listed: what those frames did, and leaving.
const FIRST_ACTIONS = ['invite_create', 'channel_create', 'channel_delete', 'server_update', 'role', 'leave'];

let browser;
let server;
// Whoever has just joined is a guest, and guests sit folded at the end of the member list.
const person = async (name, url) => {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  await context.addInitScript(() => {
    if (localStorage.getItem('schatter.guestsOpen') === null) localStorage.setItem('schatter.guestsOpen', '1');
  });
  return enter(context, name, url);
};
const userId = (page) => page.evaluate(() => window.__schatter.identity.pub);
const sentBy = (page) => page.sent.map((frame) => JSON.parse(frame));
const sentOf = (page, t) => sentBy(page).filter((frame) => frame.t === t);

// A server that lists `features` and nothing else, and the link that claims it.
// Whoever joined with an invite is a guest, and guests sit folded at the
// bottom of the member list (Members.svelte) until it is opened; it stays
// open for the page from then on.
async function openGuests(page) {
  // A server that lists no `regular` role has no guests to fold away (the client draws the fold
  // only where the server has that role): then there is nothing to open.
  const fold = page.getByTestId('members-guests');
  const there = await fold.waitFor({ timeout: 3000 }).then(() => true, () => false);
  if (there && (await fold.getAttribute('aria-expanded')) !== 'true') await fold.click();
}

async function serverListing(features, ...args) {
  server = startServer(['--name', 'Old Harbour', '--only-features', features.join(',') || 'none', ...args]);
  const claimLink = await waitFor('the claim link', () => server.log.match(/https?:\/\/\S+#claim=\S+/)?.[0]);
  const info = await (await fetch(`http://127.0.0.1:${server.port}/api/info`)).json();
  if (JSON.stringify(info.features) !== JSON.stringify(features)) {
    throw new Error(`the server was to list ${JSON.stringify(features)} and lists ${JSON.stringify(info.features)}`);
  }
  return claimLink;
}

// Which of these the page has, by test id: a name, or a pattern for a family of them.
async function offered(page, ids) {
  const found = [];
  for (const id of ids) if ((await page.getByTestId(id).count()) > 0) found.push(String(id));
  return found;
}
// `there` shows that the page is where the controls would be; `gone` must not be on it.
async function offersOnly(page, where, there, gone) {
  await page.getByTestId(there[0]).first().waitFor();
  const has = await offered(page, there);
  if (has.length !== there.length) throw new Error(`${where}: no ${there.filter((id) => !has.includes(String(id)))}, so this is not the place to look`);
  const extra = await offered(page, gone);
  if (extra.length > 0) throw new Error(`${where}: offered though the server does not list it: ${extra.join(', ')}`);
}

// Every frame of a kind the server would know, nothing in a message that needs `msg2`, and
// no action that came later.
function keptTo(name, page, known) {
  for (const frame of sentBy(page)) {
    if (!known.includes(frame.t)) throw new Error(`${name} sent "${frame.t}", which this server did not list: ${JSON.stringify(frame).slice(0, 200)}`);
    if ('layer' in frame || 'layers' in frame) throw new Error(`${name} spoke of sizes to a server that knows none: ${JSON.stringify(frame)}`);
    if ('call' in frame) throw new Error(`${name} named a call to a server that knows no names: ${JSON.stringify(frame).slice(0, 200)}`);
    if (frame.t === 'send' && 'meta' in frame) throw new Error(`${name} sent a message with meta: ${frame.meta}`);
    if (frame.t === 'act' && !FIRST_ACTIONS.includes(JSON.parse(frame.act).k)) throw new Error(`${name} stated an action this server did not list: ${frame.act}`);
  }
}

async function verified(page, count) {
  await waitFor('verified signatures', async () => {
    const states = await page.locator('[data-testid="message"]').evaluateAll((rows) => rows.map((r) => r.dataset.verified));
    return states.length === count && states.every((s) => s === 'true');
  });
}

try {
  browser = await chromium.launch({ args: speaking });

  {
    const claimLink = await serverListing(['act']);
    const olivia = await person('Olivia', claimLink);
    const told = await olivia.evaluate(() => window.__schatter.active.info.features);
    if (told.join() !== 'act') throw new Error(`the page was told the server has ${told}`);
    step('first visitor claims a server that lists `act` and no other feature');

    await olivia.getByTestId('server-menu').click();
    await olivia.getByTestId('menu-invite').click();
    await olivia.getByTestId('invite-create').click();
    const inviteLink = await waitFor('an invite link', async () => {
      const value = await olivia.getByTestId('invite-link').inputValue();
      return value.includes('#invite=') ? value : null;
    });
    await olivia.keyboard.press('Escape');
    const gus = await person('Gus', inviteLink);
    const [oliviaId, gusId] = [await userId(olivia), await userId(gus)];
    step('the owner makes an invite link and a guest joins through it');

    // A name after @ is text and nothing more: no list to pick from, nobody pinged.
    await say(olivia, 'Morning. The water is calm today.');
    await messageRow(gus, 'The water is calm today').waitFor();
    await gus.getByTestId('composer').pressSequentially('Then let us not disturb it, @Oli');
    await gus.waitForTimeout(300);
    if ((await gus.getByTestId('mention-list').count()) > 0) throw new Error('names are offered after @ though the server does not list mentions');
    await gus.getByTestId('composer').press('Enter');
    const answer = messageRow(olivia, 'let us not disturb it, @Oli');
    await answer.waitFor();
    for (const page of [olivia, gus]) await verified(page, 2);
    if ((await answer.locator('.at').count()) > 0 || (await answer.getAttribute('class')).includes('ping')) {
      throw new Error('a name after @ was taken for a mention');
    }
    step('messages arrive on both sides with verified signatures; a name after @ stays text');

    // What was read is kept in the browser where the server does not keep it. A channel Gus
    // has looked at and left shows what came since as unread, and still does after a reload.
    await olivia.getByTestId('server-menu').click();
    await olivia.getByTestId('menu-new-text').click();
    await olivia.getByTestId('channel-name-input').fill('harbour');
    await olivia.getByTestId('channel-create-submit').click();
    await gus.getByTestId('channel-harbour').click();
    await gus.getByTestId('channel-title').filter({ hasText: 'harbour' }).waitFor();
    await gus.getByTestId('channel-general').click();
    await olivia.getByTestId('channel-harbour').click();
    await say(olivia, 'Low tide at six.');
    const unread = gus.locator('.row.unread [data-testid="channel-harbour"]');
    await unread.waitFor();
    await gus.reload();
    await gus.getByTestId('composer').waitFor();
    await unread.waitFor();
    await gus.getByTestId('channel-harbour').click();
    await messageRow(gus, 'Low tide at six.').waitFor();
    await unread.waitFor({ state: 'detached' });
    await gus.getByTestId('channel-general').click();
    await gus.reload();
    await messageRow(gus, 'The water is calm today').waitFor();
    await gus.getByTestId('channel-harbour').waitFor();
    if ((await unread.count()) > 0) throw new Error('what was read in the browser is unread again after a reload');
    if (sentOf(gus, 'read').length > 0) throw new Error('the server was told what was read though it does not list that');
    for (const page of [olivia, gus]) await page.getByTestId('channel-general').click();
    await messageRow(gus, 'The water is calm today').waitFor();
    step('what was read is kept in the browser, over a reload too, and the server is not told');

    for (const [name, page] of [['Olivia', olivia], ['Gus', gus]]) {
      await offersOnly(page, `the messages of ${name}`, ['message', 'composer'], [/^message-/, 'reaction', 'attach', 'attach-file', 'eph-toggle', 'open-collection']);
    }
    // The arrow key that takes one's last message into the composer to change it does nothing.
    await gus.getByTestId('composer').press('ArrowUp');
    if ((await gus.getByTestId('composer').inputValue()) !== '') throw new Error('a message was taken up to be edited though the server does not list edits');
    step('a message offers no reply, reaction, edit or deletion, and the composer no file');

    await olivia.getByTestId('server-menu').click();
    await offersOnly(olivia, 'the menu of the owner', ['menu-invite', 'menu-new-text', 'menu-rename'], ['menu-groups', 'menu-notifications', 'menu-moderation', 'open-files']);
    await olivia.getByTestId('menu-rename').click();
    await offersOnly(olivia, 'the settings of the server', ['server-name'], ['icon-file', /^sound-/, 'tables-switch', 'cases-settings']);
    await olivia.keyboard.press('Escape');
    await gus.getByTestId('server-menu').click();
    await offersOnly(gus, 'the menu of a member', ['menu-leave'], ['menu-notifications', 'menu-moderation', 'open-files']);
    await gus.keyboard.press('Escape');
    await openGuests(olivia);
    await olivia.getByTestId(`member-${gusId}`).click();
    await offersOnly(olivia, 'the card of a member', ['person-card', 'member-menu'], [/^presence/, 'member-message', 'member-poke', 'voice-volume']);
    await olivia.keyboard.press('Escape');
    await olivia.getByTestId(`member-${gusId}`).click({ button: 'right' });
    await offersOnly(olivia, 'the menu of a member', ['make-admin', 'member-copy-id'], [/^presence/, 'member-message', 'member-block', /^member-group-/, /^mod-/, 'make-mod', 'make-bot']);
    await olivia.keyboard.press('Escape');
    for (const [name, page] of [['Olivia', olivia], ['Gus', gus]]) {
      await offersOnly(page, `the lists of ${name}`, ['channel-general', 'channel-Lounge'], [/^open-files/, /^dm-/, /^dms-/, /^archive-/]);
    }
    for (const name of ['general', 'Lounge']) {
      await olivia.getByTestId(`channel-${name}`).click({ button: 'right' });
      await offersOnly(olivia, `the menu of ${name}`, ['cm-copy-name', 'cm-delete'], ['cm-chat', 'cm-files', 'cm-settings']);
      await olivia.keyboard.press('Escape');
    }
    step('nothing is offered for access lists, groups, direct messages, presence, moderation, files, notifications or pictures and sounds of the server');

    // A picture is chosen for the identity, in the browser. It goes to the servers that take
    // pictures, and this one does not.
    await gus.getByTestId('open-settings').click();
    await gus.getByTestId('avatar-file').setInputFiles({
      name: 'dot.png',
      mimeType: 'image/png',
      buffer: Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==', 'base64'),
    });
    await gus.getByTestId('avatar-remove').waitFor();
    await gus.keyboard.press('Escape');
    // A message there and back: whatever the page sends on choosing has been sent by then.
    await say(gus, 'Same face as ever.');
    await messageRow(olivia, 'Same face as ever.').waitFor();
    if (sentOf(gus, 'set_avatar').length > 0) throw new Error('a picture was sent to a server that does not list pictures');
    if ((await olivia.locator(`[data-testid="member-${gusId}"] img`).count()) > 0) throw new Error('a picture is shown on a server that does not list pictures');
    step('a picture chosen in the settings stays in the browser');

    await olivia.getByTestId('channel-Lounge').dblclick();
    await connected(olivia);
    await gus.getByTestId('channel-Lounge').dblclick();
    await connected(gus);
    await hears(olivia, gusId);
    await hears(gus, oliviaId);
    // And by the browsers' own count of what they receive.
    await waitFor('sound to arrive both ways', async () => (await loudness(olivia, gusId)) > 0.05 && (await loudness(gus, oliviaId)) > 0.05);
    await offersOnly(gus, 'the voice panel', ['voice-mute', 'voice-deafen', 'screen-share', 'voice-leave'], [/soundboard/, /^sound-/, /^camera/]);
    step('two people in a voice channel hear each other, and are offered no soundboard');

    // Without `codecs` the client leaves the order of the video codecs to the browser.
    // Without `screen_title` a share has no title: the desktop app (a stand-in for its bridge
    // here) is still asked what the picked window is called, so that it forgets the name, and
    // none of it is sent.
    await olivia.evaluate(() => {
      window.__windowTitle = 'Kontoauszug – Firefox';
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
    });
    await olivia.getByTestId('screen-share').click();
    await olivia.getByTestId('screen-share-detail').click();
    await gus.getByTestId(`screen-watch-${oliviaId}`).click();
    const size = await waitFor('the shared screen to play', () =>
      gus.evaluate((testId) => {
        const video = document.querySelector(`[data-testid="${testId}"] video`);
        return video && video.videoWidth > 0 && video.currentTime > 0.5 ? `${video.videoWidth}x${video.videoHeight}` : null;
      }, `screen-tile-${oliviaId}`),
    );
    await olivia.getByTestId('share-preview').waitFor();
    const untitled = await olivia.evaluate(() => {
      const voice = window.__schatter.voice;
      voice.setShareTitle('Factorio');
      const left = window.__windowTitle;
      delete window.schatterDesktop;
      return { left, mine: voice.shareTitle, field: !!document.querySelector('[data-testid="share-title"]') };
    });
    const started = sentOf(olivia, 'screen_start');
    if (untitled.left !== null || untitled.mine !== '' || untitled.field || started.length !== 1 || 'title' in started[0] || sentOf(olivia, 'screen_title').length)
      throw new Error(`a share on a server without titles: ${JSON.stringify(untitled)}, started as ${JSON.stringify(started)}`);
    await olivia.getByTestId('screen-share').click();
    await gus.getByTestId(`screen-tile-${oliviaId}`).waitFor({ state: 'detached' });
    await gus.getByTestId('voice-mute').click();
    await gus.getByTestId('voice-leave').click();
    await olivia.getByTestId(`voice-user-${gusId}`).waitFor({ state: 'detached' });
    step(`a shared screen plays for the person who clicked watch (${size}), with no title asked of this server`);

    for (const [name, page] of [['Olivia', olivia], ['Gus', gus]]) keptTo(name, page, [...FIRST, 'act']);
    const stated = sentOf(olivia, 'act').map((frame) => JSON.parse(frame.act).k);
    if (stated.join() !== 'invite_create,channel_create') throw new Error(`the owner stated ${stated}`);
    step('the pages asked the server for nothing it did not list');

    for (const page of [olivia, gus]) await page.context().close();
    server.stop();
  }

  {
    // Open to everyone: nobody can be invited to a server that takes neither kind of request.
    const claimLink = await serverListing([], '--open');
    const olivia = await person('Olivia', claimLink);
    const gus = await person('Gus', `http://127.0.0.1:${server.port}/`);
    const gusId = await userId(gus);
    await say(olivia, 'Anyone here?');
    await messageRow(gus, 'Anyone here?').waitFor();
    await say(gus, 'Only me.');
    await messageRow(olivia, 'Only me.').waitFor();
    for (const page of [olivia, gus]) await verified(page, 2);
    step('on a server that lists no feature at all the first visitor claims it, a guest walks in and their messages arrive verified');

    const asked = (t) => waitFor(`the unsigned "${t}"`, () => sentOf(olivia, t).length === 1);
    await olivia.getByTestId('server-menu').click();
    await offersOnly(olivia, 'the menu of the owner', ['menu-invite', 'menu-new-text', 'menu-rename'], ['menu-groups', 'menu-notifications', 'menu-moderation', 'open-files']);
    await olivia.getByTestId('menu-invite').click();
    await olivia.getByTestId('invite-create').click();
    await asked('invite_create');
    await olivia.keyboard.press('Escape');
    await olivia.getByTestId('server-menu').click();
    await olivia.getByTestId('menu-new-text').click();
    await olivia.getByTestId('channel-name-input').fill('harbour');
    await olivia.getByTestId('channel-create-submit').click();
    await asked('channel_create');
    await olivia.getByTestId('server-menu').click();
    await olivia.getByTestId('menu-rename').click();
    await olivia.getByTestId('server-name').fill('Older Harbour');
    await olivia.getByTestId('server-name-save').click();
    await asked('server_rename');
    await openGuests(olivia);
    await olivia.getByTestId(`member-${gusId}`).click({ button: 'right' });
    await olivia.getByTestId('make-admin').click();
    await asked('set_role');
    // This server takes none of the four, and says so; the page passes that on.
    await olivia.getByText('only as a signed action').waitFor();
    if ((await gus.getByTestId('channel-harbour').count()) > 0) throw new Error('an unsigned request made a channel');
    // Leaving is a signed action and nothing else, so it is not offered here.
    await gus.getByTestId('server-menu').click();
    await gus.locator('.server-menu[role="menu"]').waitFor();
    if ((await gus.getByTestId('menu-leave').count()) > 0) throw new Error('leaving is offered on a server that takes no signed actions');
    await gus.keyboard.press('Escape');
    step('an invite, a channel, the name and a role are asked for unsigned, as servers before signed actions took them, and the refusal of this one is shown');

    for (const [name, page] of [['Olivia', olivia], ['Gus', gus]]) keptTo(name, page, [...FIRST, ...UNSIGNED]);
    step('there too the pages asked for nothing the server did not list');
  }

  {
    // fix-10 (R16-14): each feature left out of an otherwise full list, one server after the
    // other, for what an owner is shown without going far: a message of their own, the composer,
    // the lists, the server's menu and settings, their own settings. What a feature stands for is
    // not offered where it is not listed, and was offered where everything is (the first round),
    // so that no line here looks for a control that is never there.
    const full = startServer(['--name', 'Full Harbour']);
    await waitFor('the server', () => full.log.match(/#claim=/));
    const all = (await (await fetch(`http://127.0.0.1:${full.port}/api/info`)).json()).features;
    full.stop();
    // What each feature brings, by test id (a pattern for a family), and the frames that are its own.
    const SHOWS = {
      msg2: [/^message-reply$/, /^attach$/],
      mod: [/^menu-moderation$/, /^message-delete$/],
      edit: [/^message-edit$/],
      reply: [/^message-reply$/],
      react: [/^message-react$/],
      read: [/^menu-notifications$/],
      mention: [/^mention-list$/],
      acl: [/^menu-groups$/, /^cm-settings$/],
      dm: [/^dm-new$/],
      avatar: [/^icon-file$/],
      sound: [/^sound-slots-/],
      files: [/^attach$/, /^open-files$/, /^files-all$/, /^cm-files$/],
      files_all: [/^files-all$/],
      files_ttl: [/^files-keep$/],
      eph: [/^eph-toggle$/],
      table_switch: [/^tables-switch$/],
      voice_text: [/^cm-chat$/],
      card: [/^card-picture$/],
      cases_switch: [/^open-collection$/, /^cases-settings$/],
      case_craft: [/^fuse-start$/],
    };
    const FRAMES = {
      act: ['act'],
      mod: ['delete'],
      edit: ['edit'],
      react: ['react', 'reactions_get'],
      read: ['read', 'notify_set'],
      acl: ['acl_get'],
      dm: ['dm_open', 'block', 'dm_policy', 'dm_archive'],
      presence: ['presence_get', 'active'],
      avatar: ['set_avatar', 'set_icon'],
      sound: ['sound_add', 'sound_update', 'sound_delete', 'sound_slots'],
      files: ['files_list', 'file_begin'],
      eph: ['eph'],
      poke: ['poke'],
      table: ['table_join', 'table_send'],
      card: ['set_card'],
      cases: ['case_open', 'case_wear', 'case_drop'],
      case_craft: ['case_craft'],
      screen_title: ['screen_title'],
      camera: ['camera_start', 'camera_stop', 'camera_snap', 'watch'],
      // What a page shows of it is in e2e/sealed.mjs, which takes a server from before it to one with it and back.
      dm_enc: ['dm_key'],
    };
    // Every test id on the page that one of the patterns picks.
    const shown = (page) =>
      page.evaluate(
        (sources) => {
          const res = sources.map((s) => new RegExp(s));
          return [...document.querySelectorAll('[data-testid]')].map((e) => e.dataset.testid).filter((id) => res.some((r) => r.test(id)));
        },
        [...new Set(Object.values(SHOWS).flat().map((r) => r.source))],
      );
    async function look(page) {
      const seen = new Set();
      const add = async () => (await shown(page)).forEach((id) => seen.add(id));
      await say(page, 'A word of my own.');
      const row = messageRow(page, 'A word of my own.');
      await row.waitFor();
      await row.hover();
      await add();
      await page.getByTestId('composer').pressSequentially('@e');
      await page.waitForTimeout(300);
      await add();
      await page.getByTestId('composer').fill('');
      // A file that waits to be sent, where one can be attached, and what is asked of it.
      if (await page.getByTestId('attach-file').count()) {
        await page.getByTestId('attach-file').setInputFiles({ name: 'waits.txt', mimeType: 'text/plain', buffer: Buffer.from('waits\n') });
        await page.getByTestId('chip').waitFor();
        await add();
        await page.getByTestId('chip-remove').click();
      }
      await page.getByTestId('server-menu').click();
      await add();
      await page.getByTestId('menu-rename').click();
      await page.getByTestId('server-name').waitFor();
      await add();
      await page.keyboard.press('Escape');
      // What is done with a text and a voice channel.
      for (const name of ['general', 'Lounge']) {
        await page.getByTestId(`channel-${name}`).click({ button: 'right' });
        await page.getByTestId('channel-menu').waitFor();
        await add();
        await page.keyboard.press('Escape');
      }
      // The file browser, where there is one: closed again, and what it offered noted.
      await page.getByTestId('server-menu').click();
      if (await page.getByTestId('open-files').count()) {
        await page.getByTestId('open-files').click();
        await page.getByTestId('files-tree').waitFor();
        await add();
      }
      await page.keyboard.press('Escape');
      // The collection, where there is one.
      if (await page.getByTestId('open-collection').count()) {
        await page.getByTestId('open-collection').click();
        await page.getByTestId('collection').waitFor();
        await add();
        await page.keyboard.press('Escape');
      }
      await page.getByTestId('open-settings').click();
      await page.getByTestId('settings-tab-profile').click().catch(() => {});
      await page.waitForTimeout(200);
      await add();
      await page.keyboard.press('Escape');
      // Direct messages have a view of their own; it is looked at last.
      await page.getByTestId('rail-dms').click();
      await page.getByTestId('dms-title').waitFor();
      await add();
      return seen;
    }
    const picked = (seen, patterns) => [...seen].filter((id) => patterns.some((r) => r.test(id)));

    server.stop();
    for (const left of [null, ...all]) {
      const listed = all.filter((f) => f !== left);
      const claimLink = await serverListing(listed);
      const olivia = await person('Olivia', claimLink);
      const seen = await look(olivia);
      if (left === null) {
        if (sentOf(olivia, 'dm_key').length !== 1) throw new Error('a page did not say once that it can open sealed messages');
        for (const [feature, patterns] of Object.entries(SHOWS)) {
          for (const r of patterns) if (picked(seen, [r]).length === 0) throw new Error(`with every feature listed, nothing for ${feature} matches ${r}`);
        }
      } else {
        // What is left out, and what needs it (reply, mention and files travel in `msg2`; without the collection nothing in it is offered).
        const needs = left === 'msg2' ? ['msg2', 'reply', 'mention', 'files'] : left === 'cases_switch' ? ['cases_switch', 'case_craft'] : [left];
        const extra = picked(seen, needs.flatMap((f) => SHOWS[f] ?? []));
        if (extra.length) throw new Error(`without ${left}: offered ${extra.join(', ')}`);
        const own = needs.flatMap((f) => FRAMES[f] ?? []);
        const sent = sentBy(olivia).filter((frame) => own.includes(frame.t) || (left === 'msg2' && frame.t === 'send' && 'meta' in frame));
        if (left === 'files_all' && sentBy(olivia).some((frame) => frame.t === 'files_list' && frame.channel === '')) {
          throw new Error('without files_all: asked for the files of all channels');
        }
        if (sent.length) throw new Error(`without ${left}: sent ${sent.map((f) => f.t).join(', ')}`);
      }
      await olivia.context().close();
      server.stop();
    }
    step(`each of ${all.length} features left out of a full list in turn: none of its controls or frames, which a full list shows`);
  }

  console.log(`\nAll ${steps.length} steps passed.`);
} catch (error) {
  console.error(`\nFAILED after "${steps.at(-1) ?? 'start'}":\n${error.stack ?? error}`);
  console.error(`\n--- server log ---\n${server?.log}`);
  process.exitCode = 1;
} finally {
  await browser?.close();
  server?.stop();
  rmSync(soundDir, { recursive: true, force: true });
  // Everything is closed; the rounds of servers started one after another (fix-10's loop) leave
  // a handle behind that would keep this process from ending, so it ends here.
  process.exit(process.exitCode ?? 0);
}
