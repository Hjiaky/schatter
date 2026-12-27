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

let Keyring;
/** The class itself: a new one of it is a new start, without loading the module each time. */
const loaded = async () => (Keyring ??= (await vite.ssrLoadModule('/src/lib/keyring.svelte.ts')).keyring.constructor);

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

  boot = 0;

  /** The app starts, after the computer did unless `as.same`. `as`: how things are this time. */
  async start(ring, as = {}) {
    globalThis.localStorage = this.storage;
    if (!as.same) {
      this.boot++;
      ring.boot();
    }
    const keyringSince = 'since' in as ? as.since : `boot:${this.boot}`;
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
        keyringSince,
        storageLeft: as.unreadable && this.copy ? false : this.copy,
        storageKept: async () => void (this.copy = null),
      },
    };
    const keyring = (this.k = new (await loaded())());
    const why = await keyring.begin();
    // As the app does it: whoever is stored is who one is.
    const me = keyring.opened ?? (keyring.shut ? null : this.now);
    if (!why && me) await keyring.settle(me);
    return Object.assign(keyring, { said: why, me, made });
  }
}
/** A keyring: what it sealed it opens, but only until the computer is started anew where it `forgets`. */
class Ring {
  keeps = new Map();
  forgets = false;
  n = 0;
  boot() {
    if (this.forgets) this.keeps.clear();
  }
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
  async 'the plain key goes once the sealed one outlasted the computer, and is said to be there until then'() {
    const [profile, ring, a] = [new Profile(), new Ring(), person('A')];
    profile.storage.setItem(KEY, JSON.stringify(a));
    let k = await profile.start(ring);
    assert.equal(k.how, 'boot');
    assert.ok(profile.now.secret === a.secret && profile.now.sealed);
    // The app started again is no proof: the keyring may have it in its memory only.
    for (let i = 0; i < 2; i++) {
      k = await profile.start(ring, { same: true });
      assert.deepEqual([k.how, k.me.pub, profile.now.secret], ['boot', a.pub, a.secret]);
    }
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
    assert.equal(k.how, 'boot');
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
    const { k } = profile;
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
  async 'a keyring that forgets with the login costs nobody anything, however often the app was started'() {
    const [profile, ring, a] = [new Profile(), new Ring(), person('A')];
    ring.forgets = true;
    profile.storage.setItem(KEY, JSON.stringify(a));
    for (let i = 0; i < 3; i++) {
      for (const same of [false, true, true]) {
        const k = await profile.start(ring, { same });
        assert.deepEqual([k.said, k.how, k.me?.pub], [null, 'boot', a.pub]);
      }
      // Nor one that was put aside meanwhile.
      if (i) continue;
      const b = person('B');
      const k = await profile.start(ring, { same: true });
      k.keepPrevious(a);
      k.keep(b);
      await wait();
      await profile.start(ring, { same: true });
      const back = await profile.start(ring, { same: true });
      back.keepPrevious(b);
      back.keep(a);
      await wait();
      assert.ok(profile.has(a, ring) && profile.has(b, new Ring()), 'B hangs on the keyring alone');
    }
  },
  async 'where the system does not say when it was started the key stays, and that is said'() {
    const [profile, ring, a] = [new Profile(), new Ring(), person('A')];
    profile.storage.setItem(KEY, JSON.stringify(a));
    for (const since of [null, null, undefined]) {
      const k = await profile.start(ring, { since });
      assert.deepEqual([k.how, k.me.pub, profile.now.secret], ['unsure', a.pub, a.secret]);
    }
    // It says so from now on. And on Windows a later start of the app is enough.
    assert.equal((await profile.start(ring, { since: 'run:1' })).how, 'next');
    assert.equal((await profile.start(ring, { since: 'run:2' })).how, 'sealed');
    // Sealed for good, it stays so where nothing is said.
    const k = await profile.start(ring, { since: null });
    assert.deepEqual([k.how, k.me.pub], ['sealed', a.pub]);
  },
  async 'a second renewal that ends in the middle loses nothing'() {
    let ends = 0;
    for (let left = 0; ; left++) {
      const { profile, ring, id: a } = await settled();
      // Still the start that made it anew for the first time: the word that this went well is there
      // when the next one does it again.
      const { k } = profile;
      profile.storage.setItem('schatter.servers', '"mine"');
      const b = person('B');
      k.keepPrevious(a);
      k.keep(b);
      await wait();
      // The next start renews again, and goes out like a light after `left` of what it writes back.
      const set = profile.storage.setItem;
      let n = left;
      let out = false;
      Object.getPrototypeOf(profile.storage).setItem = function (key, value) {
        if (profile.copy && n-- <= 0) out = true;
        if (out) throw new Error('out');
        set.call(this, key, value);
      };
      const error = console.error;
      console.error = () => {};
      await profile.start(ring).catch(() => {});
      console.error = error;
      Object.getPrototypeOf(profile.storage).setItem = set;
      if (out) ends++;
      const next = await profile.start(ring);
      assert.equal(next.me?.pub, b.pub, `out after ${left}`);
      assert.equal(profile.storage.getItem('schatter.servers'), '"mine"', `out after ${left}`);
      assert.ok(profile.has(a, ring) && (await profile.start(ring)).how === 'sealed');
      if (!out) break;
    }
    assert.equal(ends, 5, 'an end before each of what is written back');
  },
  async 'with no room left nobody is replaced, and it is said'() {
    // Room for nothing; and for the one put aside, but not for who comes.
    for (const room of [0, 1]) {
      const { profile, ring, id: a } = await settled();
      const b = person('B');
      const k = await profile.start(ring);
      const set = profile.storage.setItem;
      let left = room;
      Object.getPrototypeOf(profile.storage).setItem = function (key, value) {
        if (key.startsWith(KEY) && left-- <= 0) throw new Error('quota');
        set.call(this, key, value);
      };
      assert.deepEqual([k.keepPrevious(a), k.keep(b)], [room > 0, false]);
      Object.getPrototypeOf(profile.storage).setItem = set;
      await wait();
      assert.equal(profile.now.pub, a.pub);
      const next = await profile.start(ring);
      assert.deepEqual([next.said, next.me?.pub], [null, a.pub]);
    }
  },
  async 'not "sealed" while the one who came, or went again, lies open'() {
    const { profile, ring, id: a } = await settled();
    const b = person('B');
    let go;
    const k = await profile.start(ring);
    window.schatterDesktop.seal = () => new Promise((r) => (go = r));
    k.keepPrevious(a);
    k.keep(b);
    assert.equal(k.how, 'boot');
    k.keepPrevious(b);
    k.keep(a);
    go({ why: 'late' });
    await wait();
    assert.ok(profile.readable(b));
    assert.notEqual(k.how, 'sealed');
  },
  async 'a full storage neither ends the start nor makes it say what is not so'() {
    const a = person('A');
    for (const room of [0, 14, 15, 60, 400]) {
      const life = new Life();
      life.data = { [KEY]: JSON.stringify(a), 'schatter.x': 'y'.repeat(99) };
      life.file = Object.values(life.data);
      life.told.push(`room ${room}`);
      for (let day = 0; day < 3; day++) {
        await life.start(day ? {} : { room }, Infinity, false);
        assert.equal(life.me?.secret, a.secret);
        await life.k.settle({ ...life.me });
        assert.ok(!(life.k.how === 'sealed' && life.readable(a)), `room ${room}, day ${day}`);
        if (!day) assert.equal(life.k.how, room >= 60 ? 'boot' : 'unwritten', `room ${room}`);
      }
    }
  },
  async 'a renewal that ended in the middle is made good in a full storage, and not again over what came later'() {
    const [a, b] = [person('A'), person('B')];
    for (let left = 1; left < 12; left++) {
      const life = new Life();
      life.data = { [KEY]: JSON.stringify(a), 'schatter.x': 'y'.repeat(99) };
      await life.start({}, Infinity, false);
      await life.k.settle({ ...life.me });
      await life.start({ room: 0 }, left, false);
      for (let i = 0; i < 2; i++) {
        await life.start({ room: 0 }, Infinity, false);
        assert.equal(life.me?.secret, a.secret, life.told.join('\n'));
      }
      assert.ok(life.k.keepPrevious(a) || true);
      delete life.data['schatter.x'];
      await life.start({}, Infinity, false);
      assert.ok(life.k.keepPrevious(a) && life.k.keep(b));
      await life.start({}, Infinity, false);
      assert.equal(life.me?.secret, b.secret, 'the copy came back over B');
    }
  },
  async 'a keyring that is locked at every start, and opened by hand: the seal that lasted counts'() {
    const life = new Life();
    const a = person('A');
    life.data = { [KEY]: JSON.stringify(a) };
    life.file = Object.values(life.data);
    // Opened by hand, it stays so until the computer is started anew.
    const shut = () => ({ sealWhy: 'locked', unsealWhy: 'locked', ask: true });
    for (const boot of [1, 2]) {
      const as = shut();
      await life.start(as, Infinity, false);
      assert.equal(life.k.how, boot === 1 ? null : 'locked');
      await life.k.settle({ ...life.me });
      if (boot === 2) {
        // The question closed: what is sealed stays.
        const { sealed, since } = JSON.parse(life.data[KEY]);
        as.dismissed = true;
        await life.k.seal({ ...a }, true);
        assert.equal(life.k.how, 'locked');
        assert.deepEqual([JSON.parse(life.data[KEY]).sealed, JSON.parse(life.data[KEY]).since], [sealed, since]);
        as.dismissed = false;
      }
      await life.k.seal({ ...a }, true);
      assert.equal(life.k.how, boot === 1 ? 'boot' : 'next');
      assert.equal(!!JSON.parse(life.data[KEY]).secret, boot === 1);
    }
    await life.start({}, Infinity, true);
    assert.deepEqual([life.k.how, life.me.secret, life.readable(a)], ['sealed', a.secret, false]);
  },
  async 'an identity that does not read is not written over where it cannot be put aside'() {
    const raw = `{"secret":"${'ab'.repeat(32)}","name":"Annegret"`;
    const life = new Life();
    life.data = { [KEY]: raw, 'schatter.x': 'y' };
    const as = { room: 40 };
    await life.start(as, Infinity, false);
    vite.moduleGraph.invalidateAll();
    const { loadIdentity, saveIdentity } = await vite.ssrLoadModule('/src/lib/identity.ts');
    const { keyring } = await vite.ssrLoadModule('/src/lib/keyring.svelte.ts');
    const id = loadIdentity();
    assert.equal(saveIdentity({ ...id, name: 'Neu' }), false);
    await keyring.settle(id);
    await keyring.seal(id, true);
    assert.deepEqual([life.data[KEY], keyring.held], [raw, raw]);
    // There is room again: it is put aside, and only then is somebody else stored.
    life.cap = Infinity;
    assert.equal(saveIdentity({ ...id, name: 'Neu' }), true);
    assert.ok(Object.entries(life.data).some(([k, v]) => k.startsWith('schatter.identity.unreadable.') && v === raw));
    assert.equal(JSON.parse(life.data[KEY]).pub, id.pub);
    await turns(24);
  },
  async 'by itself the plain key goes only where no password was wanted since the computer was started'() {
    const life = new Life();
    const [a, p] = [person('A'), person('P')];
    const plain = () => [KEY, 'schatter.identity.previous.p'].map((k) => !!JSON.parse(life.data[k]).secret);
    life.data = { [KEY]: JSON.stringify(a), 'schatter.identity.previous.p': JSON.stringify(p) };
    await life.start({}, Infinity, false);
    await life.k.settle({ ...life.me });
    // Started anew, and locked. The person opens the keyring for something else, and starts the app again.
    await life.start({ sealWhy: 'locked', unsealWhy: 'locked', ask: true }, Infinity, false);
    assert.equal(life.k.how, 'locked');
    await life.start({}, Infinity, true);
    assert.deepEqual([life.k.how, plain(), life.questions], ['boot', [true, true], 0]);
    // On their word it goes all the same.
    const before = structuredClone(life.data);
    await life.start({ sealWhy: 'locked', unsealWhy: 'locked', ask: true }, Infinity, true);
    await life.k.seal({ ...a }, true);
    assert.deepEqual([life.k.how, plain(), life.questions], ['next', [false, false], 1]);
    // And by itself once the computer came up with the keyring open.
    life.data = before;
    await life.start({}, Infinity, false);
    assert.deepEqual([life.k.how, plain(), life.questions], ['sealed', [false, false], 1]);
  },
  async 'who had to enter a password is offered once to do without, and then is never asked again'() {
    const life = new Life();
    const [a, p] = [person('A'), person('P')];
    life.data = { [KEY]: JSON.stringify(a), 'schatter.identity.previous.p': JSON.stringify(p) };
    for (let i = 0; i < 2; i++) {
      await life.start({}, Infinity, false);
      await life.k.settle({ ...life.me });
    }
    assert.deepEqual([life.k.how, life.k.offer], ['sealed', false]);
    const locked = () => ({ sealWhy: 'locked', unsealWhy: 'locked', ask: true });
    const sealed = structuredClone(life.data);
    await life.start(locked(), Infinity, false);
    assert.deepEqual([life.k.offer, life.questions, life.me.pub], [true, 1, a.pub]);
    life.k.offered();
    await life.start(locked(), Infinity, false);
    assert.deepEqual([life.k.offer, life.questions], [false, 2], 'once');
    assert.equal(await life.k.switchOff({ ...a }), true);
    assert.equal(life.k.how, 'off');
    for (let i = 0; i < 3; i++) {
      await life.start(i ? locked() : {}, Infinity, false);
      await life.k.settle({ ...life.me });
      await life.k.seal({ ...a });
      assert.deepEqual([life.k.how, life.k.offer, life.questions, life.me.pub], ['off', false, 2, a.pub]);
      const all = [KEY, 'schatter.identity.previous.p'].map((k) => JSON.parse(life.data[k]));
      assert.deepEqual(all, [a, p].map(({ secret, pub, name }) => ({ secret, pub, name })));
    }
    // Whoever comes now lies open as well, until it is switched on again.
    const b = person('B');
    assert.ok(life.k.keepPrevious(a) && life.k.keep(b));
    await turns(24);
    assert.deepEqual([life.k.how, JSON.parse(life.data[KEY]).sealed], ['off', undefined]);
    await life.start({}, Infinity, false);
    await life.k.seal({ ...b }, true);
    assert.equal(life.k.how, 'boot');
    await life.start({}, Infinity, false);
    assert.deepEqual([life.k.how, life.me.pub, life.readable(a) || life.readable(b) || life.readable(p)], ['sealed', b.pub, false]);

    // Ended at any write, or without room for it: everybody is there, and the next start goes on.
    const room = 90;
    for (let left = 0; left < 12; left++)
      for (const as of [{}, { room: 0 }, { room }]) {
        life.data = structuredClone(sealed);
        life.copy = null;
        await life.start(as, Infinity, false);
        life.ends(left);
        const done = await Promise.race([life.k.switchOff({ ...a }).catch(() => null), turns(40)]);
        assert.ok(life.has(a) && life.has(p), `${left} ${JSON.stringify(as)}`);
        if (done === false && !life.run.dead) assert.deepEqual([life.k.how, JSON.parse(life.data[KEY]).sealed], ['sealed', JSON.parse(sealed[KEY]).sealed]);
        const chosen = life.data['schatter.keyring'] === 'off';
        await life.start({}, Infinity, false);
        assert.deepEqual([life.me?.pub, life.k.how], [a.pub, chosen ? 'off' : 'sealed'], `${left} ${JSON.stringify(as)}`);
        assert.equal(!!JSON.parse(life.data[KEY]).sealed, !chosen);
      }
  },
  async 'switched off it stays so until something was sealed'() {
    const life = new Life();
    const a = person('A');
    const locked = (dismissed) => ({ sealWhy: 'locked', unsealWhy: 'locked', ask: true, dismissed });
    for (const [as, why] of [[locked(true), 'locked'], [{ sealWhy: 'none', askWhy: 'none', unsealWhy: 'none' }, 'none'], [{ room: 5 }, 'unwritten']]) {
      life.data = { [KEY]: JSON.stringify({ secret: a.secret, pub: a.pub, name: 'A' }), 'schatter.keyring': 'off' };
      await life.start(as, Infinity, false);
      assert.equal(await life.k.seal({ ...a }, true), why);
      assert.deepEqual([life.k.how, life.data['schatter.keyring'], JSON.parse(life.data[KEY]).sealed], ['off', 'off', undefined]);
      for (let i = 0; i < 3; i++) {
        await life.start({}, Infinity, false);
        await life.k.settle({ ...life.me });
        assert.deepEqual([life.k.how, life.me.secret], ['off', a.secret], `${why}, start ${i}`);
      }
    }
    await life.start(locked(false), Infinity, false);
    assert.equal(await life.k.seal({ ...a }, true), null);
    assert.deepEqual([life.k.how, life.data['schatter.keyring']], ['boot', 'offered']);
  },
  async 'switched off, one put aside is opened with the seal that lasted'() {
    const life = new Life();
    const [a, b] = [person('A'), person('B')];
    life.keeps = new Map([['YQ==', a.secret], ['Yg==', b.secret]]);
    const x = 'schatter.identity.previous.x';
    life.data = { [KEY]: JSON.stringify({ sealed: 'Yg==', pub: b.pub, name: 'B' }), [x]: JSON.stringify({ sealed: 'ZGVhZA==', was: 'YQ==', since: 'boot:0', pub: a.pub, name: 'A' }) };
    await life.start({}, Infinity, false);
    assert.equal(await life.k.switchOff({ ...b }), true);
    assert.deepEqual(JSON.parse(life.data[x]), { secret: a.secret, pub: a.pub, name: 'A' });
  },
  async 'switched off while it is being sealed by hand, nothing is sealed after that'() {
    const x = 'schatter.identity.previous.x';
    for (let at = 0; at < 24; at++) {
      const life = new Life();
      const [a, b] = [person('A'), person('B')];
      life.keeps = new Map([['YQ==', a.secret], ['Yg==', b.secret]]);
      life.data = { [KEY]: JSON.stringify({ secret: b.secret, sealed: 'Yg==', since: 'boot:0', pub: b.pub, name: 'B' }), [x]: JSON.stringify({ secret: a.secret, sealed: 'YQ==', since: 'boot:0', pub: a.pub, name: 'A' }) };
      await life.start({ sealWhy: 'locked', unsealWhy: 'locked', ask: true }, Infinity, false);
      const sealing = life.k.seal({ ...b }, true);
      await turns(at);
      assert.equal(await life.k.switchOff({ ...b }), true);
      await sealing;
      await turns(24);
      assert.equal(life.k.how, 'off', `after ${at}`);
      for (const [k, id] of [[KEY, b], [x, a]]) assert.deepEqual(JSON.parse(life.data[k]), { secret: id.secret, pub: id.pub, name: id.name }, `after ${at}`);
    }
  },
  async 'a storage that did not all come back does not take the place of its copy'() {
    for (const chosen of [{}, { 'schatter.keyring': 'off' }]) {
      const life = new Life();
      const b = person('B');
      life.keeps = new Map([['Yg==', b.secret]]);
      life.copy = { [KEY]: JSON.stringify({ sealed: 'Yg==', renew: true, pub: b.pub, name: 'B' }), ...chosen, 'schatter.servers': '"mine"' };
      const { error } = console;
      console.error = () => {};
      try {
        await life.start({ fails: 'schatter.servers' }, Infinity, false);
      } finally {
        console.error = error;
      }
      await life.k.settle({ ...life.me });
      assert.equal(life.copy?.['schatter.servers'], '"mine"', 'gone from the copy');
      await life.start({}, Infinity, false);
      assert.deepEqual([life.data['schatter.servers'], life.me.secret], ['"mine"', b.secret]);
    }
  },
  async 'a copy that cannot be read once is not put over what came after it'() {
    const { profile, ring, id: a } = await settled();
    assert.ok(profile.copy, 'the copy stays until a start found all of it back');
    let k = await profile.start(ring, { unreadable: true });
    assert.equal(k.me.pub, a.pub);
    const b = person('B');
    assert.ok(k.keepPrevious({ ...a }) && k.keep({ ...b }));
    await k.settle(b);
    for (let i = 0; i < 4; i++) {
      k = await profile.start(ring);
      assert.deepEqual([k.said, k.me.pub], [null, b.pub]);
      assert.ok(profile.has(a, ring), 'who was there before is still put aside');
    }
    assert.equal(profile.copy, null);
  },
  async 'where only a copy that cannot be read has who one is, nobody new is made'() {
    const { profile, ring, id: a } = await settled();
    const all = { ...profile.storage };
    for (const k of Object.keys(profile.storage)) delete profile.storage[k];
    delete all['schatter.renewed'];
    profile.copy = all;
    await assert.rejects(profile.start(ring, { unreadable: true }), /could not be written back/);
    assert.ok(profile.copy);
    assert.equal((await profile.start(ring)).me.pub, a.pub);
  },
  async 'whatever happens in whatever order, nobody is lost and nothing said that is not so'() {
    // It says so in the console each time it ends while it writes the storage back.
    const { error } = console;
    console.error = () => {};
    try {
      for (let i = 0; i < LIVES; i++) await round(i);
    } finally {
      console.error = error;
    }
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

// ---- at random, from a fixed beginning: starts with and without the computer's, keyrings that are
// locked, late, gone or forget, storage that is full or cannot be made anew, a computer that does not
// say when it was started, renames, imports and going back, the sealing
// switched off and on, and an end at any write (`left`). It
// begins with what any version of this left behind.

const LIVES = Number(process.env.LIVES ?? 300);
let seed = 1;
const rnd = () => (seed = (seed * 1103515245 + 12345) & 0x7fffffff) / 0x7fffffff;
const pick = (a) => a[Math.floor(rnd() * a.length)];
/** Lets everything go on that waits for nothing but its turn. */
const turns = async (n = 12) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setImmediate(r));
};
const DAYS = [
  {}, {}, {}, { unreadable: true }, { unreadable: true, again: true }, { again: true }, { again: true }, { forgets: true }, { forgets: true, again: true }, { full: true }, { notEmptied: true }, { sealWhy: 'locked', unsealWhy: 'locked' },
  { sealWhy: 'late' }, { unsealWhy: 'late' }, { sealWhy: 'none', unsealWhy: 'none', askWhy: 'none' }, { sealWhy: 'locked' }, { since: null }, { since: undefined }, { sealWhy: 'locked', unsealWhy: 'locked', ask: true }, { sealWhy: 'locked', unsealWhy: 'locked', ask: true, dismissed: true },
];

/** One profile's life. What the keyring keeps, and what it has in its memory until the computer is started anew. */
class Life {
  data = {};
  file = [];
  copy = null;
  keeps = new Map();
  memory = new Map();
  n = 0;
  boot = 0;
  told = [];
  /** How often the person was asked to open the keyring. */
  questions = 0;

  /** All the page and the main process can write; after `left` of it the program is no more. */
  async start(as, left, same) {
    const life = this;
    const run = (this.run = { dead: false });
    this.told.push(`start ${JSON.stringify({ ...as, left, same })}`);
    if (!same) {
      this.boot++;
      this.memory.clear();
    }
    const size = (all) => Object.entries(all).reduce((n, [k, v]) => n + k.length + v.length, 0);
    // `room` is what is left beside what is there, or was when the storage was being made anew.
    this.cap = 'room' in as ? Math.max(size(this.data), size(this.copy ?? {})) + as.room : Infinity;
    /** From now on it can only write so much more. */
    this.ends = (n) => (left = n);
    const step = (what) => {
      if (!run.dead && left-- <= 0) {
        run.dead = true;
        this.told.push(`  ends before: ${what}`);
      }
      if (run.dead) throw new Error('dead');
      this.told.push(`  ${what}`);
    };
    const own = {
      getItem: (k) => (Object.hasOwn(life.data, k) ? life.data[k] : null),
      setItem: (k, v) => {
        step(`set ${k}`);
        if (as.fails === k || (as.failsAt && !--as.failsAt)) {
          as.fails = null;
          throw (life.told.push('  fails'), new Error('quota'));
        }
        const next = size({ ...life.data, [k]: String(v) });
        if (next > life.cap && next > size(life.data)) throw (life.told.push('  no room'), new Error('quota'));
        life.data[k] = String(v);
        life.file.push(String(v));
      },
      removeItem: (k) => (step(`remove ${k}`), void delete life.data[k]),
    };
    // Chromium lists the entries in an order of its own: here one that differs from life to life.
    const place = (k) => [...`${k}${life.salt}`].reduce((h, c) => (h * 31 + c.charCodeAt(0)) | 0, 7);
    globalThis.localStorage = new Proxy(this.data, {
      get: (_, k) => own[k] ?? life.data[k],
      ownKeys: () => Object.keys(life.data).sort((a, b) => place(a) - place(b)),
    });
    const never = () => new Promise(() => {});
    // An answer to a program that is no more never comes.
    const main = (fn) => async (...given) => {
      await turns(1);
      try {
        const said = run.dead ? never() : fn(...given);
        await turns(1);
        return run.dead ? never() : said;
      } catch {
        return never();
      }
    };
    globalThis.window = {
      schatterDesktop: {
        keyringSince: 'since' in as ? as.since : `boot:${this.boot}`,
        seal: main((text, ask) => {
          if (ask && as.ask && !as.dismissed) as.sealWhy = as.unsealWhy = null;
          const why = ask && !as.ask ? as.askWhy : as.sealWhy;
          if (why) return { why };
          const sealed = Buffer.from(`v11 ${++life.n}`).toString('base64');
          (as.forgets ? life.memory : life.keeps).set(sealed, text);
          return { sealed };
        }),
        unseal: main((sealed, how) => {
          // The person answers the system's question, where one is put to them.
          const shut = as.unsealWhy === 'locked' && how?.quiet !== true;
          if (shut) life.questions++;
          if (as.ask && how?.quiet !== true && !as.dismissed) as.sealWhy = as.unsealWhy = null;
          if (as.unsealWhy) return { why: as.unsealWhy };
          const text = life.keeps.get(sealed) ?? life.memory.get(sealed);
          return text ? { text, again: !!as.again, ...(shut ? { asked: true } : {}) } : { why: 'wrong' };
        }),
        renewStorage: main((all) => {
          if (as.full) return (life.copy = null), false;
          step('the copy');
          life.copy = { ...all };
          if (as.notEmptied) return false;
          step('a new file');
          for (const k of Object.keys(life.data)) delete life.data[k];
          life.file = [];
          return true;
        }),
        storageLeft: as.unreadable && this.copy ? false : this.copy && { ...this.copy },
        storageKept: main(() => (step('the copy goes'), (life.copy = null))),
      },
    };
    this.k = new (await loaded())();
    let done = false;
    this.k.begin().then(
      () => (done = true),
      (e) => run.dead || ((run.dead = true), (this.threw = e)),
    );
    for (let i = 0; i < 300 && !done && !run.dead; i++) await turns(1);
    // Without who was there it does not start, and says so. The copy has them.
    if (('failsAt' in as || as.unreadable) && this.threw?.message === 'the storage could not be written back' && !this.data[KEY] && this.copy?.[KEY]) {
      this.threw = null;
      return false;
    }
    if (this.threw) throw new Error(`life ${this.salt}: ${this.threw.message}\n${this.told.join('\n')}\n${JSON.stringify([this.data, this.copy], null, 1)}`);
    return !run.dead;
  }
  get me() {
    if (this.k.opened) return this.k.opened;
    return this.k.shut ? null : JSON.parse(this.data[KEY] ?? '{}');
  }
  /** Whether `id` can still be had, by what the keyring keeps when the computer is started anew. */
  has(id) {
    return [this.data, this.copy ?? {}].some((all) => Object.values(all).some((v) => v.includes(id.secret) || [...this.keeps].some(([sealed, text]) => text === id.secret && v.includes(`"${sealed}"`))));
  }
  readable = (id) => [...this.file, ...Object.values(this.copy ?? {})].some((v) => v.includes(id.secret));
}
const someone = (name) => {
  const secret = hex(Uint8Array.from({ length: 32 }, () => rnd() * 256));
  return { secret, pub: hex(ed25519.getPublicKey(Buffer.from(secret, 'hex'))), name };
};

async function round(i) {
  seed = i + 1;
  const life = new Life();
  life.salt = `${i}`;
  let me = someone('A');
  const all = [me];
  /** Another who was being taken when the program ended: either is right. */
  let maybe = null;
  // As it lies there: as it is, or as earlier versions of this left it, with no word on when it was
  // sealed and the mark in an entry of its own, or with what an even earlier one had put aside.
  const [one, two] = ['b25l', 'dHdv'];
  const { secret, pub, name } = me;
  const from = [
    { secret, pub, name },
    { secret, sealed: one, pub, name },
    { sealed: one, pub, name },
    { sealed: two, was: one, pub, name },
    { secret, sealed: 'Z29uZQ==', pub, name },
    { sealed: 'Z29uZQ==', was: one, pub, name },
  ][i % 6];
  life.told.push(`from ${JSON.stringify(from)}`);
  for (const sealed of [one, two]) life.keeps.set(sealed, secret);
  if (rnd() < 0.5) life.data['schatter.renew'] = '1';
  if (rnd() < 0.2) life.data['schatter.renewed'] = '1';
  if (rnd() < 0.3) {
    const p = someone('P');
    all.push(p);
    life.data[`schatter.identity.previous.${p.pub.slice(0, 8)}`] = JSON.stringify(p);
    life.file.push(p.secret);
  }
  Object.assign(life.data, { [KEY]: JSON.stringify(from), 'schatter.servers': '"s"', 'schatter.settings': '"e"', 'schatter.inbox': '"i"' });
  life.file.push(life.data[KEY]);
  const is = (ok, what) => assert.ok(ok, `life ${i}: ${what}\n${life.told.join('\n')}\n${JSON.stringify(life.data, null, 1)}`);
  const whole = () => {
    for (const id of all) is(life.has(id), `${id.name} is lost`);
    if (!life.run.dead && life.k.how === 'sealed') for (const id of all) is(!life.readable(id), `says sealed, and ${id.name} can be read`);
  };
  const days = 3 + Math.floor(rnd() * 5);
  for (let day = 0; day < days + 5; day++) {
    const well = day >= days;
    const as = well ? {} : { ...pick(DAYS), ...(rnd() < 0.3 ? { room: Math.floor(rnd() * 400) } : rnd() < 0.15 ? { failsAt: 1 + Math.floor(rnd() * 12) } : {}) };
    const lives = await life.start(as, well || rnd() < 0.4 ? Infinity : Math.floor(rnd() * 25), !well && rnd() < 0.4);
    whole();
    if (!lives) continue;
    for (const x of ['servers', 'settings', 'inbox']) is((life.data[`schatter.${x}`] ?? life.copy?.[`schatter.${x}`]) !== undefined, `${x} is lost`);
    const now = life.me;
    if (!now) {
      is(!well, 'shut, and the keyring is there');
      if (rnd() < 0.3) {
        const next = pick([me, someone('F')]);
        const stored = life.data[KEY];
        life.told.push(`  instead ${next.name}`);
        const done = life.k.replaceShut({ ...next });
        if (!life.run.dead) is(done || life.data[KEY] === stored, 'said no, and changed something');
        if (!all.includes(next) && life.has(next)) all.push(next);
        if (done) me = next;
        else if (life.run.dead && life.has(next)) maybe = next;
        whole();
      }
      continue;
    }
    is(now.secret, 'nobody is there: someone new would be made');
    if (maybe?.pub === now.pub) me = maybe;
    maybe = null;
    is(now.secret === me.secret, `${now.name} instead of ${me.name}`);
    // Switched off, nobody is asked: not at the start either, once the key lies open.
    if (well && life.data['schatter.keyring'] === 'off' && day > days) {
      is(life.k.how === 'off' && now.secret && !JSON.parse(life.data[KEY]).sealed, 'switched off, and still sealed');
      if (day === days + 1) await life.k.seal({ ...me }, true);
    }
    const settling = life.k.settle(now).catch((e) => is(e.message === 'dead', e));
    if (rnd() < 0.7) await turns();
    for (let j = 0; j < (well ? 0 : 3) && !life.run.dead; j++) {
      const what = pick(['import', 'back', 'rename', 'ask', 'wait', 'nothing', 'off', 'offered']);
      life.told.push(`  ${what}`);
      if (what === 'wait') {
        await turns();
        whole();
      } else if (what === 'rename') {
        me.name = `${me.name[0]}${j}`;
        life.k.keep({ ...me });
      } else if (what === 'ask' && !['sealed', 'next', 'boot', 'unsure', null].includes(life.k.how)) {
        life.k.seal({ ...me }, true).catch(() => {});
      } else if (what === 'off') {
        if (rnd() < 0.5) life.k.switchOff({ ...me }).catch(() => {});
      } else if (what === 'offered') {
        try {
          life.k.offered();
        } catch {
          /* no more */
        }
      } else if (what === 'import' || what === 'back') {
        const next = what === 'back' ? pick(all) : someone('B');
        if (next === me) continue;
        if (!life.k.keepPrevious({ ...me })) continue;
        const kept = life.k.keep({ ...next });
        if (!all.includes(next) && (kept || life.has(next))) all.push(next);
        if (kept && !life.run.dead) me = next;
        else if (life.has(next)) maybe = next;
      }
      if (rnd() < 0.5) await turns(1);
    }
    await turns(24);
    if (!life.run.dead) await settling;
    whole();
  }
  is(life.k.how === 'sealed', `${life.k.how} after so many good days`);
  for (const id of all) is(!life.readable(id), `${id.name} can be read after so many good days`);
}

let failed = 0;
try {
  for (const [name, run] of Object.entries(cases))
    try {
      const from = Date.now();
      await run();
      if (process.env.TIMES) console.log(Date.now() - from, name);
    } catch (e) {
      failed++;
      console.error(`FAIL ${name}\n`, e.code === 'ERR_ASSERTION' ? e.message : e);
    }
} finally {
  await vite.close();
}
if (failed) process.exit(1);
console.log(`keyring: ok, ${Object.keys(cases).length} cases`);
