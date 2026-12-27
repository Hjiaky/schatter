// How the desktop app keeps the identity (lib/keyring.svelte.ts), start after start, with a keyring
// and a storage of this script's: `node scripts/keyring.check.mjs`. The storage remembers all that
// was ever written to its file, as Chromium's does; only a new file forgets it.
//
// What must never happen in any of these: that nobody is left who can be opened, that somebody else
// is there than the person chose, or that the settings say "sealed" while a key can still be read.
import assert from 'node:assert/strict';
import { ed25519 } from '@noble/curves/ed25519.js';

const { createServer } = await import('vite');
const vite = await createServer({
  configFile: false,
  logLevel: 'silent',
  server: { middlewareMode: true, hmr: false, ws: false },
  appType: 'custom',
  plugins: [(await import('@sveltejs/vite-plugin-svelte')).svelte()],
});

const KEY = 'schatter.identity';
const hex = (b) => Buffer.from(b).toString('hex');
const person = (name) => {
  const secret = hex(crypto.getRandomValues(new Uint8Array(32)));
  return { secret, pub: hex(ed25519.getPublicKey(Buffer.from(secret, 'hex'))), name };
};
const wait = () => new Promise((r) => setTimeout(r, 10));

/** One person's profile: what is stored, and all the file it is in still holds. */
class Profile {
  file = [];
  constructor() {
    const file = this;
    // Its keys are its own properties, as a page's storage has them.
    this.storage = Object.create({
      getItem(k) {
        return Object.hasOwn(this, k) ? this[k] : null;
      },
      setItem(k, v) {
        this[k] = String(v);
        file.file.push(this[k]);
      },
      removeItem(k) {
        delete this[k];
      },
    });
  }
  copy = null;
  get now() {
    return JSON.parse(this.storage.getItem(KEY));
  }
  readable = (id) => this.file.some((v) => v.includes(id.secret));
  /** Whether what is stored anywhere holds `id`, as it is or in a seal that opens. */
  has = (id, ring) => Object.values(this.storage).some((v) => v.includes(id.secret) || [...ring.keeps].some(([sealed, text]) => text === id.secret && v.includes(sealed)));

  /** The app starts. `as`: how things are this time. */
  async start(ring, as = {}) {
    globalThis.localStorage = this.storage;
    let made = false;
    globalThis.window = {
      schatterDesktop: {
        seal: async (text, ask) => ring.seal(text, ask, as),
        unseal: async (sealed) => ring.unseal(sealed, as),
        renewStorage: async (all) => {
          if (as.full) return false;
          this.copy = structuredClone(all);
          if (as.notEmptied) return false;
          for (const k of Object.keys(this.storage)) delete this.storage[k];
          this.file = [];
          made = true;
          return true;
        },
        storageLeft: this.copy,
        storageKept: async () => void (this.copy = null),
      },
    };
    vite.moduleGraph.invalidateAll();
    const { keyring } = await vite.ssrLoadModule('/src/lib/keyring.svelte.ts');
    const why = await keyring.begin();
    // As the app does it: whoever is stored is who one is.
    const me = keyring.opened ?? (keyring.shut ? null : this.now);
    if (!why && me) await keyring.settle(me);
    return Object.assign(keyring, { said: why, me, made });
  }
}
/** A keyring: what it sealed it opens, in later starts too unless it `forgets`. */
class Ring {
  keeps = new Map();
  n = 0;
  seal(text, ask, as) {
    const why = as.sealWhy?.(text, ask);
    if (why) return { why };
    const sealed = Buffer.from(`v11 ${++this.n} ${Math.random()}`).toString('base64');
    this.keeps.set(sealed, text);
    return { sealed };
  }
  unseal(sealed, as) {
    if (as.unseal) return as.unseal(sealed);
    const text = this.keeps.get(sealed);
    return text ? { text, again: !!as.again } : { why: 'wrong' };
  }
}
/** Someone whose key is sealed, and nothing of it left to read. */
async function settled(name = 'A') {
  const [profile, ring, id] = [new Profile(), new Ring(), person(name)];
  profile.storage.setItem(KEY, JSON.stringify(id));
  await profile.start(ring);
  const k = await profile.start(ring);
  assert.equal(k.how, 'sealed');
  assert.ok(!profile.readable(id) && !profile.now.secret && profile.now.pub === id.pub);
  return { profile, ring, id };
}

const cases = {
  async 'the plain key goes once a later start opened the sealed one, and is said to be there until then'() {
    const [profile, ring, a] = [new Profile(), new Ring(), person('A')];
    profile.storage.setItem(KEY, JSON.stringify(a));
    let k = await profile.start(ring);
    assert.equal(k.how, 'next');
    assert.ok(profile.now.secret === a.secret && profile.now.sealed);
    k = await profile.start(ring);
    assert.deepEqual([k.how, k.said, k.opened?.pub], ['sealed', null, a.pub]);
    assert.ok(!profile.readable(a));
    await profile.start(ring);
    assert.equal(profile.copy, null, 'the copy goes');
  },
  async 'a storage that could not be made anew is, at a later start'() {
    for (const as of [{ full: true }, { notEmptied: true }]) {
      const [profile, ring, a] = [new Profile(), new Ring(), person('A')];
      profile.storage.setItem(KEY, JSON.stringify(a));
      await profile.start(ring);
      for (let i = 0; i < 2; i++) {
        const k = await profile.start(ring, as);
        assert.equal(k.me.pub, a.pub);
        assert.ok(profile.readable(a));
        assert.notEqual(k.how, 'sealed', 'said to be done, and it can be read');
      }
      const k = await profile.start(ring);
      assert.equal(k.how, 'sealed');
      assert.ok(!profile.readable(a));
    }
  },
  async 'one put aside is sealed when that works, however late'() {
    const { profile, ring } = await settled();
    const p = person('P');
    profile.storage.setItem(`schatter.identity.previous.${p.pub.slice(0, 8)}`, JSON.stringify(p));
    const late = { sealWhy: (t) => (t === p.secret ? 'late' : null) };
    for (let i = 0; i < 2; i++) assert.notEqual((await profile.start(ring, late)).how, 'sealed');
    await profile.start(ring);
    assert.ok(profile.has(p, ring) && profile.readable(p), 'not before a later start opened it');
    const k = await profile.start(ring);
    assert.equal(k.how, 'sealed');
    assert.ok(!profile.readable(p) && profile.has(p, ring));
  },
  async 'an import is stored at once, and sealed for good by the next start'() {
    const { profile, ring, id } = await settled();
    const b = person('B');
    let k = await profile.start(ring, { sealWhy: (_, ask) => (ask ? null : 'late') });
    k.keepPrevious(id);
    k.keep(b);
    assert.equal(profile.now.secret, b.secret, 'closed now, it is who was imported');
    await wait();
    assert.equal(k.how, 'late');
    await k.seal(b, true);
    assert.equal(k.how, 'next');
    k = await profile.start(ring);
    assert.deepEqual([k.how, k.me.pub], ['sealed', b.pub]);
    assert.ok(!profile.readable(b) && profile.has(id, ring));
  },
  async 'an answer that comes after another identity was taken is nobody’s'() {
    const { profile, ring, id: a } = await settled();
    const b = person('B');
    let answer;
    const as = { sealWhy: () => 'locked', unseal: () => new Promise((r) => (answer = () => r({ text: a.secret, again: false }))) };
    globalThis.localStorage = profile.storage;
    const starting = profile.start(ring, as);
    while (!answer) await wait();
    // (The module the start has loaded.)
    const { keyring: k } = await vite.ssrLoadModule('/src/lib/keyring.svelte.ts');
    assert.ok(k.replaceShut(b));
    await k.settle(b);
    answer();
    await starting;
    assert.equal(k.opened, null);
    assert.equal(k.how, 'locked');
    assert.equal(profile.now.secret, b.secret);
    assert.ok(profile.has(a, ring));
  },
  async 'one put aside does not go because its name is taken by a seal that no longer opens'() {
    const { profile, id: a } = await settled();
    // The keyring is reset; the same person comes back from a file, and is replaced later.
    const ring = new Ring();
    let k = await profile.start(ring);
    assert.equal(k.said, 'wrong');
    assert.ok(k.replaceShut(a));
    await profile.start(ring);
    k = await profile.start(ring);
    assert.equal(k.how, 'sealed');
    const b = person('B');
    k.keepPrevious(a);
    // The same again takes no more room.
    const n = Object.keys(profile.storage).length;
    k.keepPrevious(a);
    assert.equal(Object.keys(profile.storage).length, n);
    k.keep(b);
    await wait();
    assert.ok(profile.has(a, ring), 'nowhere to be opened');
  },
  async 'someone else does not wear the pictures of who does not open'() {
    for (const next of [null, person('B')]) {
      const { profile, id: a } = await settled();
      profile.storage.setItem('schatter.avatar', '"data:a"');
      profile.storage.setItem('schatter.card', '"data:b"');
      let k = await profile.start(new Ring());
      assert.ok(k.replaceShut(next));
      assert.deepEqual([profile.storage.getItem('schatter.avatar'), profile.storage.getItem('schatter.card')], [null, null]);
      // The same person keeps them.
      profile.storage.setItem(KEY, JSON.stringify({ sealed: 'ZGVhZA==', pub: a.pub, name: 'A' }));
      profile.storage.setItem('schatter.avatar', '"data:a"');
      k = await profile.start(new Ring());
      assert.ok(k.replaceShut(a));
      assert.equal(profile.storage.getItem('schatter.avatar'), '"data:a"');
    }
  },
  async 'sealed anew, the one that is known to open stays until the new one is too'() {
    const { profile, ring, id: a } = await settled();
    const old = profile.now.sealed;
    await profile.start(ring, { again: true });
    assert.equal(profile.now.was, old);
    assert.notEqual(profile.now.sealed, old);
    // The new key did not outlive that start: the old one opens.
    const lost = profile.now.sealed;
    ring.keeps.delete(lost);
    let k = await profile.start(ring);
    assert.deepEqual([k.said, k.me.pub, profile.now.sealed, profile.now.was], [null, a.pub, old, undefined]);
    // It did: the old one goes.
    await profile.start(ring, { again: true });
    const anew = profile.now.sealed;
    k = await profile.start(ring);
    assert.deepEqual([k.me.pub, profile.now.sealed, profile.now.was], [a.pub, anew, undefined]);
    assert.ok(!profile.readable(a));
  },
  async 'a keyring locked at a start keeps what it sealed before for one that is not'() {
    const [profile, ring, a] = [new Profile(), new Ring(), person('A')];
    profile.storage.setItem(KEY, JSON.stringify(a));
    await profile.start(ring);
    const { sealed } = profile.now;
    const k = await profile.start(ring, { unseal: () => ({ why: 'locked' }), sealWhy: () => 'locked' });
    assert.deepEqual([k.how, k.me.pub, profile.now.sealed, profile.now.secret], ['locked', a.pub, sealed, a.secret]);
    assert.equal((await profile.start(ring)).how, 'sealed');
  },
  async 'a start that ended while the storage was made anew is made good'() {
    const { profile, ring, id: a } = await settled();
    const all = { ...profile.storage };
    for (const k of Object.keys(profile.storage)) delete profile.storage[k];
    delete all['schatter.renewed'];
    profile.copy = all;
    const k = await profile.start(ring);
    assert.deepEqual([k.said, k.me.pub], [null, a.pub]);
  },
};
let failed = 0;
try {
  for (const [name, run] of Object.entries(cases))
    try {
      await run();
    } catch (e) {
      failed++;
      console.error(`FAIL ${name}\n`, e);
    }
} finally {
  await vite.close();
}
if (failed) process.exit(1);
console.log(`keyring: ok, ${Object.keys(cases).length} cases`);
