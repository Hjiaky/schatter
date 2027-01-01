// Encrypted channels in the web client against a server that lies: the real server, with a layer in
// front of one browser (Mo's) that changes, holds back, repeats and makes up frames, as in hostile.mjs.
//
// Passes only if nothing Mo writes in the channel ever leaves his browser in the clear, whatever the
// server says the channel is; if what was not sealed, was sealed as something else, or is shown a
// second time is not shown as somebody's words; if a change that is none closes the channel and no
// more; and if somebody the server says was let in meanwhile is named, and reads nothing before Mo
// says yes, however often the server loses the log and the page is loaded again.
//
//   node e2e/hostile-encrypted.mjs
//
// Needs the same as e2e/smoke.mjs.
import { DatabaseSync } from 'node:sqlite';
import { randomBytes } from 'node:crypto';
import { join } from 'node:path';
import { ed25519 } from '../client/node_modules/@noble/curves/ed25519.js';
import { chromium, enter, messageRow, say, startServer, step, steps, waitFor } from './common.mjs';

const must = (ok, what) => {
  if (!ok) throw new Error(what);
};
const sign = (secret, text) => Buffer.from(ed25519.sign(new TextEncoder().encode(text), Buffer.from(secret, 'hex'))).toString('hex');
const server = startServer(['--name', 'Undertow', '--open', '--trial-encrypted-channels']);
let browser;
try {
  const claim = await waitFor('the claim link', () => server.log.match(/https?:\/\/\S+#claim=\S+/)?.[0]);
  const base = new URL(claim).origin;
  browser = await chromium.launch();
  const context = async () => {
    const c = await browser.newContext({ viewport: { width: 1280, height: 800 } });
    await c.addInitScript(() => localStorage.getItem('schatter.settings') ?? localStorage.setItem('schatter.settings', JSON.stringify({ language: 'en' })));
    c.setDefaultTimeout(15000);
    return c;
  };
  const olivia = await enter(await context(), 'Olivia', claim);

  /** What is between Mo and the server. */
  const lie = { ws: null, sent: [], got: [], change: null, inject: (f) => lie.ws.send(JSON.stringify(f)) };
  const moAt = await context();
  await moAt.routeWebSocket(/\/ws$/, (ws) => {
    const real = ws.connectToServer();
    lie.ws = ws;
    ws.onMessage((data) => {
      lie.sent.push(String(data));
      real.send(data);
    });
    real.onMessage((data) => {
      const frame = JSON.parse(data);
      lie.got.push(frame);
      const out = lie.change ? lie.change(frame) : frame;
      if (out) ws.send(JSON.stringify(out));
    });
  });
  const mo = await enter(moAt, 'Mo', `${base}/`);
  const who = (page) => page.evaluate(() => window.__schatter.identity);
  const [oliviaKey, moKey] = [await who(olivia), await who(mo)];
  const openChannel = (page) => page.getByTestId('channel-plans').click();
  const reads = (page, text) => messageRow(page, text).first().waitFor();
  const state = (is) => mo.locator(`[data-testid="encrypted-state"][data-is="${is}"]`);
  const again = async () => {
    await mo.reload();
    await mo.getByTestId('composer').or(mo.getByTestId('encrypted-state')).first().waitFor();
  };
  const letIn = async (id) => {
    await olivia.getByTestId('channel-seal').click();
    await olivia.getByTestId(`let-in-${id}`).click();
    await olivia.getByTestId('readers-in-go').click();
    await olivia.getByTestId(`reader-${id}`).waitFor();
    await olivia.getByRole('dialog').getByRole('button', { name: 'Close' }).click();
  };

  await olivia.getByRole('button', { name: 'New text channel' }).click();
  await olivia.getByTestId('channel-name-input').fill('plans');
  await olivia.getByTestId('encrypt-switch').click();
  await olivia.getByTestId('channel-create-submit').click();
  await olivia.getByTestId('encrypted-begin').waitFor();
  await letIn(moKey.pub);
  await openChannel(mo);
  await say(olivia, 'The tide turns at six.');
  await reads(mo, 'turns at six');
  await say(mo, 'Then we leave at five.');
  await reads(olivia, 'leave at five');
  const id = await mo.evaluate(() => window.__schatter.servers[0].activeChannel);
  const serverId = await mo.evaluate(() => window.__schatter.servers[0].info.id);
  step('two people read each other, with everything between Mo and the server passed on as it is');

  // ---- what was not sealed, or as something else
  const real = lie.got.findLast((f) => f.t === 'message' && f.m.channel === id && f.m.author === oliviaKey.pub).m;
  let seq = real.seq + 100;
  /** A message of Olivia's as the server would make it: with her signature, who is in league with it here. */
  const made = (content, meta, by = oliviaKey, more = {}) => {
    const [mid, ts] = [more.id ?? randomBytes(16).toString('hex'), Date.now()];
    const head = meta === undefined ? `schatter-msg-v1\n${serverId}\n${id}\n${mid}\n${ts}\n` : `schatter-msg-v2\n${serverId}\n${id}\n${mid}\n${ts}\n${meta}\n`;
    const m = { seq: seq++, id: mid, channel: id, author: by.pub, content, ts, at: ts, sig: sign(by.secret, head + content) };
    return { t: 'message', m: meta === undefined ? m : { ...m, meta } };
  };
  const shut = mo.getByTestId('sealed-shut');
  const before = await shut.count();
  lie.inject(made('words in the clear'));
  lie.inject(made('words that say they are sealed', real.meta));
  lie.inject(made('sealed for two people', JSON.stringify({ enc: 1 })));
  // Sealed by Olivia, and said again under another id, and as Mo's.
  lie.inject(made(real.content, real.meta));
  lie.inject(made(real.content, real.meta, moKey, { id: real.id }));
  await waitFor('each of them to be closed', async () => (await shut.count()) >= before + 4);
  const page = await mo.locator('main').innerText();
  for (const words of ['words in the clear', 'say they are sealed', 'sealed for two people']) must(!page.includes(words), `shown as said: ${words}`);
  must((await messageRow(mo, 'turns at six').count()) === 1, 'a sealed text is shown a second time');
  step('what was not sealed, or sealed as something else, is closed and not shown as anybody’s words');

  // ---- the server says that it is a channel like any other
  const typed = [];
  /** Types and sends, if there is a box to type in; says whether there was. */
  const tries = async (text) => {
    typed.push(text);
    const box = mo.getByTestId('composer');
    const there = await box.isVisible();
    if (there) {
      await box.fill(text);
      await box.press('Enter');
    }
    await mo.waitForTimeout(700);
    return there;
  };
  let boxes = 0;
  const plain = (c) => (c.id === id ? Object.fromEntries(Object.entries(c).filter(([k]) => k !== 'enc')) : c);
  for (const [what, change] of [
    ['is not encrypted', (f) => (f.t === 'ready' ? { ...f, channels: f.channels.map(plain) } : f.t === 'channel' ? { ...f, channel: plain(f.channel) } : f)],
    ['is not encrypted, and the server has no such channels', (f) => (f.t === 'ready' ? { ...f, channels: f.channels.map(plain), server: { ...f.server, features: f.server.features.filter((x) => x !== 'mls') } } : f.t.startsWith('mls_') ? null : f)],
    ['is a conversation', (f) => (f.t === 'ready' ? { ...f, channels: f.channels.map((c) => (c.id === id ? { ...plain(c), kind: 'dm', peer: oliviaKey.pub } : c)) } : f)],
    ['is a voice channel', (f) => (f.t === 'ready' ? { ...f, channels: f.channels.map((c) => (c.id === id ? { ...plain(c), kind: 'voice' } : c)) } : f)],
  ]) {
    lie.change = change;
    await mo.reload();
    await mo.getByTestId('user-name').or(mo.locator('main')).first().waitFor();
    await mo.waitForTimeout(500);
    const row = mo.getByTestId('channel-plans');
    if (await row.count()) await row.first().click();
    // Elsewhere it may say what it likes: only this channel's id is the promise.
    if (await mo.evaluate((id) => window.__schatter.servers[0].activeChannel === id, id)) boxes += Number(await tries(`secret while it ${what}`));
    // And past the interface: the connection itself is asked to send it.
    const text = `secret past the interface while it ${what}`;
    typed.push(text);
    await mo.evaluate(async ([id, text]) => {
      const conn = window.__schatter.servers[0];
      for (const frame of [
        { t: 'send', channel: id, id: 'message0000000000000', ts: Date.now(), content: text, sig: '' },
        { t: 'eph', channel: id, id: 'message0000000000001', ts: Date.now(), ttl: 60, content: text, sig: '' },
        { t: 'history', channel: id, q: text },
      ])
        try {
          conn.send(frame);
        } catch {
          /* stopped */
        }
      try {
        conn.sendMessage(id, text);
      } catch {
        /* said so */
      }
    }, [id, text]);
    await mo.waitForTimeout(300);
  }
  must(boxes > 0, 'there was never anything to type in: this shows nothing');
  lie.change = null;
  // What he wrote himself there is the twin: it did leave, sealed.
  must(lie.sent.some((f) => JSON.parse(f).t === 'send' && JSON.parse(f).channel === id), 'nothing of his left at all');
  const clear = () => lie.sent.filter((f) => typed.some((t) => f.includes(t)) || f.includes('leave at five'));
  must(clear().length === 0, `left in the clear: ${clear()[0]?.slice(0, 200)}`);
  const named = lie.sent.map((f) => JSON.parse(f)).filter((f) => f.channel === id && ['file_begin', 'voice_join', 'table_join', 'files_list'].includes(f.t));
  must(named.length === 0, `sent of an encrypted channel: ${named[0]?.t}`);
  step('whatever the server says the channel is, nothing typed there leaves in the clear');

  // ---- changes that are none
  await again();
  await openChannel(mo);
  await say(mo, 'Still here.');
  await reads(olivia, 'Still here.');
  const at = await mo.evaluate(() => Object.values(window.__schatter.servers[0].enc.held)[0].at);
  for (const commit of ['AAAA', '', 'not base64', 'A'.repeat(100_000)]) {
    lie.inject({ t: 'mls_commit', channel: id, generation: at.generation, epoch: at.epoch, commit });
    await state('broken').or(state('waiting')).first().waitFor();
    // While it only catches up, a text may be typed, and waits until it can be sealed.
    const broken = (await state('broken').count()) > 0;
    must(!(await tries('secret while it is broken')) || !broken, `it can be written in after ${commit.slice(0, 12)}`);
    await again();
    await openChannel(mo);
    await mo.getByTestId('composer').waitFor();
  }
  must(clear().length === 0, 'something left in the clear while it was broken');
  await say(olivia, 'And so am I.');
  await reads(mo, 'And so am I.');
  await reads(mo, 'turns at six');
  step('a change that is none closes the channel, and nothing is lost by it');

  // ---- somebody is new, and the server loses the log, again and again
  const eve = await enter(await context(), 'Eve', `${base}/`);
  const eveId = (await who(eve)).pub;
  await mo.close();
  const lose = () => {
    const db = new DatabaseSync(join(server.dataDir, 'schatter.db'));
    db.exec('PRAGMA busy_timeout = 5000; DELETE FROM mls_log');
    db.close();
  };
  await letIn(eveId);
  lose();
  const back = await moAt.newPage();
  await back.goto(`${base}/`);
  const unproven = back.locator('[data-testid="encrypted-state"][data-is="unproven"]');
  for (let round = 0; round < 3; round++) {
    await back.getByTestId('channel-plans').click();
    await unproven.waitFor();
    must((await unproven.textContent()).includes('Eve'), `round ${round}: it is not said who is new`);
    must(!(await back.getByTestId('composer').isVisible()), `round ${round}: it can be written in`);
    // The group goes on without him, and that is lost as well.
    await back.goto('about:blank');
    await olivia.getByTestId('channel-seal').click();
    await olivia.getByTestId(`reader-${eveId}`).getByTestId('keeper-toggle').click();
    await olivia.waitForTimeout(700);
    await olivia.getByRole('dialog').getByRole('button', { name: 'Close' }).click();
    lose();
    await back.goto(`${base}/`);
  }
  await back.getByTestId('channel-plans').click();
  await back.getByTestId('strangers-fine').click();
  await say(back, 'Welcome, Eve.');
  await reads(eve, 'Welcome, Eve.').catch(async () => {
    await eve.getByTestId('channel-plans').click();
    await reads(eve, 'Welcome, Eve.');
  });
  step('who is new is named as often as the log is lost, and nothing is written before a yes');

  console.log(`\n${steps.length} steps passed.`);
} catch (e) {
  console.error(`\nFAILED after: ${steps.at(-1) ?? 'nothing'}\n${e.stack}`);
  process.exitCode = 1;
} finally {
  await browser?.close();
  await server.stop();
}
