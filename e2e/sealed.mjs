// Direct messages sealed between their two people: a real server and the real client, twice.
//
// Passes only if a conversation on a server from before this goes in the clear and says so; if it is
// sealed from the moment that server is a newer one, with what was said before marked as what it is;
// if the text, edits, answers, ephemeral messages and files then reach the other person as they were
// written, in the history, in quotes, behind the bell and in a notification, and nothing of them is
// in any frame or anywhere in the server's data directory; and if a server that goes back to the
// older one gets nothing in the clear any more, nor one that calls the conversation a channel once
// the connection was lost.
//
//   node e2e/sealed.mjs
//
// Needs the same as e2e/smoke.mjs. SEALED_SHOTS=DIR keeps pictures.
import { randomBytes } from 'node:crypto';
import { mkdirSync, readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { chromium, enter, messageRow, say, startServer, step, steps, waitFor } from './common.mjs';

const shots = process.env.SEALED_SHOTS;
if (shots) mkdirSync(shots, { recursive: true });
const must = (ok, what) => {
  if (!ok) throw new Error(what);
};
const picture = async (page, name) => {
  if (!shots) return;
  await page.waitForTimeout(300);
  await page.screenshot({ path: join(shots, `${name}.png`) });
};
/** The same place in the other looks: light, German, narrow. */
const looks = async (page, name) => {
  if (!shots) return;
  const set = async (over) => {
    await page.evaluate((o) => {
      Object.assign(window.__schatter.settings.data, o);
      window.__schatter.settings.save();
    }, over);
    await page.waitForTimeout(200);
    await page.evaluate(() => document.querySelector('.messages').scrollTo(0, 1e9));
  };
  await set({});
  await picture(page, `${name}-en-dark`);
  await set({ theme: 'moss-light', language: 'de' });
  await picture(page, `${name}-de-light`);
  await page.setViewportSize({ width: 390, height: 780 });
  await picture(page, `${name}-de-light-narrow`);
  await set({ theme: 'moss-dark', language: 'en' });
  await picture(page, `${name}-en-dark-narrow`);
  await page.setViewportSize({ width: 1280, height: 800 });
};

let server = startServer(['--name', 'Quay']);
let browser;
try {
  await waitFor('the claim link', () => server.log.match(/#claim=/));
  const all = (await (await fetch(`http://127.0.0.1:${server.port}/api/info`)).json()).features;
  await server.stop();
  const older = ['--only-features', all.filter((f) => f !== 'dm_enc').join(',')];
  server = startServer(['--name', 'Quay', '--open', ...older]);
  const claim = await waitFor('the claim link', () => server.log.match(/https?:\/\/\S+#claim=\S+/)?.[0]);
  const base = new URL(claim).origin;
  browser = await chromium.launch();
  const context = async () => {
    const c = await browser.newContext({ viewport: { width: 1280, height: 800 }, permissions: ['notifications'] });
    await c.addInitScript(() => localStorage.getItem('schatter.settings') ?? localStorage.setItem('schatter.settings', JSON.stringify({ theme: 'moss-dark', language: 'en', notifyPreview: true })));
    // What a notification says, kept for the test.
    await c.addInitScript(() => {
      window.__told = [];
      class Told {
        static permission = 'granted';
        static requestPermission = async () => 'granted';
        constructor(title, { body }) {
          window.__told.push({ title, body });
        }
        close() {}
      }
      window.Notification = Told;
    });
    return c;
  };
  const olivia = await enter(await context(), 'Olivia', claim);
  const gus = await enter(await context(), 'Gus', `${base}/`);
  const me = (page) => page.evaluate(() => window.__schatter.identity.pub);
  const [oliviaId, gusId] = [await me(olivia), await me(gus)];
  const both = [olivia, gus];
  const sentOf = (page, t) => page.sent.map((f) => JSON.parse(f)).filter((f) => f.t === t);
  const seal = (page) => page.getByTestId('dm-seal').getAttribute('data-sealed');
  const row = (page, text) => messageRow(page, text);
  const clear = (page, text) => row(page, text).getByTestId('in-the-clear');
  const openDm = (page, id) => page.evaluate((id) => window.__schatter.servers[0].openDm(id), id);
  const verified = (page, text) => waitFor(`"${text}" to verify`, async () => (await row(page, text).getAttribute('data-verified')) === 'true');

  // ---- before
  await openDm(gus, oliviaId);
  await gus.getByTestId('dm-seal').waitFor();
  await say(gus, 'The old way, for all to read.');
  await openDm(olivia, gusId);
  await row(olivia, 'The old way').waitFor();
  for (const page of both) {
    must((await seal(page)) === 'false', 'a conversation is called encrypted on a server that cannot do it');
    must((await page.getByTestId('dm-notice').textContent()).includes('could read it'), 'it is not said who could read it');
    must((await page.getByTestId('in-the-clear').count()) === 0, 'a message is marked in a conversation where all are the same');
    must(sentOf(page, 'dm_key').length === 0, 'a statement was made to a server that does not list it');
  }
  await looks(olivia, 'clear');
  step('on a server from before it a conversation goes in the clear, and its head and its start say so');

  // ---- the server is a newer one
  const restart = async (args) => {
    await server.stop(true);
    server = startServer(['--name', 'Quay', '--open', ...args], server);
    await waitFor('the server', () => fetch(`${base}/api/info`).then((r) => r.ok, () => false));
    for (const page of both) {
      page.sent.length = 0;
      page.received.length = 0;
      await page.reload();
      await page.getByTestId('composer').waitFor();
    }
  };
  await restart([]);
  await openDm(gus, oliviaId);
  await openDm(olivia, gusId);
  for (const page of both) {
    await waitFor('the conversation to be encrypted', async () => (await seal(page)) === 'true');
    must(sentOf(page, 'dm_key').length === 1, 'it was not stated once that this client can');
    await clear(page, 'The old way').waitFor();
  }
  await say(gus, 'The spare key is under the blue pot.');
  await row(olivia, 'under the blue pot').waitFor();
  await verified(olivia, 'under the blue pot');
  must((await clear(olivia, 'under the blue pot').count()) === 0, 'an encrypted message is marked as sent in the clear');
  must((await olivia.getByTestId('dm-browser').count()) === 1, 'a browser does not say where its page comes from');
  await looks(olivia, 'start');
  step('once the server is a newer one both say that they can, and the conversation is encrypted; what was said before is marked');

  // ---- an answer, an edit, a quote
  await row(olivia, 'under the blue pot').hover();
  await row(olivia, 'under the blue pot').getByTestId('message-reply').click();
  await say(olivia, 'Which blue pot?');
  await row(gus, 'Which blue pot?').getByTestId('reply-quote').filter({ hasText: 'under the blue pot' }).waitFor();
  await row(gus, 'under the blue pot').hover();
  await row(gus, 'under the blue pot').getByTestId('message-edit').click();
  must((await gus.getByTestId('composer').inputValue()) === 'The spare key is under the blue pot.', 'an edit does not begin with the text');
  await say(gus, 'The spare key is under the blue pot by the door.');
  await row(olivia, 'by the door').waitFor();
  await verified(olivia, 'by the door');
  await row(olivia, 'Which blue pot?').getByTestId('reply-quote').filter({ hasText: 'by the door' }).waitFor();
  // Four thousand characters, the longest a message can be.
  const long = `${'🦀'.repeat(1990)} the end`;
  await say(gus, long);
  await row(olivia, 'the end').waitFor();
  // The message from before is edited: it goes out sealed now.
  await row(gus, 'The old way').hover();
  await row(gus, 'The old way').getByTestId('message-edit').click();
  await say(gus, 'The old way, mended.');
  await row(olivia, 'The old way, mended.').waitFor();
  must((await clear(olivia, 'The old way, mended.').count()) === 0, 'an edit of a message from before went in the clear');
  step('an answer with its quote, an edit, the longest message and an edit of one from before go through as written');

  // ---- told elsewhere
  await olivia.getByTestId('rail-dms').waitFor();
  await olivia.evaluate(() => {
    const app = window.__schatter;
    app.settings.data.notifications = true;
    app.selectChannel(app.servers[0], app.servers[0].textChannels[0].id);
  });
  await olivia.evaluate(() => Object.defineProperty(document, 'hasFocus', { value: () => false }));
  await olivia.evaluate(() => window.dispatchEvent(new Event('blur')));
  await say(gus, 'Psst, behind the bell.');
  const listed = () => olivia.evaluate(() => window.__schatter.inbox.entries.map((e) => e.text));
  await waitFor('it behind the bell', async () => (await listed()).includes('Psst, behind the bell.'));
  const told = await olivia.evaluate(() => window.__told);
  must(told.length === 1 && told[0].body === 'Psst, behind the bell.', `the notification says something else: ${JSON.stringify(told)}`);
  step('the list behind the bell and a notification have the text, not what came');

  // ---- ephemeral, with a file
  await openDm(olivia, gusId);
  const file = randomBytes(300 * 1024);
  await gus.getByTestId('eph-toggle').click();
  must((await gus.getByTestId('eph-mode').textContent()).includes('encrypted'), 'the ephemeral line does not say that it is encrypted');
  await gus.getByTestId('attach-file').setInputFiles({ name: 'vault-plan.bin', mimeType: 'application/octet-stream', buffer: file });
  await gus.getByTestId('composer').fill('The door code is 4711.');
  await gus.getByTestId('composer').press('Enter');
  const eph = olivia.locator('[data-testid="eph"]', { hasText: 'The door code is 4711.' });
  await eph.locator('[data-testid="eph-file"][data-state="done"]').waitFor();
  const [download] = await Promise.all([olivia.waitForEvent('download'), eph.getByTestId('eph-download').click()]);
  must(download.suggestedFilename() === 'vault-plan.bin', `the file is saved as ${download.suggestedFilename()}`);
  must(Buffer.compare(readFileSync(await download.path()), file) === 0, 'the file arrived different');
  await gus.getByTestId('eph-status').filter({ hasText: 'Reached 1 other person' }).waitFor();
  await looks(gus, 'sealed');
  await gus.getByTestId('eph-toggle').click();
  step('an ephemeral message and its file arrive as they were, and the line above the composer says that they are encrypted');

  // ---- the history, from the server, and a card with the key
  await olivia.reload();
  await olivia.getByTestId('composer').waitFor();
  await openDm(olivia, gusId);
  await row(olivia, 'by the door').waitFor();
  await row(olivia, 'Which blue pot?').getByTestId('reply-quote').filter({ hasText: 'by the door' }).waitFor();
  await verified(olivia, 'by the door');
  must((await olivia.getByTestId('sealed-shut').count()) === 0, 'something in the history does not open');
  await olivia.getByTestId('dm-seal').click();
  const short = olivia.getByTestId('card-key');
  must((await short.textContent()) === gusId.slice(0, 16).match(/.{4}/g).join(' ') && (await short.getAttribute('title')) === gusId, 'the card does not show the key of the other one');
  await olivia.evaluate(() => (navigator.clipboard.writeText = async (text) => void (window.__copied = text)));
  await olivia.getByTestId('card-key-copy').click();
  await olivia.locator('[data-testid="card-key-copy"].copied').waitFor();
  must((await olivia.evaluate(() => window.__copied)) === gusId, 'the button beside the key copies something else');
  await picture(olivia, 'card-en-dark');
  await olivia.keyboard.press('Escape');
  step('the history opens after a reload, and the head of the conversation leads to the key to compare');

  // ---- what the server has of it
  const words = ['blue pot', 'by the door', 'the end', 'mended', 'behind the bell', 'door code', 'vault-plan'];
  const holds = (dir, needle) =>
    readdirSync(dir, { withFileTypes: true }).some((e) => (e.isDirectory() ? holds(join(dir, e.name), needle) : readFileSync(join(dir, e.name)).includes(needle)));
  must(holds(server.dataDir, 'dm_') || holds(server.dataDir, '"enc":1'), 'nothing sealed is in the data directory, so this is not the place to look');
  for (const needle of [...words, file.subarray(1000, 1064)]) must(!holds(server.dataDir, needle), `the server keeps "${needle}"`);
  for (const page of both) for (const word of words) must(![...page.sent, ...page.received].some((f) => f.includes(word)), `"${word}" went through a frame`);
  step('nothing of it is in any frame or anywhere in what the server keeps');

  // ---- the server goes back
  await restart(older);
  await openDm(gus, oliviaId);
  await openDm(olivia, gusId);
  for (const page of both) {
    await page.getByTestId('dm-seal').waitFor();
    must((await seal(page)) === 'true', 'the conversation went back into the clear with the server');
    must(sentOf(page, 'dm_key').length === 0, 'a statement was made to a server that does not list it');
  }
  await say(gus, 'Still between us.');
  await row(olivia, 'Still between us.').waitFor();
  must(!gus.sent.some((f) => f.includes('between us')), 'a text went out in the clear');
  step('a server that no longer lists it gets nothing in the clear all the same');

  // ---- the connection is lost while the pages stay open, and the server calls the conversation a channel
  const talk = await gus.evaluate((peer) => window.__schatter.servers[0].dmWith(peer).id, oliviaId);
  for (const page of both) {
    page.sent.length = 0;
    await page.evaluate((id) => {
      const conn = window.__schatter.servers[0];
      const real = Object.getPrototypeOf(conn).handle;
      conn.handle = (m) => real.call(conn, m.t === 'ready' ? { ...m, dms: [], channels: [...m.channels, { id, name: 'plans', kind: 'text', position: 9, last_seq: 0, read_seq: 0 }] } : m);
      conn.lost = conn.ws;
    }, talk);
  }
  await server.stop(true);
  server = startServer(['--name', 'Quay', '--open', ...older], server);
  for (const page of both) {
    await waitFor('the page to be back', () => page.evaluate(() => window.__schatter.servers[0].ws !== window.__schatter.servers[0].lost && window.__schatter.servers[0].status === 'ready'), 60_000);
    must((await page.evaluate((id) => window.__schatter.servers[0].channel(id)?.kind, talk)) === undefined, 'a conversation is taken for a channel');
    must((await page.getByText('plans', { exact: true }).count()) === 0, 'a conversation stands among the channels');
  }
  // Whoever still writes there, by whatever way, seals it.
  await gus.evaluate((id) => window.__schatter.servers[0].sendMessage(id, 'Said after the break.'), talk);
  await waitFor('it to go out', () => sentOf(gus, 'send').length === 1);
  must(!gus.sent.some((f) => f.includes('after the break')), 'after a lost connection a text went out in the clear');
  // Told of it as what it is, it is a conversation again.
  for (const page of both) await page.evaluate(() => delete window.__schatter.servers[0].handle);
  await openDm(gus, oliviaId);
  await openDm(olivia, gusId);
  for (const page of both) await waitFor('the conversation to be encrypted', async () => (await seal(page)) === 'true');
  await row(olivia, 'Said after the break.').waitFor();
  await say(gus, 'And typed after it.');
  await row(olivia, 'And typed after it.').waitFor();
  for (const word of ['after the break', 'typed after']) {
    must(!gus.sent.some((f) => f.includes(word)), `"${word}" went out in the clear`);
    must(!holds(server.dataDir, word), `the server keeps "${word}"`);
  }
  step('after a lost connection, with the page open, a conversation is no channel and still encrypted');

  // ---- what was on its way as the connection was lost: one that never went out, one that arrived and
  // of which only the confirmation did not, and one that was to begin a conversation
  await gus.setViewportSize({ width: 1280, height: 800 });
  const nell = await enter(await context(), 'Nell', `${base}/`);
  const nellId = await me(nell);
  await openDm(gus, nellId);
  await waitFor('the conversation with Nell', () => gus.evaluate((id) => !!window.__schatter.servers[0].dmWith(id), nellId));
  await gus.evaluate(() => {
    const conn = window.__schatter.servers[0];
    const { ws } = conn;
    const [send, handle] = [ws.send.bind(ws), Object.getPrototypeOf(conn).handle];
    ws.send = (text) => (window.__holds && JSON.parse(text).t === 'send' ? undefined : send(text));
    conn.handle = (m) => (m.t === 'message' ? undefined : handle.call(conn, m));
    conn.lost = ws;
  });
  const holdBack = (on) => gus.evaluate((on) => (window.__holds = on), on);
  await holdBack(true);
  await say(gus, 'The first word to Nell.');
  await openDm(gus, oliviaId);
  await say(gus, 'This one never left.');
  await holdBack(false);
  await say(gus, 'This one arrived.');
  await row(olivia, 'This one arrived.').waitFor();
  gus.sent.length = 0;
  await server.stop(true);
  server = startServer(['--name', 'Quay', '--open', ...older], server);
  await waitFor('the page to be back', () => gus.evaluate(() => window.__schatter.servers[0].ws !== window.__schatter.servers[0].lost && window.__schatter.servers[0].status === 'ready'), 60_000);
  await gus.evaluate(() => delete window.__schatter.servers[0].handle);
  await row(gus, 'And typed after it.').waitFor();
  const failed = gus.locator('[data-testid="message"].failed');
  await waitFor('only the one that never left to be marked', async () => (await failed.allTextContents()).length === 1);
  await row(gus, 'This one never left.').and(failed).waitFor();
  must((await row(gus, 'This one arrived.').count()) === 1, 'what arrived is there twice, or not at all');
  await verified(gus, 'This one arrived.');
  await looks(gus, 'unsent');
  await failed.getByRole('button', { name: 'Send again' }).click();
  await row(olivia, 'This one never left.').waitFor();
  await waitFor('nothing to be marked', async () => (await failed.count()) === 0);
  must((await row(gus, 'This one never left.').count()) === 1, 'what was sent again is there twice');
  await openDm(gus, nellId);
  await row(gus, 'The first word to Nell.').and(failed).waitFor();
  await picture(gus, 'unsent-first-word');
  await failed.getByRole('button', { name: 'Send again' }).click();
  await openDm(nell, gusId);
  await row(nell, 'The first word to Nell.').waitFor();
  // (Nell came to a server that does not let her say that she can open what is sealed.)
  must(!gus.sent.some((f) => f.includes('never left')), 'sent again it went out in the clear');
  step('what did not get through is still there after a lost connection, goes sealed when sent again, and what arrived is there once');

  // ---- what comes in the clear, and what does not open
  await olivia.evaluate((peer) => {
    const conn = window.__schatter.servers[0];
    const c = conn.dmWith(peer);
    const m = { seq: c.last_seq + 1, id: 'msg00000000000000900', channel: c.id, author: peer, content: 'hyAhIiMk', meta: '{"enc":1}', ts: Date.now(), at: Date.now(), sig: '0'.repeat(128) };
    conn.handle({ t: 'message', m });
    conn.handle({ t: 'message', m: { ...m, id: 'msg00000000000000901', seq: m.seq + 1, content: 'I am told to say this in the clear.', meta: undefined } });
  }, gusId);
  await olivia.getByTestId('sealed-shut').waitFor();
  must(!(await olivia.locator('[data-testid="message"]').allTextContents()).join().includes('hyAhIiMk'), 'what came is shown instead of a text');
  await clear(olivia, 'in the clear').waitFor();
  await looks(olivia, 'shut');
  step('one that does not open says so and nothing else, and one that came in the clear is marked');

  console.log(`\nAll ${steps.length} steps passed.`);
} catch (error) {
  console.error(`\nFAILED after "${steps.at(-1) ?? 'start'}":\n${error.stack ?? error}`);
  console.error(`\n--- server log ---\n${server.log}`);
  process.exitCode = 1;
} finally {
  await browser?.close();
  server.stop();
}
