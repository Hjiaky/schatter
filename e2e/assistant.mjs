// The assistant (`bots/assistant`) in the real web client, against a fake model on this machine:
// named in a channel, its answer arrives by edits under a panel that is busy, then done with
// what it read. With a directory as its first argument it takes two pictures there (mid-stream,
// done). Needs `pnpm --dir client build` and `cargo build`.

import { spawn } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { askForHandle, chromium, enter, say, startServer, waitFor } from './common.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const out = process.argv[2];
const colorScheme = process.env.SCHATTER_THEME === 'dark' ? 'dark' : 'light';

// A model that streams the words of an answer, a few a second, OpenAI-style.
const ANSWER =
  'Two things are still open.\n\nWho has the key to the shed: nobody answered Mei on Tuesday.\n\n' +
  'Whether the long table fits through the gate: Gus said he would measure it.';
const model = createServer((req, res) => {
  let body = '';
  req.on('data', (d) => (body += d));
  req.on('end', async () => {
    res.writeHead(200, { 'Content-Type': 'text/event-stream' });
    for (const word of ANSWER.split(/(?<= )/)) {
      if (res.destroyed) return;
      res.write(`data: ${JSON.stringify({ choices: [{ index: 0, delta: { content: word }, finish_reason: null }] })}\n\n`);
      await new Promise((r) => setTimeout(r, 180));
    }
    res.write(`data: ${JSON.stringify({ choices: [{ index: 0, delta: {}, finish_reason: 'stop' }] })}\n\n`);
    res.end('data: [DONE]\n\n');
  });
});
await new Promise((r) => model.listen(0, '127.0.0.1', r));
const modelPort = model.address().port;

const server = startServer(['--name', 'Garden club']);
const dir = mkdtempSync(join(tmpdir(), 'schatter-assistant-look-'));
let browser;
let bot;
try {
  const claimLink = await waitFor('the claim link', () => server.log.match(/https?:\/\/\S+#claim=\S+/)?.[0]);
  browser = await chromium.launch();
  const context = await browser.newContext({
    viewport: { width: 1100, height: 760 },
    colorScheme,
    deviceScaleFactor: 2,
    reducedMotion: 'reduce',
  });
  await askForHandle(context);
  const olivia = await enter(context, 'Olivia', claimLink);

  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-invite').click();
  await olivia.getByTestId('invite-uses').selectOption('1');
  await olivia.getByTestId('invite-create').click();
  const link = await waitFor('an invite', async () => {
    const value = await olivia.getByTestId('invite-link').inputValue();
    return value.includes('#invite=') ? value : null;
  });
  await olivia.keyboard.press('Escape');
  const code = decodeURIComponent(link.split('#invite=')[1].split('&')[0]);

  const config = join(dir, 'wren.toml');
  writeFileSync(
    config,
    `note = "Answers are made on this machine"\n[model]\nkind = "openai"\nurl = "http://127.0.0.1:${modelPort}/v1"\nmodel = "local"\n[answer]\nedit_every_ms = 1000\n`,
  );
  const binary = ['release', 'debug'].map((p) => join(root, 'target', p, 'schatter-assistant')).find(existsSync);
  let log = '';
  bot = spawn(binary, ['--server', `http://127.0.0.1:${server.port}`, '--key', join(dir, 'wren.key'), '--invite', code, '--name', 'Wren', '--config', config], {
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  bot.stderr.on('data', (d) => (log += d));
  const wren = await waitFor('the bot to join', () =>
    olivia.evaluate(() => Object.values(window.__schatter.active.members).find((m) => m.name === 'Wren' && m.online)?.id ?? null),
  );
  await olivia.getByTestId(`member-${wren}`).click({ button: 'right' });
  await olivia.locator(`[data-testid="person-menu"][data-user="${wren}"]`).getByTestId('make-bot').click();
  await olivia.locator(`[data-testid="member-${wren}"] .avatar.bot`).waitFor();

  for (const text of [
    'Saturday: we start at ten.',
    'Mei asked on Tuesday who has the key to the shed.',
    'Gus will measure the long table.',
  ]) {
    await say(olivia, text);
    await olivia.waitForTimeout(400);
  }
  await olivia.getByTestId('composer').pressSequentially('@Wre');
  await olivia.getByTestId('mention-list').getByText('@Wren').waitFor();
  await olivia.getByTestId('composer').press('Enter');
  await olivia.getByTestId('composer').pressSequentially('what is still open for Saturday?');
  await olivia.getByTestId('composer').press('Enter');

  const row = olivia.locator(`[data-testid="message"][data-author="${wren}"]`).last();
  const panel = row.getByTestId('panel');
  await panel.locator('[data-testid="panel-status"][data-state="busy"]').waitFor();
  await waitFor('words to arrive', async () => ((await row.innerText()).includes('nobody answered') ? true : null), 30000);
  if (out) await olivia.screenshot({ path: join(out, `assistant-writing-${colorScheme}.png`) });
  await panel.locator('[data-testid="panel-status"][data-state="done"]').waitFor({ timeout: 30000 });
  const fields = await panel.getByTestId('panel-fields').innerText();
  if (!/4 messages of #general/.test(fields) || !/Since/.test(fields)) throw new Error(`what was read: ${fields}`);
  if (out) await olivia.screenshot({ path: join(out, `assistant-done-${colorScheme}.png`) });
  console.log('the assistant answered in the web client, by edits, and said what it read');
  console.log(fields.replace(/\n/g, ' | '));
} catch (error) {
  console.error(error);
  console.error(server.log);
  process.exitCode = 1;
} finally {
  bot?.kill();
  await browser?.close();
  server.stop();
  model.close();
  rmSync(dir, { recursive: true, force: true });
}
