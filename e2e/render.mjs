// fix-11: what a hostile server or member can make the web client draw (review 17).
//
// A real server, and between it and the page a stand-in for a hostile one: the frames the
// server sends are rewritten on the way (Playwright's WebSocket routing). Passes only if a
// colour that carries CSS draws nothing and fetches nothing, a direction control cannot turn a
// link around, a look-alike host is shown as the browser goes to it, a message of marks
// makes a bounded number of elements, and what a share is called is drawn as text or not at all.
//
//   node e2e/render.mjs
//
// Needs the same as e2e/smoke.mjs: `pnpm --dir client build` and `cargo build`.

import { rmSync } from 'node:fs';
import { chromium, enter, messageRow, say, soundDir, startServer, step, steps, waitFor } from './common.mjs';

const server = startServer(['--name', 'Rewritten']);
const EVIL = 'http://evil.invalid/overlay.png';
const COLOUR = `#000; position: fixed; inset: 0; z-index: 2147483647; background-image: url(${EVIL})`;
let browser;
// The page's end of the socket, to send it frames the server never sent; and the voice channel.
let toPage;
let lounge;

// What a hostile server sends instead: every member wears a group whose colour carries CSS.
function hostile(text) {
  let msg;
  try {
    msg = JSON.parse(text);
  } catch {
    return text;
  }
  if (msg.t === 'ready') {
    lounge = msg.channels.find((c) => c.kind === 'voice')?.id;
    msg.groups = [...(msg.groups ?? []), { id: 'evil', name: 'Evil', color: COLOUR }];
    for (const m of [msg.me, ...msg.members]) m.groups = [...(m.groups ?? []), 'evil'];
  }
  if (msg.t === 'member' && !msg.member.gone) msg.member.groups = [...(msg.member.groups ?? []), 'evil'];
  return JSON.stringify(msg);
}

try {
  const claimLink = await waitFor('the claim link', () => server.log.match(/https?:\/\/\S+#claim=\S+/)?.[0]);
  browser = await chromium.launch();
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  await context.routeWebSocket(/\/ws/, (ws) => {
    const real = ws.connectToServer();
    toPage = ws;
    ws.onMessage((m) => real.send(m));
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

  // What a share is called is its sharer's word, passed on by the server and put beside a name.
  // A member the server makes up shares a screen; the server says what it is called.
  const ghost = 'ab'.repeat(32);
  const titled = (title) => toPage.send(JSON.stringify({ t: 'voice_state', state: { user: ghost, channel: lounge, muted: false, deafened: false, screen: true, title } }));
  const listed = olivia.getByTestId(`screen-title-${ghost}`);
  toPage.send(JSON.stringify({ t: 'member', member: { id: ghost, name: 'Mallory', role: 'member', online: true } }));
  titled('Factorio');
  await listed.waitFor();
  // Markup in a title is letters: nothing is made of it, and nothing is fetched.
  const marked = `<img src=${EVIL} onerror=alert(1)>**b**`;
  titled(marked);
  await waitFor('the title with markup', async () => (await listed.textContent()).includes('<img'));
  const made = await listed.evaluate((el) => ({ text: el.textContent.replace(/[\u2068\u2069]/g, '').trim(), elements: el.querySelectorAll('*').length, hover: el.title.replace(/[\u2068\u2069]/g, '') }));
  if (made.text !== `showing: ${marked}` || made.elements || made.hover !== `Mallory is showing: ${marked}`) throw new Error(`a title with markup was drawn as ${JSON.stringify(made)}`);
  await olivia.waitForTimeout(300);
  if (fetched.length) throw new Error(`a title fetched ${fetched.join(', ')}`);
  // Written right to left it is set apart: the words before it stay in front, where they belong.
  const hebrew = 'שלום עולם!';
  titled(hebrew);
  await waitFor('the title from right to left', async () => (await listed.textContent()).includes(hebrew));
  const apart = (await listed.textContent()).trim();
  if (apart !== `showing: \u2068${hebrew}\u2069`) throw new Error(`a title from right to left is not set apart: ${JSON.stringify(apart)}`);
  // As long as a title gets, in the widest letters: cut where the row ends, the page no wider.
  titled('W'.repeat(64));
  await waitFor('the wide title', async () => (await listed.textContent()).includes('WWWW'));
  const wide = await listed.evaluate((el) => {
    const box = el.getBoundingClientRect();
    const row = el.closest('[data-testid^="voice-user-"]').getBoundingClientRect();
    return { cut: el.scrollWidth > el.clientWidth, inside: box.right <= row.right + 1 && box.left >= row.left - 1, page: document.documentElement.scrollWidth <= innerWidth };
  });
  if (!wide.cut || !wide.inside || !wide.page) throw new Error(`a wide title is not cut where its row ends: ${JSON.stringify(wide)}`);
  // What no sharer could have set is not drawn at all: turned around, more than a line, too
  // long, not text. The share is listed without a title, and the page stays as it is.
  const never = [`exe.${rlo}gpj`, 'two\nlines', `a\u2028b`, `a\u2066b`, ' padded', 'x'.repeat(65), 'y'.repeat(1 << 20), '', 7, ['Factorio'], { title: 'Factorio' }];
  for (const title of never) {
    titled('Factorio');
    await listed.waitFor();
    titled(title);
    await listed.waitFor({ state: 'detached' });
    if (!(await olivia.getByTestId(`voice-user-${ghost}`).count())) throw new Error(`a share with a title that cannot be was dropped: ${JSON.stringify(title).slice(0, 40)}`);
  }
  // Nor is a title drawn for someone who shares nothing.
  toPage.send(JSON.stringify({ t: 'voice_state', state: { user: ghost, channel: lounge, muted: false, deafened: false, screen: false, title: 'Factorio' } }));
  await olivia.waitForTimeout(300);
  if (await listed.count()) throw new Error('a title was drawn for someone who shares nothing');
  if (!(await olivia.getByTestId('composer').count())) throw new Error('the page did not live through the titles');
  step(`what a share is called is drawn as text, set apart and cut to its row; ${never.length} titles no sharer could set are not drawn`);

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
