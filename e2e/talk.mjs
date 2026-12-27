// The key to talk while another program is in front, in the desktop app: a real server, the real
// app in a call, a terminal in front of it, and someone in a browser who listens.
//
// Passes only if the key held in the terminal is heard by the others and typed in the terminal
// all the same; if it is let go of when the key is, when the window comes to the front, when the
// call ends and when the switch is turned off, and does not talk on in either window; if nothing
// is heard while the switch is off; and if a Wayland desktop's portal (a stand-in, on a session
// bus of its own) is asked for the key and heard. The settings say how it stands.
//
//   xvfb-run -a -s "-screen 0 1600x1000x24" sh -c 'openbox & sleep 1; node e2e/talk.mjs'
//
// Needs the same as e2e/smoke.mjs, `npm ci` in desktop/, and an X display with a window manager,
// `xdotool` and `xterm`. TALK_SHOTS=DIR keeps pictures of the settings. Linux only; the rules of
// it, without a window, are desktop/talk.check.mjs's.
import { spawn, spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { sentence } from '../client/scripts/sounds.mjs';
import { startBus } from '../desktop/talk.standin.mjs';
import { chromium, connected, enter, loudness, microphone, soundDir, startServer, step, steps, waitFor } from './common.mjs';

const root = resolve(import.meta.dirname, '..');
const { _electron } = createRequire(import.meta.url)('playwright');
const speech = microphone('speech.wav', sentence(-26, 1, 0.2).samples);
const scratch = mkdtempSync(join(tmpdir(), 'schatter-talk-'));
const shots = process.env.TALK_SHOTS;
if (shots) mkdirSync(shots, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const xdotool = (...args) => {
  const r = spawnSync('xdotool', args, { encoding: 'utf8' });
  if (r.error || r.status) throw new Error(`xdotool ${args.join(' ')}: ${r.error ?? r.stderr}`);
  return r.stdout.trim();
};

const server = startServer(['--name', 'Quay']);
let browser;
let app;
let bus;
let game;

/** The app with a profile of its own, in the call; `env` over what it starts with. */
async function start(name, invite, env, settings) {
  app = await _electron.launch({
    executablePath: createRequire(join(root, 'desktop/'))('electron'),
    cwd: join(root, 'desktop'),
    // The window is an X11 one whatever the session is said to be.
    args: ['.', '--ozone-platform=x11', `--user-data-dir=${join(scratch, name)}`, ...speech, ...(process.getuid() === 0 || process.env.CI ? ['--no-sandbox'] : [])],
    env: { ...process.env, CI: '1', WAYLAND_DISPLAY: '', ...env },
  });
  const page = await app.firstWindow();
  await page.addInitScript(() => (window.__schatterTest = true));
  await page.evaluate((s) => localStorage.setItem('schatter.settings', JSON.stringify(s)), { mode: 'ptt', theme: 'moss-dark', language: 'en', ...settings });
  await page.reload();
  await page.getByTestId('name-input').fill(name);
  await page.getByTestId('name-submit').click();
  await page.getByTestId('add-server').click();
  await page.getByTestId('add-server-input').fill(invite);
  await page.getByTestId('add-server-submit').click();
  await page.getByTestId('composer').waitFor();
  await page.getByTestId('channel-Lounge').dblclick();
  await connected(page);
  return page;
}
const talk = (page) => page.evaluate(() => ({ ...window.__schatter.voice.pttElsewhere, here: window.__schatter.voice.pttDown }));
const toFront = () => app.evaluate(({ BrowserWindow }) => (BrowserWindow.getAllWindows()[0].show(), BrowserWindow.getAllWindows()[0].focus()));
const inFront = () => app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].isFocused());
const gameToFront = async () => {
  xdotool('search', '--sync', '--name', '^The game$', 'windowactivate', '--sync');
  await waitFor('the terminal in front', async () => !(await inFront()));
};
const typed = () => (existsSync(join(scratch, 'typed')) ? readFileSync(join(scratch, 'typed'), 'latin1') : '');

try {
  const claim = await waitFor('the claim link', () => server.log.match(/https?:\/\/\S+#claim=\S+/)?.[0]);
  browser = await chromium.launch({ args: speech });
  const olivia = await enter(await browser.newContext(), 'Olivia', claim);
  await olivia.getByTestId('server-menu').click();
  await olivia.getByTestId('menu-invite').click();
  await olivia.getByTestId('invite-uses').selectOption('0');
  await olivia.getByTestId('invite-create').click();
  const invite = await waitFor('an invite link', async () => {
    const v = await olivia.getByTestId('invite-link').inputValue();
    return v.includes('#invite=') ? v : null;
  });
  await olivia.keyboard.press('Escape');
  await olivia.getByTestId('channel-Lounge').dblclick();
  await connected(olivia);

  spawnSync('setxkbmap', ['us']);
  game = spawn('xterm', ['-T', 'The game', '-geometry', '60x10+900+700', '-e', 'sh', '-c', `stty raw -echo; cat > '${join(scratch, 'typed')}'`], { stdio: 'ignore' });

  // ---- X11: the key is looked at
  let gus = await start('Gus', invite, { XDG_SESSION_TYPE: 'x11', DBUS_SESSION_BUS_ADDRESS: 'unix:path=/nowhere' }, { pttKey: 'KeyV' });
  const gusId = await gus.evaluate(() => window.__schatter.active.me.id);
  const loud = async (id) => (await loudness(olivia, id, 1200)) ?? 0;
  const talks = async (id, why) => {
    const at = await loud(id);
    if (!(at > 0.003)) throw new Error(`${why}: not heard (${at})`);
  };
  const silent = async (id, why) => {
    // What was on its way when the key was let go of is still played.
    await sleep(900);
    const at = await loud(id);
    if (at > 0.0005) throw new Error(`${why}: heard (${at})`);
  };

  await gameToFront();
  xdotool('keydown', 'v');
  await silent(gusId, 'the switch is off');
  xdotool('keyup', 'v');
  if (!typed().includes('v')) throw new Error('the terminal got no key');
  step('off, as it is at first, the key held in another program does nothing');

  await toFront();
  await gus.getByTestId('open-settings').click();
  await gus.getByTestId('settings-tab-voice').click();
  const box = gus.getByTestId('ptt-elsewhere');
  await box.waitFor();
  if (await box.isChecked()) throw new Error('switched on without being asked');
  if (!(await gus.getByTestId('ptt-elsewhere-says').innerText()).includes('only this one key')) throw new Error('what is looked at is not said');
  if (await gus.getByTestId('ptt-elsewhere-writes').count()) throw new Error('a warning for a switch that is off');
  await box.check();
  await gus.getByTestId('ptt-elsewhere-writes').waitFor();
  const shoot = async (page, name) => {
    if (!shots) return;
    await page.getByTestId('ptt-elsewhere').scrollIntoViewIfNeeded();
    await page.screenshot({ path: join(shots, `${name}.png`) });
  };
  const look = (page, over) => page.evaluate((o) => (Object.assign(window.__schatter.settings.data, o), window.__schatter.settings.save()), over);
  const size = (w, h) => app.evaluate(({ BrowserWindow }, [w, h]) => BrowserWindow.getAllWindows()[0].setContentSize(w, h), [w, h]);
  await shoot(gus, 'desktop-x11-en-dark');
  await look(gus, { theme: 'paper', language: 'de' });
  await shoot(gus, 'desktop-x11-de-light');
  await size(420, 760);
  await shoot(gus, 'desktop-x11-de-light-narrow');
  await size(1100, 760);
  await look(gus, { theme: 'moss-dark', language: 'en', pttKey: 'F8' });
  await gus.getByTestId('ptt-elsewhere-writes').waitFor({ state: 'detached' });
  await shoot(gus, 'desktop-x11-en-dark-f8');
  await look(gus, { pttKey: 'Lang9' });
  await gus.getByTestId('ptt-elsewhere-refused').waitFor();
  await shoot(gus, 'desktop-x11-en-dark-no-such-key');
  await look(gus, { pttKey: 'KeyV' });
  await gus.getByTestId('ptt-elsewhere-refused').waitFor({ state: 'detached' });
  await gus.keyboard.press('Escape');
  step('the settings say what is looked at, warn of a key that writes, and tell a key that cannot be heard');

  await gameToFront();
  await waitFor('the key looked at', async () => (await talk(gus)).state === 'on');
  await silent(gusId, 'no key held');
  const before = typed().length;
  xdotool('keydown', 'v');
  await waitFor('the key', async () => (await talk(gus)).held);
  await talks(gusId, 'held in the terminal');
  if (typed().length === before) throw new Error('the terminal did not get the key');
  xdotool('keyup', 'v');
  await waitFor('the key let go', async () => !(await talk(gus)).held);
  await silent(gusId, 'let go');
  xdotool('keydown', 'x');
  await silent(gusId, 'another key');
  xdotool('keyup', 'x');
  step('held in the terminal the key talks, the terminal gets it, and let go of it is silent');

  // The window comes to the front with the key held, and goes again.
  xdotool('keydown', 'v');
  await waitFor('the key', async () => (await talk(gus)).held);
  await toFront();
  await waitFor('let go', async () => !(await talk(gus)).held);
  await gus.evaluate(() => document.activeElement?.blur());
  await sleep(300);
  xdotool('keyup', 'v');
  await silent(gusId, 'the window in front');
  xdotool('keydown', 'v');
  await waitFor("the window's own key", async () => (await talk(gus)).here);
  await gameToFront();
  // Playwright has every page think that it keeps the focus: the page is told what it would hear.
  await gus.evaluate(() => window.dispatchEvent(new Event('blur')));
  await waitFor('let go of in the window', async () => !(await talk(gus)).here);
  await silent(gusId, 'held since before the terminal was in front');
  if ((await talk(gus)).held) throw new Error('a key held in the window talks on in the terminal');
  xdotool('keyup', 'v');
  await sleep(100);
  step('a key held while the window comes or goes is let go of, and has to be pressed anew');

  // It is hidden to the tray: the same as any other program in front.
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0].hide());
  xdotool('keydown', 'v');
  await waitFor('the key, hidden', async () => (await talk(gus)).held);
  await talks(gusId, 'the window hidden');
  // The switch, then the call: each ends it with the key held.
  await look(gus, { pttElsewhere: false });
  await waitFor('let go with the switch', async () => !(await talk(gus)).held);
  await silent(gusId, 'the switch turned off');
  await look(gus, { pttElsewhere: true });
  xdotool('keyup', 'v');
  await waitFor('looked at again', async () => (await talk(gus)).state === 'on');
  await sleep(100);
  xdotool('keydown', 'v');
  await waitFor('the key', async () => (await talk(gus)).held);
  // A call that failed stays in the panel until it is put away, and nobody hears anyone in it.
  await gus.evaluate(() => (window.__schatter.voice.status = 'failed'));
  await waitFor('nothing looks at the key for a call that failed', async () => (await talk(gus)).state === 'off');
  xdotool('keyup', 'v');
  await gus.evaluate(() => (window.__schatter.voice.status = 'connected'));
  await waitFor('looked at again', async () => (await talk(gus)).state === 'on');
  await sleep(100);
  xdotool('keydown', 'v');
  await waitFor('the key', async () => (await talk(gus)).held);
  await gus.evaluate(() => window.__schatter.voice.leave());
  await waitFor('let go with the call', async () => {
    const t = await talk(gus);
    return !t.held && t.state === 'off';
  });
  xdotool('keyup', 'v');
  step('hidden to the tray it is heard as well; the switch turned off and the call left end it with the key held');
  await app.close();

  // ---- Wayland: the desktop says it
  bus = await startBus();
  gus = await start('Ada', invite, { XDG_SESSION_TYPE: 'wayland', ...bus.env }, { pttKey: 'Backquote', pttElsewhere: true });
  const adaId = await gus.evaluate(() => window.__schatter.active.me.id);
  await waitFor('the key', async () => (await talk(gus)).state === 'on');
  if (bus.asked[0]?.wish !== 'grave' || !bus.apps.includes('schatter-desktop')) throw new Error(`asked for ${JSON.stringify(bus.asked)} as ${bus.apps}`);
  await toFront();
  await gus.getByTestId('open-settings').click();
  await gus.getByTestId('settings-tab-voice').click();
  if (!(await gus.getByTestId('ptt-elsewhere-key').innerText()).includes('F9')) throw new Error("the desktop's key is not said");
  // It keeps the key from our own text fields too: nothing is said of writing there.
  const says = await gus.getByTestId('mode-says').innerText();
  if (!says.includes('whichever program') || says.includes('text field')) throw new Error(`the settings say of the key: ${says}`);
  // And it took another key than the one on the button, which is not said to be the one.
  if (!says.includes('named below') || (await gus.getByTestId('ptt-elsewhere-writes').count())) throw new Error(`the settings say of another key: ${says}`);
  await shoot(gus, 'desktop-wayland-en-dark');
  await look(gus, { language: 'de', theme: 'paper' });
  await shoot(gus, 'desktop-wayland-de-light');
  await gus.keyboard.press('Escape');
  await gameToFront();
  bus.key(true);
  await waitFor('held', async () => (await talk(gus)).held);
  await sleep(2000);
  await talks(adaId, 'the desktop says it is held');
  bus.key(false);
  await waitFor('let go', async () => !(await talk(gus)).held);
  await silent(adaId, 'the desktop says it was let go');
  // The app's main process falls silent with the key held: the page lets go by itself.
  bus.key(true);
  await waitFor('held', async () => (await talk(gus)).held);
  await app.evaluate(({ BrowserWindow }) => (BrowserWindow.getAllWindows()[0].webContents.send = () => {}));
  await waitFor('let go without a word', async () => !(await talk(gus)).held, 5000);
  await silent(adaId, 'nothing said any more');
  step("a Wayland desktop's portal is asked for the key and heard, and silence is a key let go");
  await app.close();

  bus.stop();
  bus = await startBus({ there: false });
  gus = await start('Eve', invite, { XDG_SESSION_TYPE: 'wayland', ...bus.env }, { pttKey: 'Backquote', pttElsewhere: true });
  await gus.getByTestId('open-settings').click();
  await gus.getByTestId('settings-tab-voice').click();
  const none = gus.getByTestId('ptt-elsewhere');
  await none.waitFor();
  if (!(await none.isDisabled()) || (await none.isChecked())) throw new Error('a switch that does nothing can be turned');
  if (!(await gus.getByTestId('ptt-elsewhere-says').innerText()).includes('GlobalShortcuts')) throw new Error('why it cannot is not said');
  await shoot(gus, 'desktop-wayland-none-en-dark');
  await look(gus, { language: 'de', theme: 'paper' });
  await shoot(gus, 'desktop-wayland-none-de-light');
  step('a desktop without the portal: the switch is off and says why');

  console.log(`\nAll ${steps.length} steps passed.`);
} catch (error) {
  console.error(`\nFAILED after "${steps.at(-1) ?? 'start'}":\n${error.stack ?? error}`);
  process.exitCode = 1;
} finally {
  await app?.close().catch(() => {});
  await browser?.close();
  game?.kill();
  bus?.stop();
  server.stop();
  rmSync(soundDir, { recursive: true, force: true });
  rmSync(scratch, { recursive: true, force: true });
}
