// Notifications with no client open (Web Push): a real server, a real browser, no push service.
//
// The browser's own subscription is stood in for (it would be made at Google), and what a push
// service would deliver is handed to the worker by the browser's debugger. What the server sends
// a push service, and to whom, is in server/tests/protocol.rs. Nobody here is written to while
// they are away: the server would go and tell the real service.
//
//   node e2e/push.mjs
//
// Needs what e2e/smoke.mjs needs.

import { rmSync } from 'node:fs';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { chromium, enter, soundDir, startServer, step, steps, waitFor } from './common.mjs';

let server;
let browser;
const claimed = () => waitFor('the claim link', () => server.log.match(/https?:\/\/\S+#claim=\S+/)?.[0]);
const subs = () => {
  const db = new DatabaseSync(join(server.dataDir, 'schatter.db'), { readOnly: true });
  const rows = db.prepare('SELECT endpoint FROM push_subs').all();
  db.close();
  return rows.map((r) => r.endpoint);
};
const registered = (page) => page.evaluate(async () => (await navigator.serviceWorker.getRegistrations()).map((r) => r.scope));
const messages = async (page) => {
  await page.getByTestId('open-settings').click();
  await page.getByTestId('settings-tab-messages').click();
  await page.getByTestId('notifications-toggle').waitFor();
};
// What a browser with a push service would answer, with a key that is one.
const standIn = () => {
  const b64 = (b) => btoa(String.fromCharCode(...new Uint8Array(b))).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  // One for every page of this browser, as the real one is.
  const load = () => {
    const kept = JSON.parse(localStorage.getItem('e2e.sub') ?? 'null');
    return (
      kept && {
        endpoint: kept.endpoint,
        options: { applicationServerKey: Uint8Array.from(kept.key).buffer },
        toJSON: () => ({ keys: kept.keys }),
        unsubscribe: async () => (localStorage.removeItem('e2e.sub'), true),
      }
    );
  };
  window.__refuse = false;
  PushManager.prototype.getSubscription = async () => load();
  PushManager.prototype.subscribe = async ({ applicationServerKey }) => {
    const pair = await crypto.subtle.generateKey({ name: 'ECDH', namedCurve: 'P-256' }, true, ['deriveBits']);
    const p256dh = b64(await crypto.subtle.exportKey('raw', pair.publicKey));
    const host = window.__refuse ? 'push.evil.example' : 'fcm.googleapis.com';
    const kept = {
      endpoint: `https://${host}/fcm/send/${crypto.randomUUID()}`,
      key: [...atob(applicationServerKey.replace(/-/g, '+').replace(/_/g, '/'))].map((c) => c.charCodeAt(0)),
      keys: { p256dh, auth: b64(crypto.getRandomValues(new Uint8Array(16))) },
    };
    if (!localStorage.getItem('e2e.sub')) localStorage.setItem('e2e.sub', JSON.stringify(kept));
    return load();
  };
};

try {
  // The whole browser: the headless shell the other tests run in never allows a notification.
  browser = await chromium.launch({ channel: 'chromium' });

  server = startServer(['--name', 'Quiet Harbour']);
  {
    const context = await browser.newContext({ permissions: ['notifications'] });
    const page = await enter(context, 'Olivia', await claimed());
    await messages(page);
    if (await page.getByTestId('push-toggle').count()) throw new Error('offered by a server without --web-push');
    if (await page.locator('link[rel=manifest]').count()) throw new Error('a manifest without --web-push');
    await page.getByTestId('notifications-toggle').check();
    if ((await registered(page)).length) throw new Error('a worker without --web-push');
    await context.close();
  }
  await server.stop();
  step('without --web-push: not offered, no manifest, no worker');

  server = startServer(['--name', 'Harbour', '--web-push']);
  const context = await browser.newContext({ permissions: ['notifications'] });
  await context.addInitScript(standIn);
  const page = await enter(context, 'Olivia', await claimed());
  const base = new URL(page.url()).origin;
  const manifest = await (await fetch(base + (await page.locator('link[rel=manifest]').getAttribute('href')))).json();
  const icon = await fetch(base + manifest.icons[0].src);
  if (manifest.display !== 'standalone' || icon.headers.get('content-type') !== 'image/png') throw new Error('not installable');
  if ((await registered(page)).length) throw new Error('a worker before anyone asked for it');
  await messages(page);
  const toggle = page.getByTestId('push-toggle');
  if (await toggle.isEnabled()) throw new Error('offered without notifications');
  await page.getByTestId('notifications-toggle').check();
  await toggle.check();
  await waitFor('the subscription at the server', () => subs().length === 1);
  const scopes = await registered(page);
  if (scopes.length !== 1 || scopes[0] !== `${base}/push/`) throw new Error(`registered for ${scopes}`);
  if (await page.evaluate(() => navigator.serviceWorker.controller !== null)) throw new Error('the worker controls the page');
  step('with it: nothing until it is switched on, then one worker that controls no page, and the server knows');

  // What a push service would deliver.
  const other = await page.evaluate(() => {
    const conn = window.__schatter.home;
    return conn.voiceChannels[0].id;
  });
  const cdp = await context.newCDPSession(page);
  const seen = new Promise((done) =>
    cdp.on('ServiceWorker.workerRegistrationUpdated', ({ registrations }) => {
      const own = registrations.find((r) => r.scopeURL.endsWith('/push/') && !r.isDeleted);
      if (own) done(own.registrationId);
    }),
  );
  await cdp.send('ServiceWorker.enable');
  const registrationId = await seen;
  await cdp.send('ServiceWorker.deliverPushMessage', { origin: base, registrationId, data: JSON.stringify({ channel_id: other }) });
  const note = await waitFor('the notification', () =>
    page.evaluate(async () => {
      const [n] = await (await navigator.serviceWorker.getRegistration('/push/')).getNotifications();
      return n && { title: n.title, body: n.body, channel: n.data.channel };
    }),
  );
  if (note.title !== 'New message on Harbour' || note.body !== '' || note.channel !== other) throw new Error(JSON.stringify(note));
  step('a push is shown with the name of the server and nothing else');

  const worker = context.serviceWorkers()[0] ?? (await context.waitForEvent('serviceworker'));
  // Focusing a window takes a real tap, which there is none of here.
  await worker.evaluate((channel) => open(channel).catch(() => {}), other);
  await waitFor('the channel', () => page.evaluate((c) => window.__schatter.active.activeChannel === c, other));
  const fresh = await context.newPage();
  await fresh.goto(`${base}/#open=${other}`);
  await waitFor('the channel in a new page', () => fresh.evaluate((c) => window.__schatter?.active?.activeChannel === c, other));
  if (new URL(fresh.url()).hash) throw new Error('the address still names the channel');
  step('a tap leads to the channel, in the page that is open or in a new one');

  // Do not disturb holds these back too, and ends with a new subscription.
  const dnd = (on) => page.evaluate((v) => {
    window.__schatter.settings.data.dnd = v;
    window.__schatter.settings.save();
  }, on);
  await dnd(true);
  await waitFor('no subscription', () => subs().length === 0);
  if ((await registered(page)).length) throw new Error('the worker stayed');
  await dnd(false);
  await waitFor('a subscription again', () => subs().length === 1);
  step('do not disturb takes the browser off the list, and puts it back');

  await toggle.uncheck();
  await waitFor('nothing left', async () => subs().length === 0 && (await registered(page)).length === 0);
  // The other page follows, and does not subscribe again when it next connects.
  await fresh.evaluate(() => window.__schatter.home.reconnect());
  await waitFor('the other page back', () => fresh.evaluate(() => window.__schatter.home.status === 'ready'));
  await fresh.waitForTimeout(1000);
  if (subs().length || (await registered(page)).length) throw new Error('another page switched it on again');
  await fresh.close();
  step('switched off, the server forgets the browser and the worker is gone');

  await page.evaluate(() => (window.__refuse = true));
  await toggle.check();
  await page.getByTestId('push-problem').waitFor();
  if (subs().length) throw new Error('an unknown push service was taken');
  await toggle.uncheck();
  await page.getByTestId('push-problem').waitFor({ state: 'detached' });
  step('a push service the server does not know is refused, and the settings say so');

  console.log(`\nAll ${steps.length} steps passed.`);
} catch (e) {
  console.error(e);
  process.exitCode = 1;
} finally {
  await browser?.close();
  server?.stop();
  rmSync(soundDir, { recursive: true, force: true });
}
