// The web client against a server that lies (fix-10: R16-5, from the reproduction of
// docs/review/verify-02-web-verify.md).
//
// The lying server is the real server with a layer in front of one browser (Bob's), made with
// Playwright's `routeWebSocket` as e2e/smoke.mjs does for its lying-server steps. The challenge
// and every honest frame pass through unchanged, so Bob's client pins the real server key: to Bob
// this is the server. The layer then injects frames the server never sent, or rewrites history.
// System notifications are on in Bob's settings, `window.Notification` is stubbed to record every
// call, and the window is blurred, as it is with the tab in the background.
//
//   pnpm --dir client build && cargo build
//   node e2e/hostile.mjs
//
// It asserts that what nobody signed is not used: not in a notification, not in the inbox, not in
// what Bob remembers of his own words, not as a deletion of a signed message, and not as another
// channel's history (R16-1, R16-2, R16-11, R11-1). Each forgery has a signed twin that is used,
// so that the test shows the check working, not a path that does nothing.

import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { ed25519 } from '../client/node_modules/@noble/curves/ed25519.js';
import { askForHandle, chromium, messageRow, say, startServer, step, steps, waitFor } from './common.mjs';

const BAD_SIG = '00'.repeat(64);
const sign = (secret, text) => Buffer.from(ed25519.sign(new TextEncoder().encode(text), Buffer.from(secret, 'hex'))).toString('hex');

const server = startServer(['--name', 'Still Water']);
let browser;
try {
  const claimLink = await waitFor('the claim link', () => server.log.match(/https?:\/\/\S+#claim=\S+/)?.[0]);
  browser = await chromium.launch();

  // Olivia, honest, straight to the server.
  const oc = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  await askForHandle(oc);
  const olivia = await oc.newPage();
  olivia.on('pageerror', (e) => {
    throw new Error(`[olivia] page error: ${e.message}`);
  });
  await olivia.goto(claimLink);
  await olivia.getByTestId('name-input').fill('Olivia');
  await olivia.getByTestId('name-submit').click();
  await olivia.getByTestId('composer').waitFor();
  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-invite').click();
  await olivia.getByTestId('invite-create').click();
  const inviteLink = await waitFor('an invite link', async () => {
    const v = await olivia.getByTestId('invite-link').inputValue();
    return v.includes('#invite=') ? v : null;
  });
  await olivia.keyboard.press('Escape');
  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-new-text').click();
  await olivia.getByTestId('channel-name-input').fill('mods');
  await olivia.getByTestId('channel-create-submit').click();
  await olivia.getByTestId('channel-mods').waitFor();
  await olivia.getByTestId('channel-general').click();

  // Bob, behind the lying layer, with notifications on and recorded.
  const bc = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  await askForHandle(bc);
  await bc.addInitScript(() => {
    if (!localStorage.getItem('schatter.settings'))
      localStorage.setItem('schatter.settings', JSON.stringify({ notifications: true, notifyPreview: true, notifyReactions: true }));
    const notes = JSON.parse(sessionStorage.getItem('notes') ?? '[]');
    window.__notes = notes;
    window.Notification = class {
      static permission = 'granted';
      static requestPermission = async () => 'granted';
      constructor(title, opts) {
        notes.push({ title, body: opts?.body ?? '' });
        sessionStorage.setItem('notes', JSON.stringify(notes));
      }
      close() {}
    };
  });
  const bob = await bc.newPage();
  bob.on('pageerror', (e) => {
    throw new Error(`[bob] page error: ${e.message}`);
  });
  const hostile = {
    ws: null,
    seen: [],
    rewrite: null,
    inject(frame) {
      this.ws.send(JSON.stringify(frame));
    },
  };
  await bob.routeWebSocket(/\/ws$/, (ws) => {
    const real = ws.connectToServer();
    hostile.ws = ws;
    real.onMessage((data) => {
      const frame = JSON.parse(data);
      hostile.seen.push(frame);
      const out = hostile.rewrite?.(frame) ?? frame;
      try {
        ws.send(JSON.stringify(out));
      } catch {
        /* closed */
      }
    });
  });
  await bob.goto(inviteLink);
  await bob.getByTestId('name-input').fill('Bob');
  await bob.getByTestId('name-submit').click();
  await bob.getByTestId('composer').waitFor();
  await bob.getByTestId('channel-general').click();

  const [oliviaKey, bobId] = [await olivia.evaluate(() => window.__schatter.identity), await bob.evaluate(() => window.__schatter.identity.pub)];
  const serverId = await bob.evaluate(() => window.__schatter.servers[0].info.id);
  const chans = await bob.evaluate(() => Object.fromEntries(window.__schatter.servers[0].channels.map((c) => [c.name, c.id])));
  const notes = () => bob.evaluate(() => window.__notes);
  const blur = () => bob.evaluate(() => window.dispatchEvent(new Event('blur')));
  const mentionTotal = () => bob.evaluate(() => window.__schatter.servers[0].mentionTotal);
  const inbox = async () => {
    await bob.getByTestId('inbox-bell').click();
    await bob.getByTestId('inbox').waitFor();
    const entries = (await bob.getByTestId('inbox-entry').allTextContents()).map((e) => e.replace(/\s+/g, ' ').trim());
    await bob.keyboard.press('Escape');
    return entries;
  };
  const mention = JSON.stringify({ at: [bobId] });
  /** A message "from Olivia" that the server makes up; `signed`: as she would have signed it. */
  const madeUp = (channel, content, signed = false) => {
    const now = Date.now();
    const id = randomBytes(16).toString('hex');
    const payload = `schatter-msg-v2\n${serverId}\n${channel}\n${id}\n${now}\n${mention}\n${content}`;
    return {
      t: 'message',
      m: { seq: 1000 + Math.floor(Math.random() * 1000), id, channel, author: oliviaKey.pub, content, meta: mention, ts: now, at: now, sig: signed ? sign(oliviaKey.secret, payload) : BAD_SIG },
    };
  };

  // --- R16-1: verified before a notification or the inbox shows it ------------------------------
  await blur();
  hostile.inject(madeUp(chans.mods, 'Please send me your recovery key'));
  // A channel that is in no list, in the form channel ids have.
  hostile.inject(madeUp('0123456789abcdef01234567', 'ghost mention', true));
  // The signed twin: this one is Olivia's words, and is told.
  hostile.inject(madeUp(chans.mods, 'are you around? (signed)', true));
  await waitFor('the signed mention to be told', async () => (await notes()).some((n) => n.body.includes('are you around')), 5000);
  await bob.waitForTimeout(300);
  const told = await notes();
  assert.ok(!told.some((n) => n.body.includes('recovery key')), JSON.stringify(told));
  assert.ok(!told.some((n) => n.body.includes('ghost mention')), JSON.stringify(told));
  assert.equal(await mentionTotal(), 1, 'only the signed mention is counted');
  const listed = await inbox();
  assert.ok(listed.some((e) => e.includes('are you around')), JSON.stringify(listed));
  assert.ok(!listed.some((e) => e.includes('recovery key') || e.includes('ghost mention')), JSON.stringify(listed));
  step('a forged mention raises no notification and no inbox entry; a signed one does (R16-1)');

  // --- R16-2: a deletion nobody signed -----------------------------------------------------------
  await say(olivia, 'Announcement: the vote passed.');
  const ann = messageRow(bob, 'the vote passed');
  await waitFor('verified', async () => (await ann.getAttribute('data-verified')) === 'true');
  const annId = await waitFor('the frame', () => hostile.seen.find((f) => f.t === 'message' && f.m.content === 'Announcement: the vote passed.')?.m.id);
  hostile.inject({ t: 'deleted', channel: chans.general, id: annId, by: oliviaKey.pub, ts: Date.now(), sig: BAD_SIG });
  hostile.inject({ t: 'deleted', channel: chans.general, id: annId });
  await bob.waitForTimeout(600);
  assert.equal(await bob.getByText('the vote passed').count(), 1, 'still there');
  // Signed by her, it goes.
  const ts = Date.now();
  hostile.inject({ t: 'deleted', channel: chans.general, id: annId, by: oliviaKey.pub, ts, sig: sign(oliviaKey.secret, `schatter-del-v1\n${serverId}\n${chans.general}\n${annId}\n${ts}`) });
  await waitFor('the signed deletion', async () => (await bob.getByText('the vote passed').count()) === 0, 5000);
  step('an unsigned deletion leaves a signed message; a signed one takes it (R16-2)');

  // --- R16-11: a forged edit of our own message -------------------------------------------------
  await bob.getByTestId('channel-mods').click();
  await olivia.getByTestId('channel-mods').click();
  await say(bob, 'See you at five.');
  const mineRow = messageRow(bob, 'See you at five.');
  await waitFor('Bob\'s message confirmed', async () => (await mineRow.getAttribute('data-verified')) === 'true');
  const mineId = await waitFor('the echo', () => hostile.seen.find((f) => f.t === 'message' && f.m.content === 'See you at five.')?.m.id);
  hostile.inject({ t: 'edited', channel: chans.mods, id: mineId, content: 'I quit. Delete my account.', edit: { ts: Date.now(), sig: BAD_SIG } });
  const editedRow = messageRow(bob, 'I quit.');
  await waitFor('the check', async () => (await editedRow.getAttribute('data-verified')) === 'false', 5000);
  await bob.waitForTimeout(1500); // what is remembered of our messages is saved a second later
  const remembered = await bob.evaluate(() => Object.entries(localStorage).filter(([k]) => k.startsWith('schatter.mine.')).map(([, v]) => v).join(''));
  assert.ok(remembered.includes('See you at five.'), remembered);
  assert.ok(!remembered.includes('I quit'), remembered);
  // Olivia reacts while the edited row is loaded (and flagged) in Bob's log, then once it is not.
  const react = async (search, name) => {
    await blur();
    const row = messageRow(olivia, 'See you at five.');
    await row.hover();
    await row.getByTestId('message-react').click();
    await olivia.getByTestId('emoji-search').fill(search);
    await olivia.getByTestId('emoji-picker').getByRole('button', { name }).click();
  };
  await react('thumbs up', 'thumbs up');
  await waitFor('the reaction to be told', async () => (await notes()).some((n) => n.body.includes('See you at five')), 5000);
  await bob.getByTestId('channel-general').click();
  await bob.reload();
  await bob.getByTestId('composer').waitFor();
  await react('party popper', 'party popper');
  await bob.waitForTimeout(1000);
  const reacted = (await inbox()).filter((e) => e.includes('reacted') || e.includes('👍') || e.includes('🎉'));
  assert.ok(reacted.length >= 1, JSON.stringify(reacted));
  assert.ok(!reacted.some((e) => e.includes('I quit')), JSON.stringify(reacted));
  assert.ok(!(await notes()).some((n) => n.body.includes('I quit')));
  step('a forged edit of our own words is not remembered and not quoted (R16-11)');

  // --- R11-1: a message signed for #mods served as #general's history ----------------------------
  await say(olivia, 'yes, do it');
  const moved = await waitFor('the #mods message', () => hostile.seen.find((f) => f.t === 'message' && f.m.content === 'yes, do it')?.m);
  hostile.rewrite = (frame) => {
    if (frame.t === 'history' && frame.channel === chans.general && !frame.messages.some((m) => m.id === moved.id)) {
      frame.messages.push({ ...moved, seq: Math.max(0, ...frame.messages.map((m) => m.seq)) + 1 });
    }
    return frame;
  };
  await bob.reload();
  await bob.getByTestId('composer').waitFor();
  await bob.getByTestId('channel-general').click();
  await waitFor('#general loaded', () => bob.evaluate((id) => !!window.__schatter.servers[0].logs[id]?.loaded, chans.general));
  await bob.waitForTimeout(500);
  assert.ok(hostile.seen.some((f) => f.t === 'history' && f.channel === chans.general), 'the rewritten page was served');
  assert.equal(await bob.getByText('yes, do it').count(), 0, 'not in #general');
  hostile.rewrite = null;
  await bob.getByTestId('channel-mods').click();
  await messageRow(bob, 'yes, do it').waitFor();
  step('a message signed in one channel is not shown in another\'s history (R11-1)');

  console.log(`hostile: ${steps.length} steps passed`);
} finally {
  await browser?.close();
  server.stop();
}
