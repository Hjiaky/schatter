// fix-11: what a hostile server or member can make the web client draw (review 17).
//
// A real server, and between it and the page a stand-in for a hostile one: the frames the
// server sends are rewritten on the way (Playwright's WebSocket routing). Passes only if a
// colour that carries CSS draws nothing and fetches nothing, a direction control cannot turn a
// link around, a look-alike host is shown as the browser goes to it, and a message of marks
// makes a bounded number of elements.
//
//   node e2e/render.mjs
//
// Needs the same as e2e/smoke.mjs: `pnpm --dir client build` and `cargo build`.

import { rmSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { chromium, enter, messageRow, say, soundDir, startServer, step, steps, waitFor } from './common.mjs';

const server = startServer(['--name', 'Rewritten']);
const EVIL = 'http://evil.invalid/overlay.png';
const COLOUR = `#000; position: fixed; inset: 0; z-index: 2147483647; background-image: url(${EVIL})`;
let browser;
// What a hostile server needs to know to write a message "from" someone: the frames it has seen.
const seen = { serverId: '', me: null, last: null, commands: null };
let toPage = () => {};
// What the page sends, before the server has it: false keeps it from the server.
let fromPage = () => true;

// What a hostile server sends instead: every member wears a group whose colour carries CSS.
function hostile(text) {
  let msg;
  try {
    msg = JSON.parse(text);
  } catch {
    return text;
  }
  if (msg.t === 'ready') {
    seen.serverId = msg.server.id;
    seen.me = msg.me;
    msg.groups = [...(msg.groups ?? []), { id: 'evil', name: 'Evil', color: COLOUR }];
    for (const m of [msg.me, ...msg.members]) m.groups = [...(m.groups ?? []), 'evil'];
  }
  if (msg.t === 'message') seen.last = msg.m;
  if (msg.t === 'bot_commands' && seen.commands) msg.bots = seen.commands;
  if (msg.t === 'member' && !msg.member.gone) msg.member.groups = [...(msg.member.groups ?? []), 'evil'];
  return JSON.stringify(msg);
}

try {
  const claimLink = await waitFor('the claim link', () => server.log.match(/https?:\/\/\S+#claim=\S+/)?.[0]);
  browser = await chromium.launch();
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  await context.routeWebSocket(/\/ws/, (ws) => {
    const real = ws.connectToServer();
    toPage = (frame) => ws.send(JSON.stringify(frame));
    ws.onMessage((m) => {
      if (fromPage(m)) real.send(m);
    });
    real.onMessage((m) => ws.send(typeof m === 'string' ? hostile(m) : m));
  });
  const fetched = [];
  context.on('request', (r) => {
    if (r.url().startsWith('http://evil.invalid')) fetched.push(r.url());
  });
  const olivia = await enter(context, 'Olivia', claimLink);
  step('a page joins through a server that rewrites its frames');

  // R17-1: the colour goes nowhere but a colour.
  const swatch = olivia.locator('[data-testid^="member-"] .swatch').first();
  await swatch.waitFor({ state: 'attached', timeout: 3000 }).catch(async () => {
    await olivia.getByTestId('toggle-members').click();
    await swatch.waitFor({ state: 'attached' });
  });
  const drawn = await swatch.evaluate((el) => {
    const s = getComputedStyle(el);
    return { position: s.position, image: s.backgroundImage, width: el.getBoundingClientRect().width, style: el.getAttribute('style') ?? '' };
  });
  if (drawn.position !== 'static' || drawn.image !== 'none' || drawn.width > 100 || drawn.style.includes('url(')) {
    throw new Error(`a group colour carried CSS: ${JSON.stringify(drawn)}`);
  }
  await olivia.waitForTimeout(500);
  if (fetched.length) throw new Error(`a group colour fetched ${fetched.join(', ')}`);
  step('a group colour with `;` in it draws no overlay and fetches nothing (R17-1)');

  // R17-3, R23-3: a direction control neither enters a link nor turns one around.
  const rlo = '‮';
  await say(olivia, `see https://files.example/report${rlo}fdp.exe and ${rlo}https://evil.example/moc.knab.www//:sptth`);
  const row = messageRow(olivia, 'see https://files.example/report');
  await row.waitFor();
  const links = await row.locator('a').evaluateAll((as) => as.map((a) => ({ href: a.href, text: a.textContent, dir: a.getAttribute('dir'), bidi: getComputedStyle(a).unicodeBidi })));
  const want = [
    { href: 'https://files.example/report', text: 'https://files.example/report' },
    { href: 'https://evil.example/moc.knab.www//:sptth', text: 'https://evil.example/moc.knab.www//:sptth' },
  ];
  if (links.length !== 2 || links.some((l, i) => l.href !== want[i].href || l.text !== want[i].text || l.dir !== 'ltr' || l.bidi !== 'isolate')) {
    throw new Error(`links around direction controls: ${JSON.stringify(links)}`);
  }
  step('a direction control ends an address, and every link is drawn left to right on its own (R17-3)');

  // R17-4: a look-alike host is shown as the browser goes to it.
  await say(olivia, 'log in at https://аррӏе.com/login');
  const homograph = messageRow(olivia, 'log in at').locator('a');
  await homograph.waitFor();
  const label = await homograph.textContent();
  if (label !== 'https://xn--80ak6aa92e.com/login') throw new Error(`a Cyrillic host was shown as ${label}`);
  step('a host in look-alike letters is shown as xn--… (R17-4)');

  // R17-2: a message of marks makes a bounded number of elements.
  const marks = '||a'.repeat(1333);
  const before = await olivia.locator('[data-testid="message"]').count();
  await say(olivia, marks);
  await waitFor('the message of marks', async () => (await olivia.locator('[data-testid="message"]').count()) > before);
  const last = olivia.locator('[data-testid="message"]').last();
  const elements = await last.evaluate((el) => el.querySelectorAll('*').length);
  if (elements > 400) throw new Error(`one message of marks made ${elements} elements`);
  step(`a message of 1333 spoilers makes ${elements} elements, not thousands (R17-2)`);

  // --- panels: what a bot's message may make the page draw (docs/design/bots-proposal.md, section 12) --------------
  //
  // The server on this branch does not take a panel yet, so the frames of a panel are written here:
  // signed with Olivia's own key, as a hostile server could never do, and as a member (or a bot
  // that is one) can. The server's word on who is a bot is a `member` frame sent to the page.
  const root = join(dirname(fileURLToPath(import.meta.url)), '..', 'client', 'node_modules', '@noble', 'curves', 'ed25519.js');
  const { ed25519 } = await import(pathToFileURL(root).href);
  const secret = await olivia.evaluate(() => JSON.parse(localStorage.getItem('schatter.identity')).secret);
  const hex = (b) => Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');
  const sign = (text) => hex(ed25519.sign(new TextEncoder().encode(text), Uint8Array.from(secret.match(/../g).map((h) => parseInt(h, 16)))));
  await say(olivia, 'anchor of the panels');
  await messageRow(olivia, 'anchor of the panels').waitFor();
  await waitFor('the frame of the anchor', () => seen.last?.content === 'anchor of the panels');
  let counter = 0;
  /** A message of Olivia's with this content and meta, signed (or, with `tamper`, signed for other meta). */
  const send = (content, ui, tamper = false) => {
    const id = (++counter).toString(16).padStart(8, '0') + Date.now().toString(16).padStart(16, '0');
    const meta = JSON.stringify({ ui });
    const ts = Date.now();
    const signed = tamper ? JSON.stringify({ ui: { v: 1, blocks: [] } }) : meta;
    const payload = `schatter-msg-v2\n${seen.serverId}\n${seen.last.channel}\n${id}\n${ts}\n${signed}\n${content}`;
    toPage({ t: 'message', m: { seq: seen.last.seq + 1000 + counter, id, channel: seen.last.channel, author: seen.me.id, content, meta, ts, at: ts, sig: sign(payload) } });
    return messageRow(olivia, content);
  };
  const bot = (on) => toPage({ t: 'member', member: { ...seen.me, ...(on ? { bot: true } : { bot: undefined }) } });
  const panelsOf = (row) => row.getByTestId('panel').count();
  const panel = (...blocks) => ({ v: 1, blocks });
  const fields = { k: 'fields', rows: [['Build', '4f2a91c'], ['Tests', '212 passed']] };
  const state = { k: 'status', state: 'busy', text: 'Deploying 4f2a91c' };
  const buttons = { k: 'buttons', items: [{ id: 'deploy', label: 'Deploy' }, { id: 'rollback', label: 'Roll back', tone: 'danger' }] };
  const choice = { k: 'choice', id: 'shift', label: 'Take the shift', options: [{ id: 'a', label: 'Not me' }, { id: 'b', label: 'Morning' }] };

  // A panel by someone who is no bot is the text alone, and so is one whose signature does not hold.
  const mine = send('panel of a person', panel(fields, state, buttons, choice));
  await mine.waitFor();
  if ((await panelsOf(mine)) !== 0) throw new Error('a panel of a member who is no bot was panelsOf');
  step('a panel by someone who is no bot is not drawn: the text alone');

  // Marked a bot, the very same message is panelsOf, as the fields, the status, the buttons and the menu.
  bot(true);
  await waitFor('the panel of a bot', async () => (await panelsOf(mine)) === 1);
  const parts = await mine.evaluate((el) => {
    const q = (id) => [...el.querySelectorAll(`[data-testid="${id}"]`)];
    const buttons = q('panel-button');
    return {
      fields: q('panel-fields').length,
      rows: q('panel-fields')[0]?.querySelectorAll('dt').length,
      state: q('panel-status').map((n) => n.getAttribute('data-state')),
      groups: q('panel-buttons').length,
      ids: buttons.map((b) => b.getAttribute('data-id')),
      disabled: buttons.map((b) => [b.getAttribute('aria-disabled'), b.tabIndex]),
      choice: q('panel-choice').length,
      select: el.querySelector('[data-testid="panel-choice"] select')?.disabled,
      text: el.querySelector('.text')?.textContent,
    };
  });
  if (parts.fields !== 1 || parts.rows !== 2 || parts.state.join() !== 'busy' || parts.groups !== 1 || parts.ids.join() !== 'deploy,rollback' || parts.choice !== 1) {
    throw new Error(`a panel was panelsOf as ${JSON.stringify(parts)}`);
  }
  if (!parts.text.includes('panel of a person')) throw new Error('the text of a panel message is gone');
  // Not pressable by whoever wrote it (the server refuses a press of one's own panel), and honest
  // about it: said to be unavailable, and not a stop for Tab.
  if (parts.disabled.some(([a, t]) => a !== 'true' || t !== -1) || parts.select !== true) {
    throw new Error(`buttons that cannot be pressed are drawn as if they could: ${JSON.stringify(parts)}`);
  }
  const pressedBefore = await olivia.locator('[data-testid="message"]').count();
  await mine.getByTestId('panel-button').first().click({ force: true });
  await olivia.waitForTimeout(200);
  if ((await olivia.locator('[data-testid="message"]').count()) !== pressedBefore) throw new Error('a button that cannot be pressed did something');
  step('a bot\'s panel is drawn: fields, status with its state, buttons and a menu, none of them pressable by its own author');

  // The buttons ride the bottom edge of the row: the middle of the button is the row's end.
  const edge = await mine.evaluate((el) => {
    const row = el.getBoundingClientRect();
    const b = el.querySelector('[data-testid="panel-button"]').getBoundingClientRect();
    const h = parseFloat(getComputedStyle(el.querySelector('[data-testid="panel-button"]')).height);
    return { rideAt: b.top + b.height / 2 - row.bottom, height: h, accent: getComputedStyle(el.querySelector('[data-testid="panel-button"]')).backgroundColor };
  });
  if (Math.abs(edge.rideAt) > 2 || edge.height > 40) throw new Error(`buttons do not ride the edge of their row: ${JSON.stringify(edge)}`);
  step('buttons ride the bottom edge of their row');

  // What breaks a limit, or is a known kind in a wrong form, is not drawn at all: the text alone.
  const broken = {
    'a label of 41 characters': panel({ k: 'fields', rows: [['x'.repeat(41), 'v']] }),
    'a value of 121 characters': panel({ k: 'fields', rows: [['l', 'v'.repeat(121)]] }),
    'seven blocks': panel(...Array(7).fill(state)),
    'nine rows': panel({ k: 'fields', rows: Array.from({ length: 9 }, (_, i) => [`l${i}`, 'v']) }),
    'a row of three': panel({ k: 'fields', rows: [['a', 'b', 'c']] }),
    'a state that is none': panel({ k: 'status', state: 'running', text: 'x' }),
    'the same id twice': panel({ k: 'buttons', items: [{ id: 'a', label: 'A' }, { id: 'a', label: 'B' }] }),
    'an id with capitals': panel({ k: 'buttons', items: [{ id: 'Go', label: 'A' }] }),
    'one option': panel({ k: 'choice', id: 'c', label: 'C', options: [{ id: 'a', label: 'A' }] }),
    'an unknown key': panel({ ...state, colour: 'red' }),
    'a control character': panel({ k: 'status', state: 'idle', text: 'a\u0007b' }),
    'one good block beside a broken one': panel(state, { k: 'buttons', items: [] }),
    'another version': { v: 2, blocks: [state] },
  };
  let n = 0;
  for (const [what, ui] of Object.entries(broken)) {
    const row = send(`broken panel ${++n}`, ui);
    await row.waitFor();
    await olivia.waitForTimeout(50);
    if ((await panelsOf(row)) !== 0 || (await row.locator('.text').textContent()).trim() !== `broken panel ${n}`) throw new Error(`${what}: the panel was panelsOf, or the text was not what stands alone`);
  }
  // A panel of megabytes of meta is no message the page takes in at all (it is longer than a server takes from anyone).
  send('huge panel', panel({ k: 'fields', rows: [['l', 'v'.repeat(3_000_000)]] }));
  await olivia.waitForTimeout(500);
  if ((await olivia.locator('[data-testid="message"]', { hasText: 'huge panel' }).count()) !== 0) throw new Error('a message with megabytes of meta was shown');
  const wide = await olivia.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  if (wide > 0) throw new Error(`a panel made the page ${wide}px too wide`);
  step(`${n} panels that break a limit or are a known kind in a wrong form, are not drawn: the text alone, and one of megabytes is not shown at all`);

  // A signature that does not hold: no panel, and the page says so.
  const forged = send('forged panel', panel(state), true);
  await forged.waitFor();
  await waitFor('the check of the signature', async () => (await forged.getAttribute('data-verified')) === 'false');
  if ((await panelsOf(forged)) !== 0) throw new Error('a panel whose signature did not hold was panelsOf');
  step('a panel whose signature does not hold is not drawn');

  // Labels are text, whatever they look like: no mark, link, mention, picture or script is made from them.
  const rough = '**loud** [here](http://evil.invalid/x) http://evil.invalid/y @all <img src="http://evil.invalid/z.png" onerror="window.__panel=1"> ||hidden|| `code` :smile:';
  const plain = send('plain panel', panel(
    { k: 'fields', rows: [[rough.slice(0, 40), rough.slice(0, 120)]] },
    { k: 'status', state: 'done', text: rough.slice(0, 120) },
    { k: 'buttons', items: [{ id: 'x', label: rough.slice(0, 40) }] },
    { k: 'choice', id: 'c', label: rough.slice(0, 40), options: [{ id: 'a', label: rough.slice(0, 40) }, { id: 'b', label: '<b>b</b>' }] },
  ));
  await plain.getByTestId('panel').waitFor();
  const made = await plain.getByTestId('panel').evaluate((el) => ({
    elements: [...el.querySelectorAll('*')].map((n) => n.tagName.toLowerCase()).filter((t) => !['div', 'dl', 'dt', 'dd', 'p', 'span', 'label', 'select', 'option', 'button'].includes(t)),
    links: el.querySelectorAll('a, img, [href], [src]').length,
    text: el.querySelector('[data-testid="panel-status"] .said').textContent,
    bold: el.querySelector('b') !== null,
    script: window.__panel,
    spoiler: el.querySelectorAll('.spoiler, [data-spoiler]').length,
  }));
  await olivia.waitForTimeout(300);
  if (made.elements.length || made.links || made.bold || made.script || made.spoiler || made.text !== rough.slice(0, 120)) {
    throw new Error(`labels were read as more than text: ${JSON.stringify(made)}`);
  }
  if (fetched.length) throw new Error(`a panel fetched ${fetched.join(', ')}`);
  step('labels with marks, links, mentions and HTML are drawn as the plain text they are, and fetch nothing');

  // A kind this client does not know is left out, the rest drawn; nothing left is the text alone.
  const later = send('later panel', panel({ k: 'later', value: 3 }, state));
  await later.getByTestId('panel').waitFor();
  const kinds = await later.evaluate((el) => [...el.querySelectorAll('[data-testid^="panel-"]')].map((n) => n.getAttribute('data-testid')));
  if (kinds.join() !== 'panel-status') throw new Error(`an unknown kind was not left out: ${kinds}`);
  const nothing = send('nothing panel', panel({ k: 'later', value: 3 }, { k: 'chart' }));
  await nothing.waitFor();
  if ((await panelsOf(nothing)) !== 0) throw new Error('a panel of nothing known was panelsOf');
  step('a block of an unknown kind is left out and the rest drawn; a panel with nothing left is the text alone');

  // Buttons and reactions share the edge: with a reaction the buttons come into the row.
  // (Reactions need the server's word on the message, which this one is not in, so the row is judged without.)
  const second = send('two groups of buttons', panel(state, { k: 'buttons', items: [{ id: 'a', label: 'A' }] }, fields, { k: 'buttons', items: [{ id: 'b', label: 'B' }] }));
  await second.getByTestId('panel').waitFor();
  const groups = await second.evaluate((el) => [...el.querySelectorAll('[data-testid="panel-buttons"]')].map((g) => g.classList.contains('riding')));
  if (groups.join() !== 'false,true') throw new Error(`of two groups of buttons one rides, the last: ${groups}`);
  step('of two groups of buttons the last rides the edge');

  // --- progress and kept panels (docs/design/bots-proposal.md, section 14) ------------------------
  //
  // A progress of absurd numbers is no panel at all; a sound one with a `since` far ahead stands at
  // `at`, one from long ago at its end, and neither runs backwards nor past its end.
  const MAX_TIME = 8_640_000_000_000_000;
  const progressOf = async (row) => {
    const bar = row.getByTestId('panel-progress');
    await bar.waitFor();
    return bar.evaluate((el) => ({ at: Number(el.dataset.at), of: Number(el.dataset.of), text: el.textContent.trim(), width: el.querySelector('.fill').style.width }));
  };
  const absurd = {
    'at past of': { k: 'progress', at: 9, of: 8 },
    'of of nought': { k: 'progress', at: 0, of: 0 },
    'of past a day': { k: 'progress', at: 0, of: 86_401 },
    'of of 2^60': { k: 'progress', at: 0, of: 2 ** 60 },
    'a negative at': { k: 'progress', at: -5, of: 10 },
    'a fraction': { k: 'progress', at: 0.5, of: 10 },
    'a since before 1970': { k: 'progress', at: 0, of: 10, since: -1 },
    'a since past every date': { k: 'progress', at: 0, of: 10, since: MAX_TIME + 1 },
    'a since in words': { k: 'progress', at: 0, of: 10, since: 'now' },
    'a speed': { k: 'progress', at: 0, of: 10, speed: 1000 },
  };
  n = 0;
  for (const [what, p] of Object.entries(absurd)) {
    const row = send(`absurd progress ${++n}`, panel(state, p));
    await row.waitFor();
    await olivia.waitForTimeout(50);
    if ((await panelsOf(row)) !== 0) throw new Error(`${what}: a panel was drawn`);
  }
  const twice = send('two progress bars', panel({ k: 'progress', at: 0, of: 10 }, { k: 'progress', at: 0, of: 10 }));
  await twice.waitFor();
  if ((await panelsOf(twice)) !== 0) throw new Error('a panel with two progress blocks was drawn');
  const ahead = send('progress from far ahead', panel(state, { k: 'progress', at: 7, of: 10, since: MAX_TIME }));
  const behind = send('progress from long ago', panel(state, { k: 'progress', at: 7, of: 10, since: 0 }));
  const [a, b] = [await progressOf(ahead), await progressOf(behind)];
  await olivia.waitForTimeout(1500);
  const [a2, b2] = [await progressOf(ahead), await progressOf(behind)];
  if (a.at !== 7 || a2.at !== 7 || b.at !== 10 || b2.at !== 10 || b.width !== '100%' || !b.text.includes('0:10 / 0:10')) {
    throw new Error(`a progress from far ahead or long ago was drawn as ${JSON.stringify({ a, a2, b, b2 })}`);
  }
  const wideBars = await olivia.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  if (wideBars > 0) throw new Error(`a progress made the page ${wideBars}px too wide`);
  step(`${n + 1} progress blocks of absurd numbers are not drawn; one from far ahead stands at its start, one from long ago at its end`);

  // One clock for all of them, and none in a tab that is hidden.
  const running = send('progress that runs', panel(state, { k: 'progress', at: 0, of: 3600, since: Date.now() }));
  await progressOf(running);
  // Out of sight, nothing ticks for it (the bar from far ahead asks for no clock at all); in
  // sight, the one clock runs.
  await olivia.locator('.messages').evaluate((el) => (el.scrollTop = 0));
  await olivia.waitForTimeout(400);
  const outOfSight = await olivia.evaluate(() => document.documentElement.dataset.progressTicking);
  await running.scrollIntoViewIfNeeded();
  await waitFor('the one clock to run', async () => (await olivia.evaluate(() => document.documentElement.dataset.progressTicking)) === '1');
  const intervals = await olivia.evaluate(() => document.querySelectorAll('[data-testid="panel-progress"][data-running="true"]').length);
  await olivia.evaluate(() => {
    Object.defineProperty(document, 'visibilityState', { value: 'hidden', configurable: true });
    document.dispatchEvent(new Event('visibilitychange'));
  });
  if ((await olivia.evaluate(() => document.documentElement.dataset.progressTicking)) !== '0') throw new Error('a hidden tab still ticks for its progress bars');
  await olivia.evaluate(() => {
    delete document.visibilityState;
    document.dispatchEvent(new Event('visibilitychange'));
  });
  await waitFor('the clock to run again', async () => (await olivia.evaluate(() => document.documentElement.dataset.progressTicking)) === '1');
  if (outOfSight === '1') throw new Error('a clock ticks for progress bars none of which is in sight');
  step(`${intervals} running bars share one clock, which runs only while one is in sight and stops while the tab is hidden`);

  // What is kept: only a bot's signed message with a panel, of the channel it is kept for, at most
  // three; a longer list, a forged one, one of another channel or of a conversation draws nothing.
  const channelId = seen.last.channel;
  /** A message of Olivia's as the server would carry it, signed (or, with `tamper`, signed for other meta). */
  const signedMessage = (content, ui, tamper = false, channel = channelId) => {
    const id = (++counter).toString(16).padStart(8, '0') + Date.now().toString(16).padStart(16, '0');
    const meta = JSON.stringify({ ui });
    const ts = Date.now();
    const signed = tamper ? JSON.stringify({ ui: { v: 1, blocks: [] } }) : meta;
    const payload = `schatter-msg-v2\n${seen.serverId}\n${channel}\n${id}\n${ts}\n${signed}\n${content}`;
    return { seq: seen.last.seq + 1000 + counter, id, channel, author: seen.me.id, content, meta, ts, at: ts, sig: sign(payload) };
  };
  const keptCount = () => olivia.getByTestId('kept').count();
  const keptPanel = panel(state, { k: 'progress', at: 30, of: 200, since: Date.now() });
  const good = signedMessage('kept by a bot', keptPanel);
  const quiet = async (frame) => {
    toPage(frame);
    await olivia.waitForTimeout(300);
  };
  await quiet({ t: 'kept', channel: channelId, messages: [good, good, good, good] });
  if ((await keptCount()) !== 0) throw new Error('a list of four kept panels was drawn');
  await quiet({ t: 'kept', channel: channelId, messages: [signedMessage('forged kept', keptPanel, true)] });
  await quiet({ t: 'kept', channel: channelId, messages: [signedMessage('elsewhere kept', keptPanel, false, 'f'.repeat(24))] });
  await quiet({ t: 'kept', channel: channelId, messages: [signedMessage('kept without a panel', { v: 2, blocks: [] })] });
  await quiet({ t: 'kept', channel: 'f'.repeat(24), messages: [good] });
  if ((await keptCount()) !== 0) throw new Error('a forged kept panel, or one of another channel, was drawn');
  toPage({ t: 'kept', channel: channelId, messages: [good] });
  await olivia.locator(`[data-testid="kept"][data-id="${good.id}"] [data-testid="panel-progress"]`).waitFor();
  // Two of one bot: the first alone.
  await quiet({ t: 'kept', channel: channelId, messages: [good, signedMessage('kept twice', keptPanel)] });
  if ((await keptCount()) !== 1) throw new Error('two kept panels of one bot were drawn');
  const roughKept = signedMessage(`kept ${rough}`, panel({ k: 'status', state: 'done', text: rough.slice(0, 120) }));
  toPage({ t: 'kept', channel: channelId, messages: [roughKept] });
  await olivia.locator(`[data-testid="kept"][data-id="${roughKept.id}"]`).waitFor();
  const keptMade = await olivia.getByTestId('kept').evaluate((el) => ({
    script: window.__panel,
    imgs: el.querySelectorAll('img:not(.avatar img)').length,
    status: el.querySelector('[data-testid="panel-status"] .said').textContent,
  }));
  await olivia.waitForTimeout(300);
  if (keptMade.script || keptMade.status !== rough.slice(0, 120) || fetched.length) throw new Error(`a kept panel was read as more than text: ${JSON.stringify(keptMade)}`);
  const keptWide = await olivia.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  if (keptWide > 0) throw new Error(`a kept panel made the page ${keptWide}px too wide`);
  step('a kept list of four, a forged one, one of another channel or without a panel draws nothing; one per bot; labels stay text');

  // An edit that is not signed takes it away; so does a deletion.
  toPage({ t: 'kept', channel: channelId, messages: [good] });
  await olivia.locator(`[data-testid="kept"][data-id="${good.id}"]`).waitFor();
  toPage({ t: 'edited', channel: channelId, id: good.id, content: 'kept, edited', meta: good.meta, edit: { ts: Date.now(), sig: '00'.repeat(64) } });
  await olivia.locator('[data-testid="kept"]').waitFor({ state: 'detached' });
  toPage({ t: 'kept', channel: channelId, messages: [good] });
  await olivia.locator(`[data-testid="kept"][data-id="${good.id}"]`).waitFor();
  step('an edit nobody signed takes a kept panel away');

  // When the mark goes, the panels go, and the text stands.
  bot(false);
  await waitFor('the panels to go', async () => (await olivia.getByTestId('panel').count()) === 0);
  if (!(await mine.isVisible())) throw new Error('the message went with its panel');
  step('when a member is no longer marked a bot their panels are no longer drawn');
  if ((await olivia.getByTestId('kept').count()) !== 0) throw new Error('a kept panel stayed when its author was no longer a bot');
  step('when the mark goes, so does the kept panel');

  // --- presses: a server that answers a press with nonsense, or never (bots-proposal, section 13) ------------------
  //
  // A panel of another member, a bot, signed with a key made here. The page presses it; what it
  // sends is kept from the real server, and the stand-in answers with what no server would.
  const harbourSecret = ed25519.utils.randomSecretKey();
  const harbourId = hex(ed25519.getPublicKey(harbourSecret));
  const signAs = (text) => hex(ed25519.sign(new TextEncoder().encode(text), harbourSecret));
  toPage({ t: 'member', member: { id: harbourId, name: 'Harbour', role: 'member', online: true, bot: true } });
  const fromHarbour = (content, ui) => {
    const id = (++counter).toString(16).padStart(8, '0') + Date.now().toString(16).padStart(16, '0');
    const meta = JSON.stringify({ ui });
    const ts = Date.now();
    const payload = `schatter-msg-v2\n${seen.serverId}\n${seen.last.channel}\n${id}\n${ts}\n${meta}\n${content}`;
    toPage({ t: 'message', m: { seq: seen.last.seq + 1000 + counter, id, channel: seen.last.channel, author: harbourId, content, meta, ts, at: ts, sig: signAs(payload) } });
    return { id, row: messageRow(olivia, content) };
  };
  const presses = [];
  fromPage = (m) => {
    if (typeof m === 'string' && m.includes('"t":"press"')) {
      presses.push(JSON.parse(m));
      return false;
    }
    return true;
  };
  const { row: theirs } = fromHarbour('a bot to press', panel(state, buttons, choice));
  await theirs.getByTestId('panel').waitFor();
  const deploy = theirs.locator('[data-testid="panel-button"][data-id="deploy"]');
  if (await deploy.getAttribute('aria-disabled')) throw new Error('the panel of a bot cannot be pressed on a server that lists presses');
  const asked = Date.now();
  await deploy.click();
  await waitFor('the press to go out', () => presses.length === 1);
  const press = presses[0];
  const signedFor = `schatter-press-v1\n${seen.serverId}\n${seen.last.channel}\n${press.msg}\n${press.button}\n${press.id}\n${press.ts}`;
  if (press.button !== 'deploy' || !ed25519.verify(Uint8Array.from(press.sig.match(/../g).map((h) => parseInt(h, 16))), new TextEncoder().encode(signedFor), Uint8Array.from(seen.me.id.match(/../g).map((h) => parseInt(h, 16))))) {
    throw new Error(`the press is not signed for what it names: ${JSON.stringify(press)}`);
  }
  // Pressed: hers (the accent) and waiting; the other buttons wait too.
  const look = () =>
    theirs.evaluate((el) => [...el.querySelectorAll('[data-testid="panel-button"]')].map((b) => [b.dataset.id, b.getAttribute('aria-pressed'), b.getAttribute('aria-busy'), b.getAttribute('aria-disabled')]));
  const waiting = await look();
  if (JSON.stringify(waiting) !== JSON.stringify([['deploy', 'true', 'true', null], ['rollback', 'false', null, 'true']])) throw new Error(`a press waiting is drawn as ${JSON.stringify(waiting)}`);
  // Forced: a button that waits is said to be unavailable, and Playwright would wait with it.
  await theirs.locator('[data-testid="panel-button"][data-id="rollback"]').click({ force: true });
  await olivia.waitForTimeout(200);
  if (presses.length !== 1) throw new Error(`a second press went out while the first waited: ${JSON.stringify(presses)}`);
  // Nonsense in answer: a count that is none, an answer to another press, a frame of no shape.
  for (const nonsense of [
    { t: 'press_sent', id: press.id, to: -1 },
    { t: 'press_sent', id: press.id, to: 'nobody' },
    { t: 'press_sent', id: press.id, to: 0.5 },
    { t: 'press_sent', id: 'nopressofyours0001', to: 0 },
    { t: 'press_sent', id: press.id },
    { t: 'press', channel: seen.last.channel, msg: press.msg, button: 'deploy', id: press.id, ts: press.ts, from: seen.me.id, sig: press.sig },
  ]) {
    toPage(nonsense);
  }
  await olivia.waitForTimeout(500);
  if ((await theirs.getByTestId('panel-said').count()) || !(await theirs.locator('[aria-busy="true"]').count())) throw new Error('an answer that cannot be ended the wait');
  step('a press goes out signed for what it names, is drawn as hers and waiting, and an answer of nonsense changes nothing');
  // Never answered: after its time, it says so, and the button is as it was.
  await theirs.getByTestId('panel-said').filter({ hasText: 'No answer from Harbour.' }).waitFor({ timeout: 20000 });
  if (Date.now() - asked < 14000) throw new Error('"no answer" was said before the time was up');
  const after = await look();
  if (after.some(([, pressed, busy, disabled]) => pressed !== null || busy !== null || disabled !== null)) throw new Error(`after no answer the buttons are ${JSON.stringify(after)}`);
  step('a press nobody answers ends after its time in "No answer from Harbour."');
  // A new press takes the line of the last one away. (An edit of the bot ending a press is
  // e2e/smoke.mjs, against the example bot.)
  await theirs.locator('[data-testid="panel-button"][data-id="deploy"]').click();
  await waitFor('the second press', () => presses.length === 2);
  if (await theirs.getByTestId('panel-said').count()) throw new Error('the line of the last press stayed through a new one');
  // Not connected: said at once.
  toPage({ t: 'press_sent', id: presses[1].id, to: 0 });
  await theirs.getByTestId('panel-said').filter({ hasText: 'Harbour is not connected.' }).waitFor({ timeout: 2000 });
  // A choice presses on choosing, and its answer ends it.
  await theirs.getByTestId('panel-choice').locator('select').selectOption('b');
  await waitFor('the choice to be pressed', () => presses.length === 3 && presses[2].button === 'b');
  await theirs.locator('[data-testid="panel-choice"] select.mine').waitFor();
  toPage({ t: 'press_sent', id: presses[2].id, to: 1 });
  const { row: reply } = fromHarbour('Morning it is', panel(state));
  await reply.waitFor();
  await theirs.locator('[data-testid="panel-choice"] select.mine').waitFor({ state: 'detached' });
  if (await theirs.getByTestId('panel-said').count()) throw new Error('a reply of the bot did not end the press');
  step('a press of a bot that is not connected says so at once; a choice presses on choosing, and the bot\'s reply ends it');
  fromPage = () => true;

  // --- commands: what a bot's list and a command message may make the page draw (section 15) -----------------------
  //
  // The runner is Olivia, and so is the bot: marked by a `member` frame, signing its own list.
  // The server's answers to `bot_commands` are rewritten to carry the lists written here.
  bot(true);
  const sendMeta = (content, meta, tamper = false) => {
    const id = (++counter).toString(16).padStart(8, '0') + Date.now().toString(16).padStart(16, '0');
    const text = JSON.stringify(meta);
    const ts = Date.now();
    const payload = `schatter-msg-v2\n${seen.serverId}\n${seen.last.channel}\n${id}\n${ts}\n${tamper ? '{}' : text}\n${content}`;
    toPage({ t: 'message', m: { seq: seen.last.seq + 1000 + counter, id, channel: seen.last.channel, author: seen.me.id, content, meta: text, ts, at: ts, sig: sign(payload) } });
    return messageRow(olivia, content);
  };
  const me = seen.me.id;
  const lineOf = (id) => olivia.locator(`[data-testid="command-line"][data-id="${id}"]`);
  const ran = sendMeta('/deploy loud', { cmd: { bot: me, name: 'deploy', args: { note: rough.slice(0, 200), n: 2 } } });
  const ranLine = olivia.locator('[data-testid="command-line"]').last();
  await ranLine.waitFor();
  const ranWords = await ranLine.evaluate((el) => ({
    text: el.querySelector('.body').textContent.replace(/\s+/g, ' '),
    odd: [...el.querySelectorAll('*')].map((n) => n.tagName.toLowerCase()).filter((t) => !['div', 'p', 'span', 'time', 'button', 'svg', 'path', 'use', 'img', 'article'].includes(t)),
    links: el.querySelectorAll('a, [href]').length,
    pictures: [...el.querySelectorAll('img')].filter((i) => i.src.startsWith('http://evil')).length,
    bold: el.querySelector('b, strong, code') !== null,
    script: window.__panel,
  }));
  if (!ranWords.text.includes(`Olivia ran deploy ${rough.slice(0, 200).replace(/\s+/g, ' ')} 2`) || ranWords.odd.length || ranWords.links || ranWords.pictures || ranWords.bold || ranWords.script) {
    throw new Error(`a command's words were read as more than text: ${JSON.stringify(ranWords)}`);
  }
  if ((await ran.count()) !== 0) throw new Error('a command was drawn as a message besides its quiet line');
  if (fetched.length) throw new Error(`a command fetched ${fetched.join(', ')}`);
  step('a command is one quiet line, its words the plain text they are, fetching nothing');

  // A command that does not check out is its text alone: not signed as it stands, for nobody marked, more than cmd,
  // past a bound, of no form.
  const lines = await olivia.locator('[data-testid="command-line"]').count();
  const stranger = 'ab'.repeat(32);
  const unfit = [
    ['forged command', { cmd: { bot: me, name: 'deploy', args: {} } }, true],
    ['command for nobody marked', { cmd: { bot: stranger, name: 'deploy', args: {} } }],
    ['command with more', { cmd: { bot: me, name: 'deploy', args: {} }, at: [me] }],
    ['command of five', { cmd: { bot: me, name: 'deploy', args: { a: 1, b: 2, c: 3, d: 4, e: 5 } } }],
    ['command too long', { cmd: { bot: me, name: 'deploy', args: { a: 'x'.repeat(201) } } }],
    ['command nested', { cmd: { bot: me, name: 'deploy', args: { a: [[['x']]] } } }],
    ['command named Deploy', { cmd: { bot: me, name: 'Deploy', args: {} } }],
    ['command turned', { cmd: { bot: me, name: 'deploy', args: { a: 'x‮y' } } }],
  ];
  for (const [content, meta, tamper] of unfit) await sendMeta(content, meta, tamper).waitFor();
  if ((await olivia.locator('[data-testid="command-line"]').count()) !== lines) throw new Error('a command that does not check out was drawn as one');
  step('a command that is forged, for nobody marked, carries more, breaks a bound or has no form is its text alone');

  // The palette: only a list its bot signed, of a member marked a bot, within its bounds; every word plain text.
  const list = (commands) => JSON.stringify({ v: 1, list: commands });
  const roughList = list([
    { name: 'deploy', desc: rough.slice(0, 100), args: [{ name: 'target', kind: 'choice', need: true, options: [{ id: 'a', label: rough.slice(0, 40) }, { id: 'b', label: '<b>b</b>' }] }] },
  ]);
  const declared = (commands, by = me, sig = null) => ({ bot: by, ts: 5, commands, sig: sig ?? sign(`schatter-commands-v1\n${seen.serverId}\n5\n${commands}`) });
  seen.commands = [
    declared(roughList),
    // Forged: signed for another list.
    { ...declared(list([{ name: 'forged', desc: 'F' }])), sig: declared(roughList).sig },
    // For someone nobody marked.
    declared(list([{ name: 'stranger', desc: 'S' }]), stranger, '00'.repeat(64)),
    // Past a bound, signed.
    declared(list(Array.from({ length: 21 }, (_, i) => ({ name: `c${i}`, desc: 'D' })))),
  ];
  // Nothing a bot sends opens the composer: a list that arrives unasked opens no palette.
  toPage({ t: 'bot_commands', channel: seen.last.channel, bots: seen.commands, more: false });
  await olivia.waitForTimeout(300);
  if (await olivia.getByTestId('command-palette').count()) throw new Error('a list that came unasked opened the palette');
  await olivia.getByTestId('composer').fill('');
  await olivia.getByTestId('composer').pressSequentially('/');
  const palette = olivia.getByTestId('command-palette');
  await palette.locator('[data-testid="command-option"]').first().waitFor();
  const offered = await palette.evaluate((el) => ({
    names: [...el.querySelectorAll('[data-testid="command-option"]')].map((b) => b.dataset.name),
    desc: el.querySelector('.what')?.textContent,
    links: el.querySelectorAll('a, [href]').length,
    bold: el.querySelector('b, strong, code') !== null,
  }));
  if (offered.names.join() !== 'deploy' || offered.desc !== rough.slice(0, 100) || offered.links || offered.bold) {
    throw new Error(`the palette offered what it should not, or read it as more than text: ${JSON.stringify(offered)}`);
  }
  await olivia.keyboard.press('Enter');
  const form = olivia.getByTestId('command-form');
  await form.waitFor();
  const labels = await form.locator('option').allTextContents();
  if (!labels.includes(rough.slice(0, 40)) || !labels.includes('<b>b</b>') || (await form.locator('b').count())) throw new Error(`the options were read as more than text: ${labels}`);
  await olivia.keyboard.press('Escape');
  await form.waitFor({ state: 'detached' });
  await olivia.getByTestId('composer').fill('');
  if (fetched.length) throw new Error(`the palette fetched ${fetched.join(', ')}`);
  step('the palette offers only a list its marked bot signed, within its bounds, and draws its words as text');

  // The mark goes: the quiet line goes with it, and the text stands.
  bot(false);
  await waitFor('the quiet lines to go', async () => (await olivia.locator('[data-testid="command-line"]').count()) === 0);
  await messageRow(olivia, '/deploy loud').waitFor();
  step('when the bot is no longer marked, its commands are their text alone');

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
