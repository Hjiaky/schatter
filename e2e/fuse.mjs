// Fusing ten items of one tier into one of the next: a real server, a real browser, two windows
// of the same person.
//
// What is picked lies in the crucible and nothing is asked before it is full; what comes of it is
// what the server sent, and is shown only once it has; a refusal lays everything back; and what
// another window of the same person gave away meanwhile is picked no longer.
//
//   node e2e/fuse.mjs                run the test
//   node e2e/fuse.mjs --shots DIR    also save pictures to DIR
//   node e2e/fuse.mjs --theme ID     theme for the pictures
//
// Needs what e2e/smoke.mjs needs. The items are written into the server's database: earning
// them would take days.

import { mkdirSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { chromium, enter, soundDir, startServer, step, steps, waitFor } from './common.mjs';

const arg = (name) => (process.argv.includes(name) ? process.argv[process.argv.indexOf(name) + 1] : null);
const shots = arg('--shots') && resolve(arg('--shots'));
if (shots) mkdirSync(shots, { recursive: true });
const theme = arg('--theme');

const server = startServer(['--name', 'Harbour']);
let browser;
const shot = async (page, name) => {
  if (shots) await page.screenshot({ path: join(shots, `${name}.png`) });
};
/** Runs `sql` on the server's database, as nobody but the server's operator can. */
const sql = (text, ...values) => {
  const db = new DatabaseSync(join(server.dataDir, 'schatter.db'), { timeout: 5000 });
  try {
    db.prepare(text).run(...values);
  } finally {
    db.close();
  }
};
let made = 0;
const stock = (user, tier, n) => {
  for (let i = 0; i < n; i++) {
    made += 1;
    sql('INSERT INTO items (id, user, tier, seed, heat, at) VALUES (?, ?, ?, ?, ?, ?)', made.toString(16).padStart(16, '0'), user, tier, (made * 2654435761) % 2 ** 32, (made * 137) % 1001, made);
  }
};
const crafts = (page) => page.sent.map((f) => JSON.parse(f)).filter((f) => f.t === 'case_craft');
const answers = (page) => page.received.filter((f) => f.includes('"t":"case_crafted"')).map((f) => JSON.parse(f).item);
const held = (page) => page.evaluate(() => window.__schatter.active.cases.items.map((i) => ({ id: i.id, tier: i.tier })));
const stage = (page, phase) => page.locator(`[data-testid="fuse-stage"][data-phase="${phase}"]`);
const filled = (page, n) => page.locator(`[data-testid="crucible"][data-filled="${n}"]`).waitFor();
const free = (page) => page.locator('[data-testid="item"][aria-pressed="false"]:not(:disabled)');
const open = async (page) => {
  await page.reload();
  await page.getByTestId('composer').waitFor();
  await page.getByTestId('open-collection').click();
  await page.getByTestId('collection').waitFor();
};
const TIERS = ['grey', 'green', 'blue', 'purple', 'gold'];

try {
  const claimLink = await waitFor('the claim link', () => server.log.match(/https?:\/\/\S+#claim=\S+/)?.[0]);
  browser = await chromium.launch();
  const context = await browser.newContext({ viewport: { width: 1100, height: 820 }, colorScheme: 'dark' });
  if (theme) await context.addInitScript((id) => localStorage.getItem('schatter.settings') ?? localStorage.setItem('schatter.settings', JSON.stringify({ theme: id })), theme);
  const gus = await enter(context, 'Gus', claimLink);
  const me = await gus.evaluate(() => window.__schatter.identity.pub);
  // A new server has cases off; Gus owns this one.
  await gus.evaluate(() => window.__schatter.active.setCases(true));
  await gus.waitForFunction(() => window.__schatter.active.casesOn);

  // Nine of one tier: the button is there, and says what is missing.
  stock(me, 0, 10);
  stock(me, 4, 1);
  sql('UPDATE users SET worn = ? WHERE id = ?', '1'.padStart(16, '0'), me);
  await open(gus);
  await gus.getByTestId('fuse-start').click();
  const why = await gus.getByTestId('fuse-why').innerText();
  if (!why.includes('10') || !/9\s×/.test(why)) throw new Error(`with nine it says: ${why}`);
  if (await gus.getByTestId('fuse-stage').count()) throw new Error('with nine there is something to fill');
  step('with nine of a tier that are not on the card, the button says what is missing');

  // Ten and more: the worn one cannot be picked, seven are, one goes back.
  stock(me, 0, 14);
  stock(me, 1, 10);
  await open(gus);

  // At the very bottom, and in the middle: what is picked is shown whole beside the shelf, which stays under the pointer.
  await gus.setViewportSize({ width: 1100, height: 620 });
  for (const part of [0.5, 1]) {
    const moved = await gus.getByTestId('collection').evaluate(async (el, f) => {
      const settled = () => new Promise((done) => setTimeout(done, 200));
      const around = el.closest('.scroll');
      await settled();
      if (around.scrollHeight - around.clientHeight < 100) return 'there is nothing to scroll';
      around.scrollTop = (around.scrollHeight - around.clientHeight) * f;
      await settled();
      const view = around.getBoundingClientRect();
      const at = around.scrollTop;
      const seen = [...el.querySelectorAll('[data-testid="item"][aria-pressed="false"]')].filter((i) => i.getBoundingClientRect().top >= view.top && i.getBoundingClientRect().bottom <= view.bottom);
      seen.at(-1).click();
      await settled();
      if (Math.abs(around.scrollTop - at) > 1) return `the shelf went from ${at} to ${around.scrollTop}`;
      const picked = el.querySelector('[data-testid="item-picked"]').getBoundingClientRect();
      return picked.top < view.top || picked.bottom > view.bottom ? 'what is picked is not in view' : null;
    }, part);
    if (moved) throw new Error(`an item picked ${part === 1 ? 'at the bottom' : 'halfway'}: ${moved}`);
  }
  await gus.setViewportSize({ width: 1100, height: 820 });
  step('an item picked at the bottom of the shelf is shown beside it, and the shelf stays where it is');
  await gus.getByTestId('fuse-start').click();
  await stage(gus, 'choose').waitFor();
  const grid = gus.getByTestId('items');
  if ((await grid.getAttribute('data-count')) !== '24') throw new Error('the shelf shows more than the tier that is fused');
  if (!(await gus.locator('[data-testid="item"]').first().isDisabled())) throw new Error('the item on the card can be picked');
  for (let i = 1; i <= 7; i++) {
    await free(gus).first().click();
    await filled(gus, i);
  }
  await gus.getByTestId('fuse-piece').first().click();
  await filled(gus, 6);
  await free(gus).first().press('Enter');
  await filled(gus, 7);
  if (!(await gus.getByTestId('fuse-do').isDisabled())) throw new Error('seven of ten can be fused');
  await gus.waitForTimeout(500);
  await shot(gus, 'fuse-seven');
  step('items are picked and taken out again, by the pointer and the keyboard; the one on the card is not');

  // Another window of his throws one of them away: it is picked no longer.
  const other = await context.newPage();
  other.sent = [];
  other.received = [];
  other.on('websocket', (ws) => {
    ws.on('framesent', (f) => other.sent.push(String(f.payload)));
    ws.on('framereceived', (f) => other.received.push(String(f.payload)));
  });
  await other.goto(new URL(gus.url()).origin);
  await other.getByTestId('composer').waitFor();
  await gus.bringToFront();
  const picked = await gus.getByTestId('fuse-piece').first().getAttribute('data-item');
  await other.evaluate((id) => window.__schatter.active.dropItem(id), picked);
  await filled(gus, 6);
  step('what another window gave away is picked no longer');

  // Filled up, the oldest first; one of them goes behind the server's back: refused, and all lie there again.
  await gus.getByTestId('fuse-fill').click();
  await filled(gus, 10);
  await gus.waitForTimeout(500);
  // The button that filled it has nothing left to do: whoever pressed it by the keyboard is on the one that fuses.
  if ((await gus.evaluate(() => document.activeElement?.dataset.testid)) !== 'fuse-do') throw new Error('the focus was lost when the crucible was full');
  const ten = await gus.getByTestId('fuse-piece').evaluateAll((all) => all.map((el) => el.dataset.item));
  const oldest = (await held(gus)).filter((i) => i.tier === 0).slice(1, 11).map((i) => i.id);
  if (new Set([...ten, ...oldest]).size > 11) throw new Error('it was not the oldest that were filled in');
  await shot(gus, 'fuse-full');
  sql('UPDATE items SET user = ? WHERE id = ?', 'nobody', ten[3]);
  await gus.getByTestId('fuse-do').click();
  await gus.getByTestId('fuse-refused').waitFor();
  await stage(gus, 'choose').waitFor();
  await filled(gus, 10);
  sql('UPDATE items SET user = ? WHERE id = ?', me, ten[3]);
  if (crafts(gus).length !== 1 || answers(gus).length !== 0) throw new Error('a refusal was no refusal');
  step('a refusal is said, and every piece lies where it lay');

  // Fused: what is shown is what the server sent, and both windows hold it.
  const before = await held(gus);
  // What stands round the crucible while it is filled is where it was when it is done.
  const places = () =>
    gus.evaluate(() => {
      const y = (el) => Math.round(el.getBoundingClientRect().top);
      const stage = document.querySelector('[data-testid="fuse-stage"]');
      return JSON.stringify({ tiers: y(stage.querySelector('.tiers')), recipe: y(stage.querySelector('.recipe')), buttons: y(stage.querySelector('.foot:not([inert])')), card: y(document.querySelector('[data-testid="collection-card"]')) });
    });
  const stood = await places();
  await gus.getByTestId('fuse-do').click();
  await stage(gus, 'melting').waitFor();
  if (answers(gus).length !== 1) throw new Error('it began before the server had answered');
  // Struck, it is seen in the crucible first; nothing beside it or under it tells of it before.
  await stage(gus, 'struck').waitFor();
  const told = await gus.evaluate(() => {
    const there = (id) => !!document.querySelector(`[data-testid="${id}"]`);
    return { phase: document.querySelector('[data-testid="fuse-stage"]').dataset.phase, seen: there('fuse-won'), beside: there('item-picked'), wear: there('fuse-wear'), skip: there('fuse-skip') };
  });
  if (told.phase === 'struck' && (!told.seen || told.beside || told.wear || !told.skip)) throw new Error(`told too early: ${JSON.stringify(told)}`);
  await stage(gus, 'reveal').waitFor();
  // It stands there once, large: beside the shelf it is not shown again, and on the shelf it is marked.
  await gus.locator('[data-testid="item"][aria-pressed="true"]').waitFor();
  await gus.waitForTimeout(400);
  if (await gus.getByTestId('item-picked').count()) throw new Error('what came of it is shown twice');
  if ((await places()) !== stood) throw new Error(`it moved: ${stood}, then ${await places()}`);
  const sent = answers(gus)[0];
  const shown = await gus.getByTestId('fuse-won').evaluate((el) => ({ ...el.dataset }));
  if (sent.tier !== 1 || shown.tier !== TIERS[sent.tier] || shown.seed !== sent.seed.toString(16) || Number(shown.heat) !== sent.heat / 1000) {
    throw new Error(`shown ${JSON.stringify(shown)}, sent ${JSON.stringify(sent)}`);
  }
  const asked = crafts(gus).at(-1);
  if (asked.ids.length !== 10 || Object.keys(asked).length !== 2) throw new Error(`asked: ${JSON.stringify(asked)}`);
  const after = before.filter((i) => !asked.ids.includes(i.id)).map((i) => i.id).concat(sent.id);
  for (const page of [gus, other]) {
    await page.waitForFunction((ids) => JSON.stringify(window.__schatter.active.cases.items.map((i) => i.id)) === ids, JSON.stringify(after));
  }
  if (other.received.some((f) => f.includes('"case_crafted"'))) throw new Error('the answer went to another window too');
  // It is put on the card from there; and once it stands, nothing of the scene goes on moving.
  await gus.waitForTimeout(350);
  await gus.getByTestId('fuse-wear').click();
  await gus.getByTestId('fuse-worn').waitFor();
  await gus.waitForTimeout(2500);
  const moving = await gus.evaluate(() => document.querySelector('[data-testid="fuse-stage"]').getAnimations({ subtree: true }).filter((a) => a.playState === 'running').length);
  if (moving) throw new Error(`${moving} things still move`);
  await shot(gus, 'fuse-made');
  // Dark, whatever the theme; and what is written there can be read on it.
  const lit = await gus.evaluate(() => {
    const of = (el, p) => getComputedStyle(el)[p];
    const bowl = document.querySelector('[data-testid="crucible"]');
    return { dark: of(bowl.querySelector('.dark'), 'opacity'), ink: of(bowl.querySelector('.about .hint'), 'color') };
  });
  if (lit.dark !== '1' || !/^(rgb\(255|color\(srgb 1 1 1)/.test(lit.ink)) throw new Error(`written on the night: ${JSON.stringify(lit)}`);
  // What it said it would do is done: it is not said any more, and its place is kept.
  if (await gus.getByTestId('fuse-recipe').isVisible()) throw new Error('it still says what would become of them');
  await gus.getByTestId('fuse-done').press('Enter');
  await gus.getByTestId('item-picked').waitFor();
  const led = () => gus.evaluate(() => document.activeElement?.dataset.testid === 'fuse-start');
  await waitFor('the focus on the button that led in', led, 2000);
  step('ten become one: what is shown is what the server sent, both windows hold it, and then nothing moves');

  // Skipped, and with less motion: the same end.
  stock(me, 0, 20);
  for (const calm of [false, true]) {
    await open(gus);
    await gus.evaluate((on) => (window.__schatter.settings.data.lessMotion = on), calm);
    await gus.getByTestId('fuse-start').click();
    await gus.getByTestId('fuse-fill').click();
    await filled(gus, 10);
    const n = answers(gus).length;
    await gus.getByTestId('fuse-do').click();
    if (!calm) {
      await stage(gus, 'melting').waitFor();
      await gus.waitForTimeout(450);
      await gus.getByTestId('fuse-skip').click();
    }
    await stage(gus, 'reveal').waitFor({ timeout: 1500 });
    if (answers(gus).length !== n + 1) throw new Error('not one answer');
    // "Skip" is gone; whoever was on it is on the first button that took its place.
    await waitFor('the focus', () => gus.evaluate(() => document.activeElement?.dataset.testid === 'fuse-wear'), 2000);
    await gus.waitForTimeout(400);
  }
  await gus.evaluate(() => (window.__schatter.settings.data.lessMotion = false));
  step('it can be skipped, and with less motion one picture fades into the other');

  // On to the next: the second press of a double click falls on what took the button's place, and does nothing there.
  stock(me, 0, 20);
  await open(gus);
  await gus.getByTestId('fuse-start').click();
  await gus.getByTestId('fuse-fill').click();
  await filled(gus, 10);
  await gus.getByTestId('fuse-do').click();
  await gus.getByTestId('fuse-more').waitFor();
  await gus.waitForTimeout(500);
  const again = await gus.getByTestId('fuse-more').boundingBox();
  const at = [again.x + again.width / 2, again.y + again.height / 2];
  await gus.mouse.click(...at);
  await stage(gus, 'choose').waitFor();
  await gus.waitForTimeout(80);
  const under = await gus.evaluate(([x, y]) => document.elementFromPoint(x, y)?.closest('button')?.dataset.testid, at);
  await gus.mouse.click(...at);
  for (const id of ['fuse-cancel', 'fuse-fill']) await gus.getByTestId(id).evaluate((el) => el.click());
  await gus.waitForTimeout(250);
  if (!under || !(await gus.getByTestId('fuse-stage').count())) throw new Error(`the second of two clicks fell on ${under} and left the crucible`);
  await filled(gus, 0);
  // Left by "Cancel" and by Escape, by the keyboard: on from the button that led in.
  await gus.getByTestId('fuse-cancel').press('Enter');
  await waitFor('the focus after "Cancel"', led, 2000);
  await gus.keyboard.press('Enter');
  await stage(gus, 'choose').waitFor();
  // Come in anew, nothing holds the first press up.
  await gus.getByTestId('fuse-fill').click();
  await filled(gus, 10);
  await gus.keyboard.press('Escape');
  await waitFor('the focus after Escape', led, 2000);
  step('a double click on "Fuse more" cancels nothing, and whoever leaves the crucible goes on from where they came in');

  // By the keyboard alone, and with a full crucible.
  stock(me, 0, 60);
  await open(gus);
  await gus.getByTestId('fuse-start').focus();
  await gus.keyboard.press('Enter');
  const on = () =>
    gus.evaluate(() => {
      const el = document.activeElement;
      const r = el.getBoundingClientRect();
      const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      return { id: el.dataset.testid ?? el.tagName, item: el.dataset.item, hidden: !el.contains(top), top: r.top, under: document.querySelector('[data-testid="fuse-stage"]').getBoundingClientRect().bottom };
    });
  await waitFor('the focus', async () => (await on()).id === 'fuse-fill');
  for (let i = 0; i < 26; i++) await gus.keyboard.press('Tab');
  for (let i = 0; i < 20; i++) {
    await gus.keyboard.press('Shift+Tab');
    await gus.waitForTimeout(30);
    const now = await on();
    if (now.id === 'item' && (now.hidden || now.top < now.under)) throw new Error(`the focus is behind the crucible: ${JSON.stringify(now)}`);
  }
  // Under it nothing looks out, neither above it nor beside it.
  await gus.locator('.scroll:has([data-testid="collection"])').evaluate((el) => (el.scrollTop = 300));
  await gus.waitForTimeout(100);
  const over = await gus.evaluate(() => {
    const r = document.querySelector('[data-testid="fuse-stage"]').getBoundingClientRect();
    return !document.elementFromPoint(r.left + 40, r.top - 4)?.matches('[data-testid="fuse-stage"]');
  });
  if (over) throw new Error('the shelf looks out over the crucible');
  await gus.getByTestId('fuse-fill').click();
  await filled(gus, 10);
  await gus.waitForTimeout(500);
  // One more has no place: said, also to a screen reader, and nothing else happens.
  const more = gus.locator('[data-testid="item"][aria-disabled="true"]').first();
  const said = () => gus.locator('[data-testid="fuse-stage"] [role="status"].sr').textContent();
  const first = await said();
  if (!first.includes('The crucible is full')) throw new Error(`with a full crucible it says: ${first}`);
  await more.evaluate((el) => el.click());
  await gus.waitForTimeout(100);
  if ((await said()) === first) throw new Error('an eleventh is refused in silence');
  if ((await gus.getByTestId('fuse-piece').count()) !== 10) throw new Error('an eleventh went in');
  // Taken out by the keyboard: on to the next piece, and after the last to the button that fills it.
  await gus.getByTestId('fuse-piece').nth(4).focus();
  const next = await gus.getByTestId('fuse-piece').nth(5).getAttribute('data-item');
  await gus.keyboard.press('Enter');
  await filled(gus, 9);
  if ((await on()).item !== next) throw new Error(`taken out, the focus is on ${JSON.stringify(await on())}`);
  for (let i = 8; i >= 0; i--) {
    await gus.keyboard.press('Enter');
    await filled(gus, i);
  }
  if ((await on()).id !== 'fuse-fill') throw new Error(`the last taken out, the focus is on ${JSON.stringify(await on())}`);
  // Closed while it is being filled: nothing goes on, and nothing breaks.
  const broke = [];
  gus.on('pageerror', (e) => broke.push(e.message));
  await gus.getByTestId('fuse-fill').click();
  await gus.waitForTimeout(150);
  await gus.locator('.panel header button').first().click();
  await gus.waitForTimeout(700);
  if (broke.length) throw new Error(`closed while it was filled: ${broke[0]}`);
  step('by the keyboard nothing is lost or hidden, a full crucible says so, and closing it stops what was being filled in');

  // Low windows: there the crucible goes by with the shelf, and is fetched when something happens in it.
  for (const [width, height] of [[780, 360], [320, 568], [1100, 560]]) {
    await gus.setViewportSize({ width, height });
    await gus.evaluate(() => window.__schatter.openCollection(window.__schatter.active));
    await gus.getByTestId('fuse-start').click();
    for (let i = 1; i <= 10; i++) {
      await free(gus).and(gus.locator(':not(.taken)')).first().click();
      await filled(gus, i);
    }
    const seen = () =>
      gus.evaluate(() => {
        const c = document.querySelector('[data-testid="crucible"]').getBoundingClientRect();
        const s = document.querySelector('[data-testid="crucible"]').closest('.scroll').getBoundingClientRect();
        return Math.max(0, Math.min(c.bottom, s.bottom) - Math.max(c.top, s.top)) / Math.min(c.height, s.height);
      });
    await gus.getByTestId('fuse-do').click();
    await stage(gus, 'melting').waitFor();
    await gus.waitForTimeout(600);
    const melting = await seen();
    await stage(gus, 'reveal').waitFor();
    await gus.waitForTimeout(500);
    const shown = await seen();
    if (melting < 0.95 || shown < 0.95) throw new Error(`${width}x${height}: ${melting} of the crucible is in view while it runs, ${shown} after it`);
    await shot(gus, `fuse-low-${width}`);
    await gus.keyboard.press('Escape');
    await gus.getByTestId('collection').waitFor({ state: 'detached' });
  }
  await gus.setViewportSize({ width: 1100, height: 820 });
  step('in a low window the crucible is brought into view when it runs, and stays there');

  // The connection goes while the server is waited for: the new one answers nothing, and that is said at once.
  await open(gus);
  await gus.getByTestId('fuse-start').click();
  await gus.getByTestId('fuse-fill').click();
  await filled(gus, 10);
  await gus.evaluate(() => {
    const conn = window.__schatter.active;
    const send = conn.ws.send.bind(conn.ws);
    conn.ws.send = (text) => (String(text).includes('case_craft') ? conn.ws.close() : send(text));
  });
  await gus.getByTestId('fuse-do').click();
  const asked2 = Date.now();
  await gus.getByTestId('fuse-refused').waitFor({ timeout: 8000 });
  if (Date.now() - asked2 > 8000) throw new Error('it waited for the old connection');
  await stage(gus, 'choose').waitFor();
  if ((await gus.locator('.bowl.night').count()) !== 0) throw new Error('it stays dark after a refusal');
  step('a new connection ends the waiting at once');

  // Cases switched off while something is picked: said, and nothing is asked.
  stock(me, 0, 10);
  await open(gus);
  await gus.getByTestId('fuse-start').click();
  await gus.getByTestId('fuse-fill').click();
  await filled(gus, 10);
  await gus.evaluate(() => window.__schatter.active.setCases(false));
  await gus.getByTestId('fuse-off').waitFor();
  if (!(await gus.getByTestId('fuse-do').isDisabled())) throw new Error('with cases off it can be done');
  await gus.keyboard.press('Escape');
  await gus.getByTestId('fuse-stage').waitFor({ state: 'detached' });
  await gus.getByTestId('collection').waitFor();
  await gus.getByTestId('fuse-start').click();
  await gus.getByTestId('fuse-why').waitFor();
  step('with cases off it says so; Escape leaves the crucible first and the collection stays');

  console.log(`\nAll ${steps.length} steps passed.`);
} catch (error) {
  console.error(`\nFAILED after "${steps.at(-1) ?? 'start'}":\n${error.stack ?? error}`);
  console.error(`\n--- server log ---\n${server.log}`);
  process.exitCode = 1;
} finally {
  await browser?.close();
  await server.stop();
  rmSync(soundDir, { recursive: true, force: true });
}
