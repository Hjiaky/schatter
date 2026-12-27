// The key of the desktop app's identity in the system's keyring: the real app, GNOME's real keyring
// on a session bus and in a home of their own.
//
// Passes only if the plain key goes from the disk once a start after the computer's own has opened the
// sealed one, and not before, whatever the app itself is started again; if a keyring that keeps its
// things only until then costs nobody anything; if an app that kept its key as it is moves over by itself; if a keyring that is
// locked, gone or reset leaves everything as it was, makes nobody new and says so; if the person
// gets in again by unlocking it, by an exported file, or as someone new when they ask for that; and
// if a system without a keyring keeps the key as before and says so.
//
//   xvfb-run -a node e2e/keyring.mjs
//
// Needs `pnpm --dir client build`, `npm ci` in desktop/, `dbus-daemon`, `dbus-monitor`,
// `gnome-keyring-daemon`, `gcr-prompter` and `xdotool`.
// KEYRING_SHOTS=DIR keeps pictures. Linux only; the rules without a window are
// desktop/keyring.check.mjs's.
import { spawn, spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { lockIdFile } from '../client/src/lib/idfile.ts';

const root = resolve(import.meta.dirname, '..');
const { _electron } = createRequire(import.meta.url)('playwright');
const scratch = mkdtempSync(join(tmpdir(), 'schatter-keyring-'));
const shots = process.env.KEYRING_SHOTS;
if (shots) mkdirSync(shots, { recursive: true });
const steps = [];
const step = (name) => (steps.push(name), console.log(`  ✓ ${name}`));
const must = (ok, what) => {
  if (!ok) throw new Error(what);
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function waitFor(what, fn, ms = 15_000) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(100)) {
    const v = await fn();
    if (v) return v;
  }
  throw new Error(`Timed out waiting for ${what}`);
}

// ---- a login: a bus, and on it a keyring or none

const home = join(scratch, 'home');
mkdirSync(join(home, 'run'), { recursive: true, mode: 0o700 });
// No service is started by asking for it: what is there is what this script starts.
const conf = join(scratch, 'bus.conf');
writeFileSync(
  conf,
  `<busconfig><type>session</type><listen>unix:dir=${scratch}</listen><auth>EXTERNAL</auth>
  <policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>`,
);
let login = null;
const PROMPTER = '/usr/libexec/gcr-prompter';
async function logIn(keyring) {
  logOut();
  const bus = spawn('dbus-daemon', [`--config-file=${conf}`, '--nofork', '--print-address'], { stdio: ['ignore', 'pipe', 'ignore'] });
  const address = await new Promise((yes) => bus.stdout.once('data', (d) => yes(String(d).trim())));
  login = { bus, env: { ...process.env, HOME: home, XDG_RUNTIME_DIR: join(home, 'run'), DBUS_SESSION_BUS_ADDRESS: address, XDG_CONFIG_HOME: '', XDG_DATA_HOME: '', XDG_CURRENT_DESKTOP: 'GNOME', XDG_SESSION_TYPE: 'x11', WAYLAND_DISPLAY: '', CI: '1' } };
  if (keyring === 'none') return;
  login.keyring = spawn('gnome-keyring-daemon', ['--foreground', '--components=secrets', ...(keyring === 'open' ? ['--unlock'] : [])], { env: login.env, stdio: ['pipe', 'ignore', 'ignore'] });
  login.keyring.stdin.end(keyring === 'open' ? 'a login password' : '');
  // What asks for the keyring's password: a desktop has it started when it is needed.
  if (keyring === 'shut' && existsSync(PROMPTER)) login.prompter = spawn(PROMPTER, [], { env: login.env, stdio: 'ignore' });
  await waitFor('the keyring', () => spawnSync('dbus-send', ['--session', '--print-reply', '--dest=org.freedesktop.secrets', '/org/freedesktop/secrets', 'org.freedesktop.DBus.Peer.Ping'], { env: login.env }).status === 0);
}
function logOut() {
  login?.keyring?.kill();
  login?.prompter?.kill();
  login?.bus.kill();
  login = null;
}

// ---- the app

let app = null;
/** `look`: the language and theme from the next start on; as it was without. */
async function start(profile, look = null) {
  app = await _electron.launch({
    executablePath: createRequire(join(root, 'desktop/'))('electron'),
    cwd: join(root, 'desktop'),
    args: ['.', '--ozone-platform=x11', `--user-data-dir=${join(scratch, profile)}`, ...(process.getuid() === 0 || process.env.CI ? ['--no-sandbox'] : [])],
    env: login.env,
  });
  const page = await app.firstWindow();
  page.on('pageerror', (e) => console.error('page error:', e.message));
  await page.locator('[data-testid="name-input"], [data-testid="add-server"], [data-testid="identity-locked"]').first().waitFor();
  if (look) await page.evaluate((l) => localStorage.setItem('schatter.settings', JSON.stringify({ ...JSON.parse(localStorage.getItem('schatter.settings') ?? '{}'), ...l })), look);
  return page;
}
/** Quits as a person does, and gives Chromium's storage the time it takes on the way out. */
async function quit() {
  await app.evaluate(({ session }) => session.defaultSession.flushStorageData());
  await sleep(500);
  await app.evaluate(({ app }) => app.quit()).catch(() => {});
  await app.close().catch(() => {});
  app = null;
}
/**
 * As if the computer were started anew before the app's next start: whatever was sealed was sealed
 * before that. (What is stored names the start it was made in, and this one is the only one there is.)
 */
const reboot = async (page) => {
  // The app may still be sealing (a name given is stored, and sealed, again) and would write the
  // start there is over this one.
  let [before, since] = [null, Date.now()];
  await waitFor('the app to have stored it', async () => {
    const now = await asIs(page);
    if (now !== before) [before, since] = [now, Date.now()];
    return Date.now() - since > 800;
  });
  await page.evaluate(() => {
    for (const k of Object.keys(localStorage).filter((k) => k.startsWith('schatter.identity'))) {
      const kept = JSON.parse(localStorage.getItem(k));
      if (kept.since) localStorage.setItem(k, JSON.stringify({ ...kept, since: `boot:${'0'.repeat(36)}` }));
    }
  });
};
const stored = (page) => page.evaluate(() => JSON.parse(localStorage.getItem('schatter.identity')));
const asIs = (page) => page.evaluate(() => localStorage.getItem('schatter.identity'));
/** The files of a profile in which a piece of the key can be read. */
function found(profile, secret) {
  const pieces = Array.from({ length: 50 }, (_, i) => secret.slice(i, i + 14));
  return readdirSync(join(scratch, profile), { recursive: true, withFileTypes: true })
    .filter((e) => e.isFile())
    .map((e) => join(e.parentPath, e.name))
    .filter((f) => {
      const text = readFileSync(f, 'latin1');
      return pieces.some((p) => text.includes(p) || text.includes([...p].join('\0')));
    });
}
async function settings(page) {
  await page.keyboard.press('Control+Comma');
  if (!(await page.getByTestId('keyring').count())) await page.getByTestId('settings-open').click().catch(() => {});
  await page.getByTestId('keyring').waitFor();
  return page.getByTestId('keyring').getAttribute('data-how');
}
const picture = async (page, name) => {
  if (!shots) return;
  await sleep(300);
  await page.screenshot({ path: join(shots, `${name}.png`) });
};
/** Answers the system's own question for the keyring's password, or closes it. */
async function answer(password) {
  const xdotool = (...args) => spawnSync('xdotool', args, { encoding: 'utf8' }).stdout.trim();
  const find = () => xdotool('search', '--onlyvisible', '--class', 'gcr-prompter').split('\n')[0];
  const question = await waitFor("the system's question", find);
  if (shots) spawnSync('import', ['-window', 'root', join(shots, 'system-question.png')]);
  xdotool('windowfocus', '--sync', question);
  await sleep(500);
  if (password) xdotool('type', password);
  xdotool('key', password ? 'Return' : 'Escape');
  await waitFor('its end', () => !find());
}
const why = (page) => page.getByTestId('locked-why').getAttribute('data-why');

try {
  // ---- a new identity
  await logIn('open');
  let page = await start('gus', { language: 'en', theme: 'moss-dark' });
  await page.getByTestId('name-input').fill('Gus');
  await page.getByTestId('name-submit').click();
  await waitFor('the key to be sealed', async () => (await stored(page)).sealed);
  const gus = await stored(page);
  must(gus.secret && gus.pub, 'the plain key went before the sealed one was known to last');
  must((await settings(page)) === 'boot', 'the settings do not say that it is on its way');
  await picture(page, 'settings-boot-en-light');
  await quit();
  must(found('gus', gus.secret).length, 'this script does not find a key that is there');
  page = await start('gus', { language: 'de', theme: 'moss-light' });
  await quit();
  page = await start('gus', { language: 'en', theme: 'moss-dark' });
  must((await settings(page)) === 'boot' && (await stored(page)).secret === gus.secret, 'the app started again was enough');
  await picture(page, 'settings-boot-de-light');
  await reboot(page);
  await quit();
  page = await start('gus');
  must((await settings(page)) === 'sealed', 'the settings do not say that it is sealed');
  await picture(page, 'settings-sealed-en-dark');
  let now = await stored(page);
  must(!now.secret && now.sealed && now.pub === gus.pub && now.name === 'Gus', `stored: ${JSON.stringify(now)}`);
  await quit();
  must(!found('gus', gus.secret).length, `the key can still be read in ${found('gus', gus.secret)}`);
  must(readdirSync(join(scratch, 'gus')).includes('storage.json'), 'no copy beside the storage made anew');
  page = await start('gus', { language: 'de', theme: 'moss-light' });
  must((await page.evaluate(() => JSON.parse(localStorage.getItem('schatter.settings')).theme)) === 'moss-light', 'no settings');
  await quit();
  must(!readdirSync(join(scratch, 'gus')).includes('storage.json'), 'the copy stays for ever');
  page = await start('gus');
  await settings(page);
  await picture(page, 'settings-sealed-de-light');
  // Asked first, and left alone.
  await page.getByTestId('keyring-unseal').click();
  await page.getByTestId('keyring-unseal-go').scrollIntoViewIfNeeded();
  await picture(page, 'settings-unseal-de-light');
  await page.locator('[aria-labelledby="unseal-ask"]').getByRole('button', { name: 'Abbrechen' }).click();
  must((await stored(page)).sealed, 'switched off without a word');
  await quit();
  step('a new key is sealed, and the plain one goes from the disk once the computer was started anew');

  // ---- an app from before there was a keyring in it
  const old = { secret: Buffer.from(crypto.getRandomValues(new Uint8Array(32))).toString('hex') };
  const { ed25519 } = await import('../client/node_modules/@noble/curves/ed25519.js');
  old.pub = Buffer.from(ed25519.getPublicKey(Buffer.from(old.secret, 'hex'))).toString('hex');
  page = await start('old');
  // The one it made is being sealed, and would be written over what this puts there.
  await waitFor('the new one to be sealed', async () => (await stored(page)).sealed);
  await page.evaluate((o) => (localStorage.setItem('schatter.identity', JSON.stringify({ ...o, name: 'Olivia' })), localStorage.setItem('schatter.identity.previous.aaaaaaaa', JSON.stringify({ ...o, name: 'Before' })), localStorage.setItem('schatter.note', 'kept')), old);
  await quit();
  page = await start('old');
  await waitFor('the key to be sealed', async () => (await stored(page)).sealed);
  await waitFor('the one put aside to be', () => page.evaluate(() => JSON.parse(localStorage.getItem('schatter.identity.previous.aaaaaaaa')).sealed));
  await reboot(page);
  await quit();
  page = await start('old');
  now = await stored(page);
  must(!now.secret && now.pub === old.pub && now.name === 'Olivia', `not ${old.pub}, stored: ${JSON.stringify(now)}`);
  must((await page.evaluate(() => localStorage.getItem('schatter.note'))) === 'kept', 'the rest of the storage was lost');
  await quit();
  must(!found('old', old.secret).length, `the key can still be read in ${found('old', old.secret)}`);
  step('an app that kept its key as it is moves over by itself, with what an import had put aside');

  // ---- locked: the system asks, and the app waits and says so
  await logIn('shut');
  page = await start('gus');
  await page.getByTestId('identity-locked').waitFor();
  const before = await asIs(page);
  must(['late', 'locked'].includes(await why(page)), `why: ${await why(page)}`);
  await picture(page, 'locked-late-de-light');
  await sleep(1000);
  must((await asIs(page)) === before, 'something was written over the sealed identity');
  // The person enters the password at the system's own question; the app goes on by itself.
  await answer('a login password');
  await page.getByTestId('add-server').waitFor();
  must((await stored(page)).pub === gus.pub, 'someone else came in');
  // Whoever had to enter it is offered to do without, and may leave it.
  await page.getByTestId('confirm-action').waitFor();
  await picture(page, 'offer-de-light');
  await page.keyboard.press('Escape');
  await page.getByTestId('confirm-action').waitFor({ state: 'detached' });
  must((await stored(page)).sealed, 'switched off without a word');
  await quit();
  step('a locked keyring is waited for, and its password lets the person in');

  // ---- gone
  await logIn('none');
  page = await start('gus');
  await page.getByTestId('identity-locked').waitFor();
  must((await why(page)) === 'none', `why: ${await why(page)}`);
  must((await asIs(page)) === before, 'something was written over the sealed identity');
  await picture(page, 'locked-none-de-light');
  await page.getByTestId('locked-again').click();
  await sleep(500);
  must((await why(page)) === 'none' && (await asIs(page)) === before, 'another try changed something');
  // The way in by a file: with a password, first a wrong one.
  const file = join(scratch, 'gus.schatter-identity');
  writeFileSync(file, lockIdFile({ ...gus }, 'a password of mine'));
  await page.getByTestId('locked-file-input').setInputFiles(file);
  await page.getByTestId('unlock-password').fill('not that one');
  await page.getByTestId('unlock-go').click();
  await page.getByTestId('unlock-error').waitFor();
  await picture(page, 'locked-password-de-light');
  must((await asIs(page)) === before, 'a wrong password changed something');
  await page.getByTestId('unlock-password').fill('a password of mine');
  await page.getByTestId('unlock-go').click();
  await page.getByTestId('add-server').waitFor();
  now = await stored(page);
  must(now.pub === gus.pub && now.secret === gus.secret, `stored: ${JSON.stringify(now)}`);
  must((await page.evaluate((p) => localStorage.getItem(`schatter.identity.previous.${p}`), gus.pub.slice(0, 8))) === before, 'the sealed one was not put aside');
  must((await settings(page)) === 'none', 'the settings do not say that there is no keyring');
  await picture(page, 'settings-none-de-light');
  await quit();
  step('with no keyring nothing is lost, and an exported file lets the person in');

  // ---- reset: there, and without the key
  await logIn('open');
  logOut();
  rmSync(join(home, '.local/share/keyrings'), { recursive: true });
  await logIn('open');
  page = await start('old');
  await page.getByTestId('identity-locked').waitFor();
  const sealed = await asIs(page);
  await waitFor('why', async () => (await why(page)) === 'wrong');
  await picture(page, 'locked-wrong-en-dark');
  await page.getByTestId('locked-fresh').click();
  await picture(page, 'locked-fresh-en-dark');
  must((await asIs(page)) === sealed, 'looking at the question changed something');
  await page.getByTestId('locked-fresh-go').click();
  await page.getByTestId('name-input').waitFor();
  must((await stored(page)).pub !== old.pub, 'not someone new');
  must((await page.evaluate((p) => localStorage.getItem(`schatter.identity.previous.${p}`), old.pub.slice(0, 8))) === sealed, 'the sealed one was not put aside');
  await quit();
  step('a keyring that was reset makes nobody new unless the person says so');

  // ---- locked at every start, as after a login without a password, and opened by hand
  await logIn('open');
  page = await start('mia');
  await page.getByTestId('name-input').fill('Mia');
  await page.getByTestId('name-submit').click();
  await waitFor('the key to be sealed', async () => (await stored(page)).sealed);
  await reboot(page);
  const mia = await stored(page);
  await quit();
  await logIn('shut');
  page = await start('mia');
  must((await settings(page)) === 'locked', 'the settings do not say that it is locked');
  must(await page.getByTestId('keyring-unseal').isVisible(), 'no way to switch it off');
  await page.getByTestId('keyring-unseal').scrollIntoViewIfNeeded();
  await picture(page, 'settings-locked');
  await page.getByTestId('keyring-seal').click();
  await answer(null);
  await waitFor('the button again', () => page.getByTestId('keyring-seal').isEnabled());
  must((await settings(page)) === 'locked', 'not locked any more');
  must((await asIs(page)) === JSON.stringify(mia), 'a question that was closed threw away what is sealed');
  await quit();
  page = await start('mia');
  await settings(page);
  await page.getByTestId('keyring-seal').click();
  await answer('a login password');
  await waitFor('the plain key to go', async () => !(await stored(page)).secret);
  must((await stored(page)).sealed === mia.sealed, 'sealed anew');
  must((await settings(page)) === 'next', `the settings say ${await settings(page)}`);
  await quit();
  page = await start('mia');
  must((await settings(page)) === 'sealed' && (await stored(page)).pub === mia.pub, 'not sealed for good');
  await quit();
  must(!found('mia', mia.secret).length, `the key can still be read in ${found('mia', mia.secret)}`);
  step('a keyring that is locked at every start is opened by hand, and what was sealed before counts');

  // ---- sealed, and locked at every start from then on: offered to do without, nobody is asked again
  await logIn('open');
  page = await start('lea');
  await page.getByTestId('name-input').fill('Lea');
  await page.getByTestId('name-submit').click();
  await waitFor('the key to be sealed', async () => (await stored(page)).sealed);
  const lea = await stored(page);
  await reboot(page);
  await quit();
  page = await start('lea', { language: 'en', theme: 'moss-dark' });
  must((await settings(page)) === 'sealed', 'not sealed');
  await quit();
  await logIn('shut');
  page = await start('lea');
  await answer('a login password');
  await page.getByTestId('confirm-action').waitFor();
  await picture(page, 'offer-en-dark');
  await page.getByTestId('confirm-action').click();
  await waitFor('the plain key', async () => (await stored(page)).secret === lea.secret && !(await stored(page)).sealed);
  await quit();
  await logIn('shut');
  page = await start('lea');
  must((await settings(page)) === 'off', 'the settings do not say that it is off');
  await picture(page, 'settings-off-en-dark');
  await sleep(4000);
  must(!spawnSync('xdotool', ['search', '--onlyvisible', '--class', 'gcr-prompter'], { encoding: 'utf8' }).stdout.trim(), 'the system asks all the same');
  must((await stored(page)).pub === lea.pub && !(await stored(page)).sealed, 'sealed again by itself');
  // A question that is closed does not switch it on again.
  await page.getByTestId('keyring-seal').click();
  await answer(null);
  await page.getByText('keyring is locked').waitFor();
  must((await settings(page)) === 'off' && !(await stored(page)).sealed, 'on again, and nothing was sealed');
  await quit();
  page = await start('lea');
  must((await settings(page)) === 'off', 'on again at the next start');
  // On again, on the person's word.
  await page.getByTestId('keyring-seal').click();
  await answer('a login password');
  await waitFor('the key to be sealed', async () => (await stored(page)).sealed);
  must((await settings(page)) === 'boot', 'not on its way again');
  await quit();
  step('whoever had to enter a password is offered to do without, and is not asked again');

  // ---- KDE: safeStorage goes to KWallet there, whatever the Secret Service says. It may ask for a
  // password, so nothing goes to it by itself: seen on the bus.
  await logIn('open');
  Object.assign(login.env, { XDG_CURRENT_DESKTOP: 'KDE', KDE_SESSION_VERSION: '6' });
  const bus = spawn('dbus-monitor', ['--address', login.env.DBUS_SESSION_BUS_ADDRESS], { stdio: ['ignore', 'pipe', 'ignore'] });
  let heard = '';
  bus.stdout.on('data', (d) => (heard += d));
  await waitFor('the monitor', () => heard.length > 0);
  page = await start('kai');
  await page.getByTestId('name-input').fill('Kai');
  await page.getByTestId('name-submit').click();
  must((await settings(page)) === 'asks', `the settings say ${await settings(page)}`);
  await picture(page, 'settings-kwallet');
  await sleep(2000);
  must((await stored(page)).secret && !(await stored(page)).sealed, 'sealed by itself');
  must(!/kwalletd/i.test(heard), 'KWallet was asked');
  // On the person's word it is asked. (There is none here.)
  await page.getByTestId('keyring-seal').click();
  await waitFor('KWallet to be asked', () => /org\.kde\.kwalletd6/.test(heard));
  must((await stored(page)).secret, 'the key went');
  await quit();
  bus.kill();
  step('on KDE nothing goes to KWallet but on the word of the person');

  // ---- one that keeps things only as long as somebody is logged in, and an app started twice in that
  await logIn('open');
  page = await start('ida');
  await page.getByTestId('name-input').fill('Ida');
  await page.getByTestId('name-submit').click();
  await waitFor('the key to be sealed', async () => (await stored(page)).sealed);
  const ida = await stored(page);
  await quit();
  page = await start('ida');
  await reboot(page);
  await quit();
  logOut();
  rmSync(join(home, '.local/share/keyrings'), { recursive: true });
  await logIn('open');
  page = await start('ida');
  await page.getByTestId('add-server').waitFor();
  must((await stored(page)).secret === ida.secret, 'the key went with the keyring');
  await quit();
  step('a keyring that forgets with the login costs nobody who they are');

  // ---- never had one
  await logIn('none');
  page = await start('pia');
  await page.getByTestId('name-input').fill('Pia');
  await page.getByTestId('name-submit').click();
  must((await settings(page)) === 'none', 'the settings do not say that there is no keyring');
  await picture(page, 'settings-none-en-dark');
  await quit();
  page = await start('pia');
  now = await stored(page);
  must(now.secret && !now.sealed && now.name === 'Pia', `stored: ${JSON.stringify(now)}`);
  await quit();
  step('without a keyring the key is kept as before');
  console.log(`keyring: ok, ${steps.length} steps`);
} catch (e) {
  const page = app?.windows()[0];
  if (page && shots) await page.screenshot({ path: join(shots, 'failed.png') }).catch(() => {});
  console.error(e);
  process.exitCode = 1;
} finally {
  await app?.close().catch(() => {});
  logOut();
  rmSync(scratch, { recursive: true, force: true });
}
