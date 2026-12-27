// Identity files in the browser, with a password on them and without: a real server and the real
// client.
//
// Passes only if an exported file opens with its password in another browser, at the first start,
// in the settings and dropped on the window, and with no other password; if the page goes on being
// drawn while the key is worked out, and that takes no longer than a person waits; if a file that
// asks for too much work, or is of a later version, is refused at once; and if a file without a
// password is still written and read.
//
//   node e2e/identity.mjs
//
// Needs the same as e2e/smoke.mjs. IDENTITY_SHOTS=DIR keeps pictures.
import { mkdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { lockIdFile } from '../client/src/lib/idfile.ts';
import { askForHandle, chromium, enter, startServer, step, steps, waitFor } from './common.mjs';

const shots = process.env.IDENTITY_SHOTS;
if (shots) mkdirSync(shots, { recursive: true });
const PASSWORD = 'a password of mine';
const must = (ok, what) => {
  if (!ok) throw new Error(what);
};
const asFile = (text) => ({ name: 'me.schatter-identity', mimeType: 'application/json', buffer: Buffer.from(text) });
const picture = async (page, name) => {
  if (!shots) return;
  await page.waitForTimeout(300);
  await page.screenshot({ path: join(shots, `${name}.png`) });
};

const server = startServer(['--name', 'Quay']);
let browser;
try {
  const claim = await waitFor('the claim link', () => server.log.match(/https?:\/\/\S+#claim=\S+/)?.[0]);
  const base = new URL(claim).origin;
  browser = await chromium.launch();
  const context = (look = {}, more = {}) =>
    browser.newContext(more).then(async (c) => {
      await c.addInitScript((l) => localStorage.getItem('schatter.settings') ?? localStorage.setItem('schatter.settings', JSON.stringify(l)), { theme: 'moss-dark', language: 'en', ...look });
      return c;
    });
  const olivia = await enter(await context(), 'Olivia', claim);
  const me = (page) => page.evaluate(() => window.__schatter.identity.pub);
  const oliviaId = await me(olivia);

  // ---- out
  const openSettings = async (page) => {
    await page.evaluate(() => (window.__schatter.dialog = { kind: 'settings' }));
    await page.getByTestId('identity-export').waitFor();
  };
  await openSettings(olivia);
  await olivia.getByTestId('identity-export').click();
  await picture(olivia, 'export-en-dark');
  must(await olivia.getByTestId('export-protect').isChecked(), 'a password is not what is suggested');
  const refused = async (one, two, words) => {
    await olivia.getByTestId('export-password').fill(one);
    await olivia.getByTestId('export-again').fill(two);
    await olivia.getByTestId('export-save').click();
    must((await olivia.getByTestId('export-error').textContent()).includes(words), `no word on ${words}`);
  };
  await refused('short', 'short', 'at least 8');
  await refused('x'.repeat(300), 'x'.repeat(300), 'at most 256');
  await refused(PASSWORD, `${PASSWORD}.`, 'not the same');
  await picture(olivia, 'export-differs-en-dark');
  const exported = async (page) => {
    const [download] = await Promise.all([page.waitForEvent('download'), page.getByTestId('export-save').click()]);
    must(/^schatter-[0-9a-f]{8}\.schatter-identity$/.test(download.suggestedFilename()), download.suggestedFilename());
    return readFileSync(await download.path(), 'utf8');
  };
  await olivia.getByTestId('export-again').fill(PASSWORD);
  // How long it takes, and the longest the page stood still meanwhile.
  await olivia.evaluate(() => {
    let last = performance.now();
    window.__gap = 0;
    const look = () => {
      window.__gap = Math.max(window.__gap, performance.now() - last);
      last = performance.now();
      requestAnimationFrame(look);
    };
    look();
  });
  const from = Date.now();
  const locked = await exported(olivia);
  const took = Date.now() - from;
  const gap = await olivia.evaluate(() => Math.round(window.__gap));
  const secret = await olivia.evaluate(() => window.__schatter.identity.secret);
  const { v, pub, kdf } = JSON.parse(locked);
  must(v === 2 && pub === oliviaId && kdf.m === 65536 && !locked.includes(secret), locked);
  must(took < 15_000, `locking took ${took} ms`);
  must(gap < 500, `the page stood still for ${gap} ms`);
  must((await olivia.getByTestId('identity-export-form').count()) === 0, 'the form stays');
  step(`a file goes out under a password (${took} ms, the page still for ${gap} ms at most)`);
  await olivia.getByTestId('identity-export').click();
  await olivia.getByTestId('export-protect').uncheck();
  await picture(olivia, 'export-open-en-dark');
  const open = await exported(olivia);
  must(JSON.parse(open).v === 1 && JSON.parse(open).secret === secret, open);
  step('and without one where that is wanted');

  // ---- in, at the first start
  const fresh = async (look, more) => {
    const c = await context(look, more);
    await askForHandle(c);
    const page = await c.newPage();
    await page.goto(base);
    await page.getByTestId('welcome-file').waitFor();
    return page;
  };
  const second = await fresh({ theme: 'moss-light', language: 'de' });
  const made = await me(second);
  await second.getByTestId('welcome-identity-file').setInputFiles(asFile(locked));
  await second.getByTestId('unlock-password').waitFor();
  await picture(second, 'welcome-password-de-light');
  await second.getByTestId('unlock-password').fill('not that one');
  await second.getByTestId('unlock-go').click();
  await second.getByTestId('unlock-error').waitFor();
  await picture(second, 'welcome-wrong-de-light');
  must((await me(second)) === made, 'a wrong password changed who one is');
  // The same letters, typed as another keyboard would.
  await second.getByTestId('unlock-password').fill('ａ password of mine');
  await second.getByTestId('unlock-go').click();
  await second.getByTestId('composer').waitFor();
  must((await me(second)) === oliviaId, 'not who was in the file');
  step('it is taken at the first start, with its password and no other');

  // ---- in, where someone is already: in the settings, and dropped on the window
  const third = await fresh({ theme: 'moss-light', language: 'de' }, { viewport: { width: 390, height: 780 } });
  await third.getByTestId('name-input').fill('Gus');
  await third.getByTestId('name-submit').click();
  const gus = await me(third);
  await openSettings(third);
  await third.getByTestId('identity-file').setInputFiles(asFile(locked));
  await third.getByTestId('unlock-password').scrollIntoViewIfNeeded();
  await picture(third, 'settings-password-de-light-narrow');
  await third.getByTestId('unlock-password').fill(PASSWORD);
  await third.getByTestId('unlock-password').press('Enter');
  await third.getByTestId('identity-replace').waitFor();
  must((await me(third)) === gus, 'taken without asking');
  await picture(third, 'settings-replace-de-light-narrow');
  await third.keyboard.press('Escape');
  await third.evaluate((text) => {
    const data = new DataTransfer();
    data.items.add(new File([text], 'holiday.png'));
    window.dispatchEvent(new DragEvent('drop', { dataTransfer: data, bubbles: true, cancelable: true }));
  }, locked);
  await third.getByTestId('unlock-password').fill(PASSWORD);
  await picture(third, 'dropped-password-de-light-narrow');
  await third.getByTestId('unlock-go').click();
  await third.getByTestId('confirm-action').waitFor();
  // "Export first" comes back to the question.
  await third.getByRole('button', { name: 'Zuerst exportieren' }).click();
  await picture(third, 'export-first-de-light-narrow');
  await third.getByTestId('export-protect').uncheck();
  must(JSON.parse(await exported(third)).name === 'Gus', 'not the identity in use');
  await third.getByTestId('confirm-action').click();
  await waitFor('Olivia', async () => (await me(third)) === oliviaId);
  step('in the settings and dropped on the window it asks for the password, and then whether to replace');

  // ---- what a file may not ask
  const file = JSON.parse(locked);
  await openSettings(third);
  const error = async (text, words) => {
    const at = Date.now();
    await third.getByTestId('identity-file').setInputFiles(asFile(text));
    await third.getByText(words).waitFor();
    must(Date.now() - at < 3000, 'refused, but not at once');
    must((await third.getByTestId('unlock-password').count()) === 0, 'asked for a password');
  };
  await error(JSON.stringify({ ...file, kdf: { ...kdf, m: 4 * 1024 * 1024 } }), 'Die Identitätsdatei ist beschädigt.');
  await error(JSON.stringify({ ...file, v: 3 }), 'aus einer neueren Version');
  await error(JSON.stringify({ ...file, kdf: { alg: 'keyring', service: 'secret-service', entry: '00' } }), 'auf dem Computer öffnen, auf dem sie entstanden ist');
  // One that costs all a file may: the page goes on, and leaving it ends the work.
  const dear = lockIdFile({ secret: '5a'.repeat(32), pub: oliviaId, name: 'Dear' }, PASSWORD, { cost: { m: 256 * 1024, t: 2, p: 1 } });
  await third.getByTestId('identity-file').setInputFiles(asFile(dear.replace('"t": 2', '"t": 10')));
  await third.getByTestId('unlock-password').fill(PASSWORD);
  await third.getByTestId('unlock-go').click();
  await waitFor('the work', () => third.workers().length === 1);
  await third.getByTestId('identity-unlock-form').getByRole('button', { name: 'Abbrechen' }).click();
  await waitFor('its end', () => third.workers().length === 0, 3000);
  step('a file that asks too much, of a later version or sealed by a keyring is refused, and work can be left');

  // ---- no room: who one is stays, picture and all, and it is said
  const full = (page) =>
    page.evaluate(() => {
      const { setItem } = Storage.prototype;
      Storage.prototype.setItem = function (key, value) {
        if (key.startsWith('schatter.identity')) throw new DOMException('full', 'QuotaExceededError');
        setItem.call(this, key, value);
      };
      window.__schatter.avatar = 'data:image/png;base64,AAAA';
    });
  const other = JSON.stringify({ type: 'schatter-identity', v: 1, secret: '5a'.repeat(32), name: 'Pia' });
  await full(third);
  await third.getByTestId('identity-file').setInputFiles(asFile(other));
  await third.getByTestId('identity-replace').click();
  await third.getByText('Das ließ sich hier nicht speichern').waitFor();
  await third.getByText('Das ließ sich hier nicht speichern').scrollIntoViewIfNeeded();
  await picture(third, 'settings-no-room-de-light-narrow');
  must((await third.evaluate(() => window.__schatter.avatar)) === 'data:image/png;base64,AAAA', 'the picture went');
  must((await me(third)) === oliviaId, 'someone else, who is not stored');
  must((await third.evaluate(() => JSON.parse(localStorage.getItem('schatter.identity')).pub)) === oliviaId, 'not stored any more');
  const fourth = await fresh({});
  const nobody = await me(fourth);
  await full(fourth);
  await fourth.getByTestId('welcome-identity-file').setInputFiles(asFile(other));
  await fourth.getByText('That could not be stored here').waitFor();
  must((await me(fourth)) === nobody, 'someone who is not stored');
  step('without room for it nobody is replaced, and it is said');

  // A name there is no room for holds, and it is said that it does not last.
  const told = async (page, words) => {
    await page.getByText(words).waitFor();
    await page.getByTestId('confirm-action').click();
  };
  await third.evaluate(() => window.__schatter.setName('Olivia Neu'));
  await third.getByText('Für deinen neuen Namen ist kein Platz').waitFor();
  await picture(third, 'name-no-room-de-light-narrow');
  await told(third, 'Für deinen neuen Namen ist kein Platz');
  await third.getByTestId('identity-export').waitFor(); // the settings are back
  must((await third.evaluate(() => window.__schatter.identity.name)) === 'Olivia Neu', 'the name does not hold');
  // One that does not read and cannot be put aside stays, whoever one is meanwhile.
  const torn = '{"secret":"5a5a';
  const fifth = await context({});
  await askForHandle(fifth);
  await fifth.addInitScript((torn) => {
    if (!localStorage.getItem('schatter.identity')) localStorage.setItem('schatter.identity', torn);
    const { setItem } = Storage.prototype;
    Storage.prototype.setItem = function (key, value) {
      if (key.startsWith('schatter.identity')) throw new DOMException('full', 'QuotaExceededError');
      setItem.call(this, key, value);
    };
  }, torn);
  const held = await fifth.newPage();
  await held.goto(base);
  await held.getByText('no room to put it aside').waitFor();
  await picture(held, 'held-en-dark');
  await told(held, 'no room to put it aside');
  await held.getByTestId('name-input').fill('Neu');
  await held.getByTestId('name-submit').click();
  await told(held, 'no room left to store your new name');
  must((await held.evaluate(() => localStorage.getItem('schatter.identity'))) === torn, 'written over');
  step('a name without room is said to be lost, and an identity that does not read stays without room to put it aside');

  // ---- a browser that lets nothing be stored: whoever one takes one is, for this session
  const without = async (more) => {
    const c = await context({}, more);
    await askForHandle(c);
    await c.addInitScript(() =>
      Object.defineProperty(window, 'localStorage', {
        get() {
          throw new DOMException('blocked', 'SecurityError');
        },
      }),
    );
    const page = await c.newPage();
    await page.goto(base);
    await page.getByTestId('welcome-file').waitFor();
    return page;
  };
  const session = 'does not let Schatter store anything';
  const pia = await without();
  await pia.getByTestId('welcome-identity-file').setInputFiles(asFile(other));
  await pia.getByText(session).waitFor();
  await picture(pia, 'session-en-light');
  await told(pia, session);
  const first = await me(pia);
  must((await pia.evaluate(() => window.__schatter.identity.name)) === 'Pia', 'not taken at the first start');
  const named = (name, byte) => JSON.stringify({ type: 'schatter-identity', v: 1, secret: byte.repeat(32), name });
  await openSettings(pia);
  await pia.getByTestId('identity-file').setInputFiles(asFile(named('Gus', '3c')));
  await pia.getByTestId('identity-replace').click();
  await told(pia, session);
  must((await pia.evaluate(() => window.__schatter.identity.name)) === 'Gus' && (await me(pia)) !== first, 'not taken in the settings');
  await pia.keyboard.press('Escape');
  await pia.evaluate((text) => {
    const data = new DataTransfer();
    data.items.add(new File([text], 'me.schatter-identity'));
    window.dispatchEvent(new DragEvent('drop', { dataTransfer: data, bubbles: true, cancelable: true }));
  }, named('Ida', '77'));
  await pia.getByTestId('confirm-action').click();
  await told(pia, session);
  must((await pia.evaluate(() => window.__schatter.identity.name)) === 'Ida', 'not taken where it was dropped');
  step('where nothing can be stored an identity is taken for the session on every way, and that is said');

  // ---- what goes wrong before there is an app is said, not an empty window
  const broken = await (await context({ language: 'de', theme: 'moss-light' })).newPage();
  await broken.route(/\/assets\/App-[^/]*\.js/, (r) => r.abort());
  await broken.goto(base);
  await broken.getByTestId('not-started').waitFor();
  must((await broken.getByTestId('not-started').textContent()).includes('Schatter konnte nicht starten'), 'not in the language chosen');
  await picture(broken, 'not-started-de-light');
  await broken.unroute(/\/assets\/App-[^/]*\.js/);
  await broken.getByTestId('not-started').getByRole('button').click();
  await broken.getByTestId('name-input').waitFor();
  step('an app that does not load says so, and can be tried again');

  // ---- the desktop app's window while the keyring does not answer: one waits, however often it is asked
  const shut = await context({ theme: 'moss-dark' });
  await shut.addInitScript(() => {
    localStorage.setItem('schatter.identity', JSON.stringify({ sealed: 'djEx', pub: 'ab'.repeat(32), name: 'Mo' }));
    window.__asked = { now: 0, most: 0 };
    window.schatterDesktop = {
      unseal: async () => {
        window.__asked.most = Math.max(window.__asked.most, ++window.__asked.now);
        await new Promise((r) => setTimeout(r, 300));
        window.__asked.now--;
        return { why: 'late' };
      },
    };
  });
  const waits = await shut.newPage();
  await waits.goto(base);
  for (let i = 0; i < 5; i++) await waits.getByTestId('locked-again').click();
  await waits.waitForTimeout(1000);
  // The one that waits, and the one just asked for.
  const { most } = await waits.evaluate(() => window.__asked);
  must(most > 0 && most <= 2, `${most} at once`);
  step('a keyring that does not answer is waited for once, however often it is tried again');
  console.log(`identity: ok, ${steps.length} steps`);
} catch (e) {
  console.error(e);
  console.error(server.log.split('\n').slice(-5).join('\n'));
  process.exitCode = 1;
} finally {
  await browser?.close();
  server.stop();
}
