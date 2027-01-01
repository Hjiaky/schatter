// What counts as looked at, and the list of servers two tabs share: two real servers, and one
// person on both.
//
//   pnpm --dir client build && cargo build
//   node e2e/views.mjs

import { askForHandle, chromium, startServer, step, steps, waitFor } from './common.mjs';

const servers = [startServer(['--name', 'Harbour', '--open']), startServer(['--name', 'Quay', '--open'])];
const [harbour, quay] = servers.map((s) => `http://127.0.0.1:${s.port}`);
let browser;

async function someone(name) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  await askForHandle(context);
  const page = await context.newPage();
  page.on('pageerror', (e) => {
    throw new Error(`[${name}] page error: ${e.message}`);
  });
  await page.goto(harbour);
  await page.getByTestId('name-input').fill(name);
  await page.getByTestId('name-submit').click();
  await page.getByTestId('composer').waitFor();
  return page;
}
async function write(page, text) {
  await page.getByTestId('composer').fill(text);
  await page.getByTestId('composer').press('Enter');
}
/** What waits for Bob on Harbour in the channel, and what is on his list. */
const waiting = (page, channel) =>
  page.evaluate(
    ([base, id]) => {
      const app = window.__schatter;
      const conn = app.servers.find((s) => s.base === base);
      return { mentions: conn.mentions[id] ?? 0, unread: conn.isUnread(conn.channel(id)), bell: app.inbox.unread };
    },
    [harbour, channel],
  );
const missed = { mentions: 1, unread: true, bell: 1 };
const read = { mentions: 0, unread: false, bell: 0 };
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

try {
  await Promise.all(servers.map((s) => waitFor('a server', () => /claim=/.test(s.log))));
  browser = await chromium.launch();
  const olivia = await someone('Olivia');
  const bob = await someone('Bob');
  const who = (page) => page.evaluate(() => window.__schatter.active.me.id);
  const [oliviaId, bobId] = [await who(olivia), await who(bob)];
  const general = await bob.evaluate(() => window.__schatter.active.activeChannel);

  // A conversation both know, read by Bob.
  await olivia.evaluate((id) => window.__schatter.active.openDm(id), bobId);
  await waitFor('the conversation', () => olivia.evaluate(() => window.__schatter.inView?.channel.kind === 'dm'));
  await write(olivia, 'hi');
  await waitFor('the conversation at Bob', () => bob.evaluate((id) => !!window.__schatter.active.dmWith(id), oliviaId));
  const talk = await bob.evaluate((id) => {
    const conn = window.__schatter.active;
    conn.openDm(id);
    return conn.dmWith(id).id;
  }, oliviaId);
  await waitFor('it to be read', async () => same(await waiting(bob, talk), read));

  // Bob goes to the other server; something new comes; he comes back to the first one's channels.
  await bob.evaluate((base) => window.__schatter.addServer(base), quay);
  await bob.evaluate((base) => window.__schatter.openServer(base), quay);
  await write(olivia, 'are you there? urgent');
  await waitFor('the message to wait', async () => same(await waiting(bob, talk), missed));
  await bob.evaluate((base) => window.__schatter.openServer(base), harbour);
  await waitFor('the channels', () => bob.evaluate((id) => window.__schatter.inView?.channel.id === id, general));
  await bob.waitForTimeout(700);
  if (!same(await waiting(bob, talk), missed)) throw new Error(`going back to the server read it: ${JSON.stringify(await waiting(bob, talk))}`);
  await bob.evaluate((id) => window.__schatter.active.openDm(id), oliviaId);
  await waitFor('it to be read', async () => same(await waiting(bob, talk), read));
  step('a direct message is read when it is seen, not when its server is gone to');

  // The direct messages without a conversation, while #general is what was open before.
  await bob.evaluate((id) => {
    const app = window.__schatter;
    app.selectChannel(app.active, id);
    app.dmView = true;
  }, general);
  await olivia.evaluate(([id, bobId]) => {
    const app = window.__schatter;
    app.selectChannel(app.active, id);
    app.active.sendMessage(id, `<@${bobId}> look`, { at: [bobId] });
  }, [general, bobId]);
  await waitFor('the mention to wait', async () => same(await waiting(bob, general), missed));
  await bob.waitForTimeout(700);
  if (!same(await waiting(bob, general), missed)) throw new Error('a mention nobody saw was read');
  // Its entry on the list leads out of the direct messages and to it.
  await bob.evaluate(() => {
    const app = window.__schatter;
    app.openEntry(app.inbox.entries.find((e) => !e.read));
  });
  await waitFor('the channel', () => bob.evaluate((id) => window.__schatter.inView?.channel.id === id, general));
  await waitFor('it to be read', async () => same(await waiting(bob, general), read));
  step('a mention behind the direct messages waits, and is read once it is gone to');

  // Two tabs: what one adds or removes, the other leaves so.
  const kept = () => bob.evaluate(() => JSON.parse(localStorage.getItem('schatter.servers')).map((s) => s.base));
  await bob.evaluate((base) => window.__schatter.removeServer(base), quay);
  const second = await bob.context().newPage();
  await second.goto(harbour);
  await second.getByTestId('composer').waitFor();
  const again = () => second.evaluate(() => window.__schatter.hooks.onInfo(window.__schatter.active));
  await bob.evaluate((base) => window.__schatter.addServer(base), quay);
  await again();
  if (!same(await kept(), [harbour, quay])) throw new Error(`the second tab wrote ${await kept()}`);
  const third = await bob.context().newPage();
  await third.goto(harbour);
  await waitFor('both servers', () => third.evaluate(() => window.__schatter?.servers.filter((s) => s.status === 'ready').length === 2));
  await bob.evaluate((base) => window.__schatter.removeServer(base), quay);
  await third.evaluate(() => window.__schatter.servers.forEach((s) => window.__schatter.hooks.onInfo(s)));
  if (!same(await kept(), [harbour])) throw new Error(`a server taken off the list is back: ${await kept()}`);
  step('a server added or removed in one tab stays so when another hears from its servers');

  console.log(`\nAll ${steps.length} steps passed.`);
} catch (error) {
  console.error(`\nFAILED after "${steps.at(-1) ?? 'start'}":\n${error.stack ?? error}`);
  process.exitCode = 1;
} finally {
  await browser?.close();
  for (const s of servers) s.stop();
}
