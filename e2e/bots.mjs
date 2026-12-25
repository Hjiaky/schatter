// Bots: a real server, real browsers.
//
// The owner says that a member is a bot. From then on it is a robot everywhere, whatever picture
// it had, and the commands it offers under a message are buttons that send exactly what is on them.
//
//   node e2e/bots.mjs                run the test
//   node e2e/bots.mjs --shots DIR    also save pictures to DIR
//   node e2e/bots.mjs --theme ID     theme for the pictures
//
// Needs what e2e/smoke.mjs needs.

import { mkdirSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { chromium, enter, messageRow, say, soundDir, startServer, step, steps, waitFor } from './common.mjs';

const arg = (name) => (process.argv.includes(name) ? process.argv[process.argv.indexOf(name) + 1] : null);
const shots = arg('--shots') && resolve(arg('--shots'));
if (shots) mkdirSync(shots, { recursive: true });
const theme = arg('--theme');

const server = startServer(['--name', 'Harbour']);
let browser;
const person = async (name, url, viewport = { width: 1100, height: 760 }) => {
  const context = await browser.newContext({ viewport, deviceScaleFactor: shots ? 2 : 1, reducedMotion: 'reduce', colorScheme: 'dark' });
  if (theme) await context.addInitScript((id) => localStorage.setItem('schatter.settings', JSON.stringify({ theme: id })), theme);
  return enter(context, name, url);
};
const shot = async (page, name) => {
  if (shots) await page.screenshot({ path: join(shots, `${name}.png`) });
};
const userId = (page) => page.evaluate(() => window.__schatter.identity.pub);
/** Says something as this page's member, with commands under it, as a bot's program would. */
const offer = (page, text, cmds) =>
  page.evaluate(([text, cmds]) => {
    const conn = window.__schatter.active;
    conn.sendMessage(conn.activeChannel, text, { cmds });
  }, [text, cmds]);

// A message that says this and nothing else: the buttons under one say the same words.
const said = (page, text) => page.getByTestId('message').filter({ has: page.locator('.text').getByText(text, { exact: true }) });

try {
  const claimLink = await waitFor('the claim link', () => server.log.match(/https?:\/\/\S+#claim=\S+/)?.[0]);
  browser = await chromium.launch();
  const olivia = await person('Olivia', claimLink);
  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-invite').click();
  await olivia.getByTestId('invite-create').click();
  const invite = await waitFor('an invite link', async () => {
    const value = await olivia.getByTestId('invite-link').inputValue();
    return value.includes('#invite=') ? value : null;
  });
  await olivia.keyboard.press('Escape');
  const relay = await person('Relay', invite);
  const id = await userId(relay);

  // A person's commands are refused, and nobody is shown a button.
  await offer(relay, 'Press this', ['/status']);
  await messageRow(relay, 'Press this').locator('.flag').waitFor();
  if ((await relay.getByTestId('command').count()) !== 0) throw new Error('a person offers commands');
  await relay.evaluate(() => {
    const conn = window.__schatter.active;
    const log = conn.logs[conn.activeChannel];
    conn.discardMessage(conn.activeChannel, log.items.find((m) => m.failed).id);
  });
  step('a person cannot offer commands');

  // The owner says who is a bot.
  await olivia.getByTestId(`member-${id}`).click({ button: 'right' });
  await olivia.getByTestId('make-bot').click();
  const row = olivia.getByTestId(`member-${id}`);
  await row.locator('[data-bot] svg').waitFor();
  await relay.getByTestId(`member-${id}`).locator('[data-bot] svg').waitFor();
  if ((await olivia.locator('.members [data-bot]').count()) !== 1) throw new Error('not only the bot is a robot');
  step('the owner marks a member as a bot, and everyone sees a robot');

  // What it offers are buttons, and a press says exactly that.
  await say(olivia, 'Is anything coming in by radio?');
  await offer(relay, '**Connected.** 3 nodes in range, last `T-Deck Plus` 2 min ago.', ['/status', '/nodes', '/mute 1h', '/help']);
  const told = messageRow(olivia, 'Connected.');
  await told.getByTestId('author-bot').waitFor();
  const buttons = await told.getByTestId('command').allTextContents();
  if (JSON.stringify(buttons) !== JSON.stringify(['/status', '/nodes', '/mute 1h', '/help'])) throw new Error(`the buttons say ${JSON.stringify(buttons)}`);
  await olivia.getByTestId('composer').fill('a draft');
  await told.getByTestId('command').nth(2).dblclick();
  const pressed = said(relay, '/mute 1h');
  await waitFor('the press on the other side', async () => (await pressed.getAttribute('data-author')) === (await userId(olivia)));
  await relay.waitForTimeout(300);
  if ((await pressed.count()) !== 1) throw new Error('a double click was two presses');
  if ((await pressed.getAttribute('data-verified')) !== 'true') throw new Error('the press is not signed');
  if ((await olivia.getByTestId('composer').inputValue()) !== 'a draft') throw new Error('a press took the draft away');
  step('a press says exactly what is on the button, once, signed by whoever pressed');

  // Typing `/` lists them where the formats are; a press there writes and does not send.
  await offer(relay, 'Muted for an hour.', ['/unmute', '/status']);
  await messageRow(olivia, 'Muted for an hour.').getByTestId('command').first().waitFor();
  await shot(olivia, 'bot');
  await olivia.getByTestId('composer').fill('/');
  const line = olivia.getByTestId('command-write');
  const listed = await line.allTextContents();
  if (JSON.stringify(listed) !== JSON.stringify(['/unmute', '/status', '/nodes', '/mute 1h', '/help'])) throw new Error(`the line lists ${JSON.stringify(listed)}`);
  await shot(olivia, 'bot-typing');
  await olivia.getByTestId('composer').fill('/no');
  const sent = olivia.sent.filter((f) => f.includes('"t":"send"')).length;
  await line.click();
  if ((await olivia.getByTestId('composer').inputValue()) !== '/nodes') throw new Error('the command was not written down');
  if ((await line.count()) !== 0) throw new Error('what stands there is offered again');
  if (olivia.sent.filter((f) => f.includes('"t":"send"')).length !== sent) throw new Error('writing a command sent it');
  await olivia.getByTestId('composer').press('Enter');
  await said(relay, '/nodes').waitFor();
  step('typing / lists the commands; choosing one writes it, sending it is a step of its own');

  await olivia.getByTestId(`member-${id}`).click();
  await olivia.getByTestId('card-bot').waitFor();
  await shot(olivia, 'bot-card');
  await olivia.keyboard.press('Escape');

  // On a phone nothing is cut off or wider than the page.
  await olivia.setViewportSize({ width: 390, height: 760 });
  await shot(olivia, 'bot-phone');
  const wide = await olivia.evaluate(() => document.documentElement.scrollWidth > innerWidth);
  if (wide) throw new Error('the page is wider than a phone');
  await olivia.setViewportSize({ width: 1100, height: 760 });

  // Taken back: a person again, and the buttons go with it.
  await olivia.getByTestId(`member-${id}`).click({ button: 'right' });
  await olivia.getByTestId('remove-bot').click();
  await olivia.locator('.members [data-bot]').waitFor({ state: 'detached' });
  if ((await olivia.getByTestId('command').count()) !== 0) throw new Error('someone who is no bot still offers commands');
  step('no longer a bot: a face again, and no buttons');

  console.log(`\nAll ${steps.length} steps passed.`);
} catch (e) {
  console.error(e);
  process.exitCode = 1;
} finally {
  await browser?.close();
  server.stop();
  rmSync(soundDir, { recursive: true, force: true });
}
