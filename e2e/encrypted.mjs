// Encrypted channels: a real server and the real client, with four people on six devices.
//
// Passes only if nothing of it is there on a server without it; if a channel made encrypted is
// written in and read by whoever is in it, on each of their devices and in several windows, with
// answers, edits, reactions, mentions, deletions and ephemeral messages; if nobody else hears of it
// or can read it, the owner and the server's data directory included; if who comes sees nothing
// from before and who goes nothing from after; if a window that is closed, a page loaded again and a
// server set back to a backup lose nobody; and if it is all there for the keyboard.
//
//   node e2e/encrypted.mjs
//
// Needs the same as e2e/smoke.mjs. ENCRYPTED_SHOTS=DIR keeps pictures.
import { cpSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { askForHandle, channelMenu, chromium, enter, messageRow, say, startServer, step, steps, waitFor } from './common.mjs';

const ON = ['--name', 'Quay', '--open', '--trial-encrypted-channels'];
const shots = process.env.ENCRYPTED_SHOTS;
if (shots) mkdirSync(shots, { recursive: true });
const must = (ok, what) => {
  if (!ok) throw new Error(what);
};
const picture = async (page, name) => {
  if (!shots) return;
  await page.waitForTimeout(200);
  await page.screenshot({ path: join(shots, `${name}.png`) });
};
const LOOK = JSON.stringify({ theme: 'moss-dark', language: 'en' });

let server = startServer(['--name', 'Quay', '--open']);
let browser;
const backup = mkdtempSync(join(tmpdir(), 'schatter-e2e-backup-'));
/** All that was written into the channel: none of it may be anywhere but on the devices. */
const secrets = [];
try {
  const claim = await waitFor('the claim link', () => server.log.match(/https?:\/\/\S+#claim=\S+/)?.[0]);
  const base = new URL(claim).origin;
  browser = await chromium.launch();
  const context = async (identity, storageState) => {
    const c = await browser.newContext({ viewport: { width: 1280, height: 800 }, storageState });
    await c.addInitScript(
      ([look, id]) => {
        localStorage.getItem('schatter.settings') ?? localStorage.setItem('schatter.settings', look);
        if (id) localStorage.getItem('schatter.identity') ?? localStorage.setItem('schatter.identity', id);
      },
      [LOOK, identity],
    );
    c.setDefaultTimeout(15000);
    return c;
  };
  /** One more window of a browser, or a browser that has somebody's identity already. */
  const open = async (c) => {
    await askForHandle(c);
    const page = await c.newPage();
    page.sent = [];
    page.received = [];
    page.on('websocket', (ws) => {
      ws.on('framesent', (f) => page.sent.push(String(f.payload)));
      ws.on('framereceived', (f) => page.received.push(String(f.payload)));
    });
    page.on('pageerror', (e) => {
      throw new Error(`page error: ${e.message}`);
    });
    await page.goto(`${base}/`);
    await page.getByTestId('user-name').or(page.locator('main')).first().waitFor();
    return page;
  };
  const oliviaAt = await context();
  const olivia = await enter(oliviaAt, 'Olivia', claim);
  const moAt = await context();
  const mo = await enter(moAt, 'Mo', `${base}/`);
  const adaAt = await context();
  let ada = await enter(adaAt, 'Ada', `${base}/`);
  const idOf = (page) => page.evaluate(() => window.__schatter.identity.pub);
  const [oliviaId, moId, adaId] = [await idOf(olivia), await idOf(mo), await idOf(ada)];

  const conn = (page, what, arg) => page.evaluate(([what, arg]) => new Function('conn', 'arg', `return (${what})`)(window.__schatter.servers[0], arg), [what, arg]);
  const row = (page, text) => messageRow(page, text);
  const openChannel = (page, name = 'plans') => page.getByTestId(`channel-${name}`).click();
  const write = async (page, text) => {
    secrets.push(text);
    await say(page, text);
  };
  /** Sees `text` in the channel, and it is its author's. */
  const reads = async (page, text) => {
    await row(page, text).waitFor();
    await waitFor(`"${text}" to be checked`, async () => (await row(page, text).getAttribute('data-verified')) === 'true');
  };
  const happened = (page, text) => page.getByTestId('happened').filter({ hasText: text }).first().waitFor();
  const code = async (page) => {
    await page.getByTestId('channel-seal').click();
    const said = await page.locator('span[data-testid="readers-code"]').textContent();
    await page.getByRole('dialog').getByRole('button', { name: 'Close' }).click();
    return said;
  };
  const same = async (...pages) =>
    waitFor('the same code everywhere', async () => {
      const all = await Promise.all(pages.map(code));
      return new Set(all).size === 1 && /^(\d{5} ){5}\d{5}$/.test(all[0]);
    });
  const epoch = (page) => conn(page, 'Object.values(conn.enc.held)[0]?.at');
  const letIn = async (page, id) => {
    await page.getByTestId('channel-seal').click();
    await page.getByTestId(`let-in-${id}`).click();
    await page.getByTestId('readers-in-go').click();
    await page.getByTestId(`reader-${id}`).waitFor();
    await page.getByRole('dialog').getByRole('button', { name: 'Close' }).click();
  };
  const loaded = (page) => page.evaluate(() => performance.getEntriesByType('resource').some((r) => r.name.includes('mls')));

  // ---- a server without it
  must(!(await loaded(olivia)), 'the module is loaded for a server that has no encrypted channels');
  await olivia.getByRole('button', { name: 'New text channel' }).click({ force: true });
  await olivia.getByTestId('channel-name-input').waitFor();
  must((await olivia.getByTestId('encrypt').count()) === 0, 'an encrypted channel is offered by a server that has none');
  await olivia.keyboard.press('Escape');
  step('a server without encrypted channels is offered none, and the module is not loaded');

  /** The server is ended, `between` happens, and it is started again. */
  const restart = async (args, pages, between = () => {}) => {
    await server.stop(true);
    between();
    server = startServer(args, server);
    await waitFor('the server', () => fetch(`${base}/api/info`).then((r) => r.ok, () => false));
    for (const page of pages) {
      await page.reload();
      await page.getByTestId('composer').or(page.getByTestId('encrypted-state')).first().waitFor();
    }
  };
  await restart(ON, [olivia, mo, ada]);
  for (const page of [olivia, mo, ada]) await waitFor('a device', () => conn(page, 'conn.devices.some((d) => d.key === conn.enc.key)'));

  // ---- made, by the keyboard alone
  await olivia.getByRole('button', { name: 'New text channel' }).focus();
  await olivia.keyboard.press('Enter');
  await olivia.keyboard.type('plans');
  await olivia.keyboard.press('Tab');
  must(await olivia.getByTestId('encrypt-switch').evaluate((e) => e === document.activeElement), 'the keyboard does not reach the choice');
  await olivia.keyboard.press('Space');
  const told = await olivia.getByTestId('encrypt-told').textContent();
  for (const what of ['never be turned off', 'nothing from before', 'gone for good', 'files, games and calls', 'Nobody from outside', 'only you are in it']) must(told.includes(what), `the dialog does not say: ${what}`);
  await picture(olivia, 'create');
  await olivia.getByTestId('channel-create-submit').focus();
  await olivia.keyboard.press('Enter');
  await olivia.getByTestId('encrypted-begin').waitFor();
  await olivia.getByTestId('lock-plans').waitFor();
  must((await olivia.getByTestId('encrypted-browser').count()) === 1, 'a browser does not say what it is worth');
  await write(olivia, 'The boat is ours from the twelfth.');
  await reads(olivia, 'ours from the twelfth');
  const id = await conn(olivia, 'conn.activeChannel');
  must(/^[0-9a-f]{32}$/.test(id), `its id is ${id}`);
  await picture(olivia, 'alone');
  step('a channel is made encrypted with the keyboard alone, says what that means, and is written in');

  // ---- nobody else hears of it
  for (const page of [mo, ada]) {
    must((await page.getByTestId('channel-plans').count()) === 0, 'somebody who is not in it sees it');
    must(!page.received.some((f) => f.includes(id)), 'somebody who is not in it is told of it');
  }

  // ---- Mo is let in
  await olivia.getByTestId('encrypted-let-in').focus();
  await olivia.keyboard.press('Enter');
  await olivia.getByTestId(`let-in-${moId}`).focus();
  await olivia.keyboard.press('Enter');
  must((await olivia.getByRole('alertdialog').textContent()).includes('Mo can read from now on'), 'it is not said what letting in means');
  // The question has the focus, on its answer.
  await olivia.keyboard.press('Enter');
  await olivia.getByTestId(`reader-${moId}`).waitFor();
  must((await olivia.getByTestId(`reader-${oliviaId}`).getByTestId('is-keeper').count()) === 1, 'who made it is no keeper');
  await picture(olivia, 'readers');
  await olivia.keyboard.press('Escape');
  await openChannel(mo);
  await happened(mo, 'Olivia added Mo');
  must((await row(mo, 'ours from the twelfth').count()) === 0, 'who came sees what was there before');
  await write(olivia, 'Mo, can you bring the charts?');
  await reads(mo, 'bring the charts');
  await same(olivia, mo);
  step('somebody let in reads from then on and nothing from before, and both see the same code');

  // ---- an answer, an edit, a reaction, a deletion
  await row(mo, 'bring the charts').hover();
  await row(mo, 'bring the charts').getByTestId('message-reply').click();
  await write(mo, 'Yes, and the small anchor.');
  await row(olivia, 'the small anchor').getByTestId('reply-quote').filter({ hasText: 'bring the charts' }).waitFor();
  await row(olivia, 'bring the charts').hover();
  await row(olivia, 'bring the charts').getByTestId('message-edit').click();
  must((await olivia.getByTestId('composer').inputValue()) === 'Mo, can you bring the charts?', 'an edit does not begin with the text');
  await write(olivia, 'Mo, can you bring the charts and a torch?');
  await reads(mo, 'and a torch');
  await row(mo, 'the small anchor').getByTestId('reply-quote').filter({ hasText: 'and a torch' }).waitFor();
  await conn(olivia, 'conn.react(conn.logs[arg].items.at(-1), "👍", true)', id);
  await row(mo, 'the small anchor').getByTestId('reaction').waitFor();
  await write(mo, 'Forget this line.');
  await reads(olivia, 'Forget this line');
  await row(mo, 'Forget this line').hover();
  await row(mo, 'Forget this line').getByTestId('message-delete').click();
  await mo.getByTestId('confirm-action').click();
  await row(olivia, 'Forget this line').waitFor({ state: 'detached' });
  step('an answer with its quote, an edit, a reaction and a deletion go through');

  // ---- ephemeral, and no files
  await olivia.getByTestId('eph-toggle').click();
  must((await olivia.getByTestId('eph-mode').textContent()).includes('It is encrypted'), 'the ephemeral line does not say that it is encrypted');
  await write(olivia, 'The gate code is 4711.');
  await mo.locator('[data-testid="eph"]', { hasText: 'The gate code is 4711.' }).waitFor();
  await olivia.getByTestId('eph-status').filter({ hasText: 'Reached 1 other person' }).waitFor();
  await olivia.getByTestId('eph-toggle').click();
  must((await olivia.getByTestId('attach').count()) === 0 && (await olivia.getByTestId('games-menu').count()) === 0, 'files or games are offered');
  await olivia.getByTestId('composer').evaluate((el) => {
    const d = new DataTransfer();
    d.items.add(new File(['x'], 'x.txt'));
    el.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true }));
  });
  await olivia.getByText('You cannot send files in encrypted channels yet.').waitFor();
  step('an ephemeral message arrives encrypted; files and games are not offered, and a pasted file says why');

  // ---- a second device of Olivia's, with her identity
  const identity = await olivia.evaluate(() => localStorage.getItem('schatter.identity'));
  const secondAt = await context(identity);
  const second = await open(secondAt);
  await second.getByTestId('channel-plans').waitFor();
  await openChannel(second);
  await happened(mo, 'Olivia uses a new device (Browser)');
  await olivia.getByTestId('new-device').waitFor();
  await picture(olivia, 'new-device');
  await olivia.getByTestId('new-device-dismiss').click();
  await second.getByTestId('closed-before').waitFor();
  await write(second, 'Typed on the other machine.');
  await reads(olivia, 'on the other machine');
  await reads(mo, 'on the other machine');
  await write(mo, 'I see you twice.');
  await reads(second, 'see you twice');
  await same(olivia, mo, second);
  await picture(second, 'second');
  step('another device of somebody who is in comes in by itself, is told to the others, and reads from then on');

  // ---- a second window of Mo's browser is the same device
  let window2 = await open(moAt);
  await window2.getByTestId('channel-plans').waitFor();
  await openChannel(window2);
  await reads(window2, 'see you twice');
  must((await conn(window2, 'conn.enc.key')) === (await conn(mo, 'conn.enc.key')), 'two windows are two devices');
  await write(window2, 'From my second window.');
  await reads(mo, 'my second window');
  await reads(olivia, 'my second window');
  await mo.close();
  await waitFor('the other window to lead', () => window2.sent.filter((f) => f.includes('"mls_hello"')).length > 1);
  await write(olivia, 'Still there?');
  await reads(window2, 'Still there?');
  await write(window2, 'The first window is closed, and I go on.');
  await reads(olivia, 'and I go on');
  await same(olivia, window2);
  step('two windows of a browser are one device, and when the one that led is closed the other goes on');

  // ---- loaded again in the middle of a change
  const before = (await epoch(olivia)).epoch;
  await Promise.all([letIn(olivia, adaId), window2.reload()]);
  await window2.getByTestId('channel-plans').waitFor();
  await openChannel(window2);
  await waitFor('the change to reach it', async () => (await epoch(window2))?.epoch > before);
  await reads(window2, 'and I go on');
  await openChannel(ada);
  await happened(ada, 'Olivia added Ada');
  must(!(await ada.locator('main').textContent()).includes('and I go on'), 'Ada sees what was there before');
  await write(ada, 'Hello from Ada.');
  await reads(window2, 'Hello from Ada.');
  await same(olivia, window2, ada, second);
  step('a page loaded again in the middle of a change comes back with everything it had');

  // ---- keepers, and mentions counted here
  await olivia.getByTestId('channel-seal').click();
  await olivia.getByTestId('keeper-alone').waitFor();
  await olivia.getByTestId(`reader-${moId}`).getByTestId('keeper-toggle').click();
  await olivia.getByTestId(`reader-${moId}`).getByTestId('is-keeper').waitFor();
  await olivia.keyboard.press('Escape');
  await happened(ada, 'Olivia made Mo a manager');
  await ada.getByTestId('channel-general').click();
  await waitFor('Ada to look elsewhere', () => conn(ada, 'conn.activeChannel !== arg', id));
  await ada.close();
  for (let i = 0; i < 3; i++) await write(window2, `Line ${i} while Ada is away.`);
  await window2.getByTestId('composer').fill('@Ad');
  await window2.getByTestId('mention-list').getByText('@Ada').click();
  secrets.push('wake up');
  await window2.keyboard.type('wake up');
  await window2.keyboard.press('Enter');
  await reads(olivia, 'wake up');
  const sent = window2.sent.map((f) => JSON.parse(f)).filter((f) => f.t === 'send').at(-1);
  must(!JSON.stringify(sent).includes(adaId), 'the server is told whom a message names');
  ada = await open(adaAt);
  await ada.getByTestId('channel-plans').getByTestId('mention-badge').filter({ hasText: /^\s*1\s*$/ }).waitFor();
  await openChannel(ada);
  await reads(ada, 'wake up');
  step('what was written while somebody was away is there, and the client counts who it names');

  // ---- Ada is taken out
  await ada.getByTestId('composer').fill('a draft');
  await window2.getByTestId('channel-seal').click();
  await window2.getByTestId(`reader-${adaId}`).getByTestId('take-out').click();
  await window2.getByTestId('readers-out-go').click();
  await window2.getByTestId(`reader-${adaId}`).waitFor({ state: 'detached' });
  await window2.keyboard.press('Escape');
  await happened(olivia, 'Ada is no longer in this channel');
  await ada.getByTestId('channel-plans').waitFor({ state: 'detached' });
  await ada.getByTestId('encrypted-left').waitFor();
  must((await ada.getByTestId('composer').count()) === 0, 'who was writing there goes on writing in another channel');
  await ada.waitForTimeout(500);
  must((await ada.getByTestId('encrypted-missing').count()) === 0, 'who was taken out is told that the server hides the channel');
  const mark = ada.received.length;
  await write(olivia, 'Now without Ada.');
  await reads(window2, 'Now without Ada.');
  await ada.waitForTimeout(300);
  must(!ada.received.slice(mark).some((f) => f.includes(id)), 'who was taken out still gets something of the channel');
  await same(olivia, window2, second);
  await ada.getByTestId('channel-general').click();
  must((await ada.getByTestId('composer').inputValue()) === '', 'what was typed there turns up in another channel');
  step('who is taken out loses the channel, gets nothing more, is not told that it is missing, and types nowhere else');

  // ---- a device removed
  await olivia.evaluate(() => (window.__schatter.dialog = { kind: 'settings', tab: 'profile' }));
  await olivia.getByTestId('own-devices').scrollIntoViewIfNeeded();
  await picture(olivia, 'devices');
  await olivia.getByTestId('device-remove').click();
  await olivia.getByTestId('device-remove-go').click();
  await olivia.getByTestId('device-remove').waitFor({ state: 'detached' });
  await olivia.keyboard.press('Escape');
  await happened(window2, 'A device of Olivia was removed (Browser)');
  await write(window2, 'One device less.');
  await reads(olivia, 'One device less.');
  // It says so there, writes nothing, and can be used again: as a new one, which keeps what it could read.
  await second.locator('[data-testid="encrypted-state"][data-is="off"]').filter({ hasText: 'You removed this device' }).waitFor();
  must(!(await second.getByTestId('composer').isVisible()), 'a device that was removed can write');
  // Pressed in the window that does not lead: both are the new one then.
  const beside = await open(secondAt);
  await openChannel(beside);
  await beside.locator('[data-testid="encrypted-state"][data-is="off"]').waitFor();
  await beside.evaluate(() => (window.__schatter.dialog = { kind: 'settings', tab: 'profile' }));
  await beside.getByTestId('own-again').click();
  await beside.getByTestId('own-gone').waitFor({ state: 'detached' });
  await beside.keyboard.press('Escape');
  await write(beside, 'Here again, twice.');
  await reads(second, 'Here again, twice.');
  await beside.close();
  await happened(window2, 'Olivia uses a new device (Browser)');
  await write(second, 'Here again.');
  await reads(olivia, 'Here again.');
  await reads(second, 'Hello from Ada.');
  step('a device that is no longer used is removed in the settings, and goes from the channel');

  // ---- a browser's profile, copied while it is in use
  const copy = await open(await context(null, await secondAt.storageState({ indexedDB: true })));
  await openChannel(copy);
  await reads(copy, 'Here again.');
  const key = (page) => conn(page, 'conn.enc.key');
  must((await key(copy)) === (await key(second)), 'the copy is no copy');
  // A change by one of them, which the other cannot follow.
  await second.getByTestId('channel-seal').click();
  await second.getByTestId(`reader-${moId}`).getByTestId('keeper-toggle').click();
  await second.keyboard.press('Escape');
  await waitFor('one of them to become a new device', async () => (await key(copy)) !== (await key(second)), 30000);
  await write(copy, 'I am the copy.');
  await write(second, 'And I am not.');
  for (const page of [olivia, second, copy, window2]) for (const text of ['I am the copy.', 'And I am not.']) await reads(page, text);
  await same(olivia, second, copy);
  await copy.close();
  await second.close();
  step('of two browsers with one copied profile one becomes a new device by itself, and both go on');

  // ---- a server set back to a backup
  await restart(ON, [olivia, window2], () => cpSync(server.dataDir, backup, { recursive: true }));
  await openChannel(olivia);
  await openChannel(window2);
  await letIn(olivia, adaId);
  await write(olivia, 'Written after the backup.');
  await reads(window2, 'after the backup');
  await restart(ON, [olivia, window2], () => {
    rmSync(server.dataDir, { recursive: true, force: true });
    cpSync(backup, server.dataDir, { recursive: true });
  });
  for (const page of [olivia, window2]) {
    await openChannel(page);
    await page.locator('[data-testid="encrypted-state"][data-is="broken"]').waitFor();
    must(!(await page.getByTestId('composer').isVisible()), 'a channel that was set back can be written in');
  }
  await picture(olivia, 'set-back');
  await olivia.getByTestId('repair-open').click();
  await olivia.getByTestId('repair').scrollIntoViewIfNeeded();
  await picture(olivia, 'repair');
  await olivia.getByTestId('repair-go').click();
  await olivia.keyboard.press('Escape');
  await happened(window2, 'Olivia restarted this channel’s encryption');
  await waitFor('both in again', async () => (await conn(window2, 'conn.enc.status(arg)?.is', id)) === 'open' && (await conn(olivia, 'conn.enc.status(arg)?.is', id)) === 'open', 30000);
  await write(window2, 'And on we go.');
  await reads(olivia, 'And on we go.');
  await reads(olivia, 'One device less.');
  await same(olivia, window2);
  step('a server set back to a backup is noticed, nothing is written, and a keeper repairs the channel');

  // ---- what happened meanwhile is lost
  await window2.close();
  const benId = await idOf(await enter(await context(), 'Ben', `${base}/`));
  await olivia.waitForTimeout(500);
  await letIn(olivia, benId);
  await write(olivia, 'This is Ben.');
  await restart(ON, [olivia], () => {
    const db = new DatabaseSync(join(server.dataDir, 'schatter.db'));
    db.exec('DELETE FROM mls_log');
    db.close();
  });
  window2 = await open(moAt);
  await openChannel(window2);
  const stranger = window2.locator('[data-testid="encrypted-state"][data-is="unproven"]');
  await stranger.waitFor();
  const asked = await stranger.textContent();
  must(asked.includes(`: Ben (${benId.slice(0, 4)}·${benId.slice(4, 8)}).`), `it is not said who is new: ${asked}`);
  must(!(await window2.getByTestId('composer').isVisible()), 'it can be written in before anyone has looked');
  await picture(window2, 'strangers');
  await window2.getByTestId('strangers-fine').click();
  await openChannel(olivia);
  await write(window2, 'Welcome, Ben.');
  await reads(olivia, 'Welcome, Ben.');
  await reads(window2, 'And on we go.');
  step('where the server no longer has what happened, who is new is named, and nothing is written before a yes');

  // ---- Ada leaves by herself, and what she could read is gone from her browser
  await openChannel(ada);
  await reads(ada, 'Welcome, Ben.');
  await ada.getByTestId('channel-seal').click();
  await ada.getByTestId('leave').click();
  await ada.getByTestId('readers-leave-go').click();
  await ada.getByTestId('encrypted-left').waitFor();
  await happened(olivia, 'Ada is no longer in this channel');
  const kept = () =>
    ada.evaluate(async () => {
      const { name } = (await indexedDB.databases()).find((d) => d.name.startsWith('schatter-mls.'));
      const db = await new Promise((ok) => (indexedDB.open(name).onsuccess = (e) => ok(e.target.result)));
      const keys = await new Promise((ok) => (db.transaction('kept').objectStore('kept').getAllKeys().onsuccess = (e) => ok(e.target.result)));
      db.close();
      return keys;
    });
  await waitFor('her keys to go', async () => !(await kept()).some((k) => k.includes('/')));
  must((await ada.getByTestId('encrypted-missing').count()) === 0, 'who left is told that the channel is missing');
  await write(olivia, 'Ada has left us.');
  await reads(window2, 'Ada has left us.');
  step('who leaves is out, and the keys go from their browser at once');

  // ---- the owner is not in every one
  const nameKeeper = async () => {
    await olivia.getByTestId('channel-seal').click();
    await olivia.getByTestId(`reader-${moId}`).getByTestId('keeper-toggle').click();
    await olivia.getByTestId(`reader-${moId}`).getByTestId('is-keeper').waitFor();
    await olivia.keyboard.press('Escape');
  };
  // Who repaired it is its one keeper.
  await nameKeeper();
  await window2.getByTestId('channel-seal').click();
  await window2.getByTestId(`reader-${oliviaId}`).getByTestId('take-out').click();
  await window2.getByTestId('readers-out-go').click();
  await window2.getByTestId(`reader-${oliviaId}`).waitFor({ state: 'detached' });
  await window2.keyboard.press('Escape');
  await write(window2, 'Not for the owner.');
  await reads(window2, 'Not for the owner.');
  await olivia.reload();
  await openChannel(olivia);
  await olivia.locator('[data-testid="encrypted-state"][data-is="closed"]').waitFor();
  await olivia.getByTestId('lock-plans').waitFor();
  must(!(await olivia.locator('main').textContent()).includes('Not for the owner'), 'the owner reads along');
  await picture(olivia, 'owner-outside');
  await channelMenu(olivia, 'plans', 'cm-readers');
  await olivia.getByTestId('readers-waiting').getByText('Mo', { exact: true }).waitFor();
  await olivia.keyboard.press('Escape');
  step('the owner who is not in it sees that it is there and who is on its list, and cannot read it');

  // ---- a browser without what it needs
  const poor = await context();
  await poor.addInitScript(() => Object.defineProperty(Navigator.prototype, 'locks', { value: undefined }));
  const pia = await enter(poor, 'Pia', `${base}/`);
  await say(pia, 'Good morning, all.');
  await row(pia, 'Good morning, all.').waitFor();
  await pia.evaluate(() => (window.__schatter.dialog = { kind: 'settings', tab: 'profile' }));
  await pia.getByTestId('own-trouble').filter({ hasText: 'this browser lacks something' }).waitFor();
  step('a browser that lacks something says so, and everything else works there');

  // ---- nowhere but on the devices
  for (const page of [olivia, window2, ada]) {
    for (const f of [...page.sent, ...page.received]) for (const text of secrets) must(!f.includes(text), `"${text}" is in a frame`);
  }
  for (const page of [olivia, window2, ada]) {
    const kept = await page.evaluate(() => JSON.stringify({ ...localStorage }));
    for (const text of secrets) must(!kept.includes(text), `"${text}" lies open in a browser's storage`);
  }
  const walk = (dir) => readdirSync(dir).flatMap((f) => (statSync(join(dir, f)).isDirectory() ? walk(join(dir, f)) : [join(dir, f)]));
  for (const file of walk(server.dataDir)) {
    const bytes = readFileSync(file);
    for (const text of secrets) must(!bytes.includes(text), `"${text}" is in ${file}`);
  }
  must(!server.log.includes('panick'), server.log);
  step('nothing that was written is in a frame, in the server’s data directory, or open in a browser’s storage');

  // ---- deleted
  await channelMenu(olivia, 'plans', 'cm-delete');
  await olivia.getByTestId('confirm-action').click();
  await window2.getByTestId('channel-plans').waitFor({ state: 'detached' });
  await window2.waitForTimeout(500);
  must((await window2.getByTestId('encrypted-missing').count()) === 0, 'a channel that was deleted is called missing');
  await window2.reload();
  await window2.getByTestId('composer').waitFor();
  await window2.waitForTimeout(1000);
  must((await window2.getByTestId('encrypted-missing').count()) === 0, 'a channel that was deleted is called missing once the page was loaded again');
  step('one that is deleted is gone for everybody, and nobody is told that it is missing');
  console.log(`\n${steps.length} steps passed.`);
} catch (e) {
  console.error(`\nFAILED after: ${steps.at(-1) ?? 'nothing'}\n${e.stack}`);
  if (process.env.ENCRYPTED_LOUD) for (const page of (browser?.contexts() ?? []).flatMap((c) => c.pages())) console.error(await page.evaluate(() => { const c = window.__schatter.servers[0]; return JSON.stringify({ me: c.me?.name, status: c.status, notice: c.notice, active: c.activeChannel, trouble: c.enc.trouble, held: Object.values(c.enc.held).map((h) => [h.status, h.at]), log: Object.entries(c.logs).map(([k, l]) => [k.length, l.loaded, l.loading, l.items.map((m) => [m.content, m.why, m.failed])]) }); }).catch(String), (page.sent ?? []).slice(-12).map((f) => f.slice(0, 120)), (page.received ?? []).slice(-12).map((f) => f.slice(0, 160)));
  if (shots) for (const [i, page] of (browser?.contexts() ?? []).flatMap((c) => c.pages()).entries()) await page.screenshot({ path: join(shots, `failed-${i}.png`) }).catch(() => {});
  process.exitCode = 1;
} finally {
  await browser?.close();
  await server.stop();
  rmSync(backup, { recursive: true, force: true });
}
