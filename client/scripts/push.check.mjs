// Self-check for src/lib/push.ts and public/sw.js: `node scripts/push.check.mjs`.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import { createServer } from 'vite';
import { PUSH_SCOPE, syncPush } from '../src/lib/push.ts';
import { parseHashParams } from '../src/lib/address.ts';

// --- what a server says --------------------------------------------------------

const vite = await createServer({ configFile: false, logLevel: 'silent', server: { middlewareMode: true, hmr: false, ws: false }, appType: 'custom' });
const { readServerInfo } = await vite.ssrLoadModule('/src/lib/frames.ts');
await vite.close();

const KEY = `BA${'A'.repeat(85)}`;
const info = (push) => readServerInfo({ id: 'a'.repeat(64), name: 'n', open: false, version: '1', push });
assert.equal(info(KEY).push, KEY);
for (const odd of [undefined, 5, '', 'BA', `${KEY}A`, `BA${'x'.repeat(85)}`, `AA${'A'.repeat(85)}`, `BA${'/'.repeat(85)}`, [KEY]]) assert.equal(info(odd).push, undefined, String(odd));
assert.equal(parseHashParams('#open=abc').open, 'abc');

// --- the browser's subscription ------------------------------------------------

const raw = (key) => Uint8Array.from(Buffer.from(key, 'base64url')).buffer;
let log = [];
let sub = null;
let reg = null;
let made = 0;
const pushManager = {
  getSubscription: async () => sub,
  subscribe: async ({ userVisibleOnly, applicationServerKey }) => {
    assert.equal(userVisibleOnly, true);
    made += 1;
    sub = {
      endpoint: `https://push/${made}`,
      options: { applicationServerKey: raw(applicationServerKey) },
      toJSON: () => ({ keys: { p256dh: 'p', auth: 'a' } }),
      unsubscribe: async () => {
        log.push('unsubscribe');
        sub = null;
        return true;
      },
    };
    return sub;
  },
};
const words = new Map();
globalThis.caches = {
  open: async () => ({ put: async (at, r) => void words.set(at, await r.text()) }),
  delete: async () => words.clear(),
};
globalThis.window = { PushManager: class {} };
const serviceWorker = {
  getRegistration: async (scope) => (assert.equal(scope, PUSH_SCOPE), reg),
  register: async (url, options) => {
    assert.equal(url, '/sw.js');
    assert.equal(options.scope, PUSH_SCOPE);
    reg ??= { active: {}, pushManager, unregister: async () => ((reg = null), log.push('unregister')) };
    return reg;
  },
};
Object.defineProperty(globalThis, 'navigator', { value: { serviceWorker, locks: { request: (_, run) => run() } }, configurable: true });
const send = (m) => log.push(m);
const run = async (want) => {
  log = [];
  await syncPush(want, send);
  return log;
};

// Not wanted and never there: nothing is registered, and nothing is said.
assert.deepEqual(await run(null), []);
assert.equal(reg, null);
const told = (n) => ({ t: 'push_subscribe', endpoint: `https://push/${n}`, p256dh: 'p', auth: 'a' });
assert.deepEqual(await run({ key: KEY, words: 'New on A' }), [told(1)]);
assert.equal(words.get('/push/words'), 'New on A');
// Again: the same subscription, under the words of now.
assert.deepEqual(await run({ key: KEY, words: 'Neu auf A' }), [told(1)]);
assert.equal(words.get('/push/words'), 'Neu auf A');
// Another key: the one made for the old key is of no use.
assert.deepEqual(await run({ key: `BB${'A'.repeat(85)}`, words: 'x' }), ['unsubscribe', told(2)]);
assert.deepEqual(await run(null), [{ t: 'push_unsubscribe', endpoint: 'https://push/2' }, 'unsubscribe', 'unregister']);
assert.equal(words.size, 0);
// The desktop app never does.
window.schatterDesktop = {};
assert.deepEqual(await run({ key: KEY, words: 'x' }), []);
assert.equal(reg, null);

// --- the worker ----------------------------------------------------------------

const handlers = {};
const shown = [];
let pages = [];
const opened = [];
const stored = { text: async () => 'New message on Harbour' };
let match = async () => stored;
const self = {
  addEventListener: (name, fn) => (handlers[name] = fn),
  skipWaiting: () => {},
  registration: { showNotification: async (title, options) => shown.push({ title, ...options }) },
  clients: { matchAll: async () => pages, openWindow: async (url) => opened.push(url) },
};
vm.runInNewContext(readFileSync(new URL('../public/sw.js', import.meta.url), 'utf8'), { self, caches: { match: (k) => match(k) } });
// It stands between the page and its server in nothing.
assert.deepEqual(Object.keys(handlers).sort(), ['install', 'notificationclick', 'push']);
const fire = async (name, event) => {
  let done;
  handlers[name]({ ...event, waitUntil: (p) => (done = p) });
  await done;
};
const pushed = (text) => fire('push', { data: text === null ? null : { json: () => JSON.parse(text) } });
const CHANNEL = 'ab12'.repeat(6);
await pushed(JSON.stringify({ channel_id: CHANNEL }));
assert.equal(shown.at(-1).title, 'New message on Harbour');
assert.equal(shown.at(-1).data.channel, CHANNEL);
// Whatever comes, something is shown, and nothing of it but a channel's id is used.
for (const odd of [null, 'no json', 'null', '{}', '{"channel_id":5}', '{"channel_id":"../evil","title":"Evil"}', JSON.stringify({ channel_id: 'a'.repeat(65) })]) {
  const before = shown.length;
  await pushed(odd);
  assert.equal(shown.length, before + 1, String(odd));
  assert.equal(shown.at(-1).title, 'New message on Harbour');
  assert.equal(shown.at(-1).data.channel, '');
}
match = async () => undefined;
await pushed('{}');
assert.equal(shown.at(-1).title, 'Schatter');

const tap = (channel) => fire('notificationclick', { notification: { close: () => {}, data: { channel } } });
await tap(CHANNEL);
await tap('//evil.example');
assert.deepEqual(opened, [`/#open=${CHANNEL}`, '/']);
const posted = [];
pages = [{ postMessage: (m) => posted.push(m.open), focus: async () => posted.push('focus') }];
await tap(CHANNEL);
assert.deepEqual(posted, [CHANNEL, 'focus']);
assert.equal(opened.length, 2);

console.log('push: ok');
