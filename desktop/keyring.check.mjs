// Checks how the identity's key is sealed (keyring.js) without a window: what counts as a keyring,
// and that one which is locked, silent or lying is told apart, with an end to every wait.
// `node keyring.check.mjs`. With the app and a real keyring: ../e2e/keyring.mjs.
import assert from 'node:assert/strict';
import { keyring, probe, since } from './keyring.js';
import { startBus } from './talk.standin.mjs';

const KEY = '5a'.repeat(32);
const SECRETS = 'org.freedesktop.secrets';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ---- whether a Linux keyring would answer: asked over D-Bus, without a question to the person.
if (process.platform === 'linux') {
  const HOME = '/org/freedesktop/secrets/collection/login';
  const asked = async (service) => {
    const bus = await startBus({ also: (m, answer, refuse) => m.to === SECRETS && (service(m, answer, refuse), true) });
    try {
      const from = Date.now();
      const said = await probe({ ...bus.env }, 400);
      assert.ok(Date.now() - from < 2000, 'an end to the wait');
      await sleep(50);
      assert.equal(bus.clients.size, 0, 'and to the connection');
      return said;
    } finally {
      bus.stop();
    }
  };
  const alias = (at) => (m, answer) => (m.member === 'ReadAlias' ? answer(m, 'o', [at]) : answer(m, 'v', [['b', false]]));
  assert.equal(await asked(alias(HOME)), null);
  assert.equal(await asked((m, answer) => (m.member === 'ReadAlias' ? answer(m, 'o', [HOME]) : answer(m, 'v', [['b', true]]))), 'locked');
  // None was ever set up; or only what is gone with the session.
  assert.equal(await asked(alias('/')), 'none');
  assert.equal(await asked(alias('/org/freedesktop/secrets/collection/session')), 'none');
  assert.equal(await asked((m, _answer, refuse) => refuse(m, 'org.freedesktop.DBus.Error.ServiceUnknown')), 'none');
  assert.equal(await asked(() => {}), 'late');
  assert.equal(await asked((m, answer) => m.member === 'ReadAlias' && answer(m, 'o', [HOME])), 'late');
  // What is no answer to the question is no keyring that can be trusted with a key.
  assert.equal(await asked((m, answer) => answer(m, 'u', [7])), 'none');
  assert.equal(await asked((m, answer) => (m.member === 'ReadAlias' ? answer(m, 'o', [HOME]) : answer(m, 'v', [['s', 'no']]))), 'locked');
  assert.equal(await probe({ DBUS_SESSION_BUS_ADDRESS: 'unix:path=/nowhere' }, 400), 'none');
  assert.equal(await probe({}, 400), 'none');
}

// ---- safeStorage: `v11` stands for a keyring's key, `v10` for the password in Chromium's source.
const flip = (b) => Buffer.from(b.map((x) => x ^ 0x55));
const crypt = (over = {}) => ({
  calls: 0,
  async encryptStringAsync(text) {
    this.calls++;
    return Buffer.concat([Buffer.from(over.mark ?? 'v11'), flip(Buffer.from(text))]);
  },
  async decryptStringAsync(sealed) {
    this.calls++;
    if (over.wrong || (over.mark ?? 'v11') !== sealed.subarray(0, 3).toString()) throw new Error('no');
    return { result: flip(sealed.subarray(3)).toString(), shouldReEncrypt: over.anew ?? false };
  },
});
const never = () => assert.fail('started again');
const ring = (over = {}, said = null, restart = never) => {
  const c = crypt(over);
  Object.assign(c, over.crypt);
  return Object.assign(keyring({ crypt: c, platform: 'linux', ready: async () => said, restart }), { c });
};

const good = ring();
const { sealed } = await good.seal(KEY);
assert.deepEqual(await good.unseal(sealed), { text: KEY, again: false });
assert.deepEqual(await ring({ anew: true }).unseal(sealed), { text: KEY, again: true });
// Only a key goes in, and only what could have come from here is opened.
for (const bad of [undefined, null, 7, '', 'x', KEY.toUpperCase(), `${KEY}00`, [KEY], { length: 64 }]) assert.deepEqual(await good.seal(bad, true), { why: 'wrong' });
for (const bad of [undefined, 7, '', '../x', '%%%%', 'A'.repeat(5000), [sealed], {}]) assert.deepEqual(await good.unseal(bad), { why: 'wrong' });

// Chromium's own password is no keyring. (On Windows `v10` is the one sealed with DPAPI.)
assert.deepEqual(await ring({ mark: 'v10' }).seal(KEY), { why: 'none' });
const windows = keyring({ crypt: crypt({ mark: 'v10' }), platform: 'win32', restart: never });
assert.deepEqual(await windows.unseal((await windows.seal(KEY)).sealed), { text: KEY, again: false });

// A keyring that would ask the person is asked for a new key only if they pressed for it, and for
// one that is needed unless it is to be quiet. One that is not there is not asked at all: Chromium
// would settle for its own password for the rest of the run.
for (const why of ['none', 'late']) {
  const r = ring({}, why);
  assert.deepEqual([await r.seal(KEY), await r.unseal(sealed), r.c.calls], [{ why }, { why }, 0]);
}
const locked = ring({}, 'locked');
assert.deepEqual([await locked.seal(KEY), await locked.unseal(sealed, { quiet: true }), locked.c.calls], [{ why: 'locked' }, { why: 'locked' }, 0]);
assert.deepEqual(await locked.seal(KEY, true), { sealed });
assert.deepEqual(await locked.unseal(sealed), { text: KEY, again: false, asked: true });

// One that waits for the person: said within the time given, asked once, and picked up later.
let answer;
let asked = 0;
const slow = ring({ crypt: { decryptStringAsync: () => (asked++, new Promise((r) => (answer = r))) } });
assert.deepEqual(await slow.unseal(sealed, { ms: 30 }), { why: 'late' });
for (const ms of ['soon', -1, null, NaN]) assert.deepEqual(await slow.unseal(sealed, { ms }), { why: 'late' });
const later = slow.unseal(sealed, { ms: 5000 });
await sleep(20);
answer({ result: KEY, shouldReEncrypt: false });
assert.equal((await later).text, KEY);
assert.equal(asked, 1);

// One that does not open it: no key of its own any more, or the person said no. Only a new start
// asks it again, and only the person's word starts the app anew.
let restarts = 0;
const wrong = ring({ wrong: true }, null, () => restarts++);
assert.deepEqual([await wrong.unseal(sealed), await wrong.unseal(sealed), restarts], [{ why: 'wrong' }, { why: 'wrong' }, 0]);
await wrong.unseal(sealed, { again: 'yes' });
assert.equal(restarts, 0);
await wrong.unseal(sealed, { again: true });
assert.equal(restarts, 1);
assert.deepEqual(await ring({ mark: 'v10' }).unseal(sealed), { why: 'locked' });
// One it does not open says nothing of another: the one from before a new key was made still opens.
const both = ring({ crypt: { decryptStringAsync: async (b) => (b.length === 9 ? Promise.reject(new Error('no')) : { result: KEY, shouldReEncrypt: false }) } });
assert.deepEqual([await both.unseal(Buffer.from('v11nothin').toString('base64')), (await both.unseal(sealed)).text], [{ why: 'wrong' }, KEY]);

// The question closed, Chromium seals with its own password: the keyring is still locked, not gone.
assert.deepEqual(await ring({ mark: 'v10' }, 'locked').seal(KEY, true), { why: 'locked' });

// On KDE it is KWallet that is used, whatever the Secret Service says. Whether that would ask the
// person cannot be told, so nothing is asked of it but on their word; after that it has its key.
for (const backend of ['kwallet', 'kwallet5', 'kwallet6']) {
  const over = { crypt: { getSelectedStorageBackend: () => backend } };
  const kde = ring(over);
  assert.deepEqual([await kde.seal(KEY), await kde.unseal(sealed, { quiet: true }), kde.c.calls], [{ why: 'asks' }, { why: 'asks' }, 0]);
  assert.deepEqual(await kde.seal(KEY, true), { sealed });
  assert.deepEqual([await kde.seal(KEY), await kde.unseal(sealed, { quiet: true })], [{ sealed }, { text: KEY, again: false }]);
  // A sealed identity is needed all the same.
  assert.equal((await ring(over).unseal(sealed)).text, KEY);
}
assert.deepEqual(await ring({ crypt: { getSelectedStorageBackend: () => 'gnome_libsecret' } }).seal(KEY), { sealed });

// What a key has to outlast: on Linux this run of the computer, elsewhere this run of the app.
if (process.platform === 'linux') {
  assert.match(since(), /^boot:[0-9a-f-]{36}$/);
  assert.equal(since(), since());
  for (const no of ['/nowhere', '/proc/version']) assert.equal(since('linux', no), null);
}
assert.match(since('win32'), /^run:[0-9a-f-]{36}$/);
assert.notEqual(since('win32'), since('win32'));
console.log('keyring ok');
