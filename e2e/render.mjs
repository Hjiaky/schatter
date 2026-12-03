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
import { chromium, enter, messageRow, say, soundDir, startServer, step, steps, waitFor } from './common.mjs';

const server = startServer(['--name', 'Rewritten']);
const EVIL = 'http://evil.invalid/overlay.png';
const COLOUR = `#000; position: fixed; inset: 0; z-index: 2147483647; background-image: url(${EVIL})`;
let browser;

// What a hostile server sends instead: every member wears a group whose colour carries CSS.
function hostile(text) {
  let msg;
  try {
    msg = JSON.parse(text);
  } catch {
    return text;
  }
  if (msg.t === 'ready') {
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
