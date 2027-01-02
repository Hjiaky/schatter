// Encrypted channels in the web client (src/lib/mls), against a disk that fails and a server that
// lies: `node scripts/encrypted.check.mjs`. The module, what keeps its state and the connection are
// the real ones; the thread and the browser's storage are this script's, and so is the server.
//
// What needs more than one device, people let in and a group that goes on, is in e2e/encrypted.mjs.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { ed25519 } from '@noble/curves/ed25519.js';
import { MlsModule } from '../src/lib/mls/module.ts';
import { askDesk, Desk, linesOf } from '../src/lib/mls/desk.ts';
import { compareAt, isEncrypted, mayLeave, readOuter } from '../src/lib/mls/exit.ts';
import { Sealer } from '../src/lib/mls/shelf.ts';

const read = (path) => readFileSync(new URL(path, import.meta.url));
const json = (name) => JSON.parse(read(`../../mls/tests/vectors/${name}.json`).toString());
const wasm = new WebAssembly.Module(read('../src/lib/mls/mls.wasm'));
const hex = (bytes) => Buffer.from(bytes).toString('hex');
const signs = (secret) => (text) => hex(ed25519.sign(new TextEncoder().encode(text), secret));
const secretOf = (n) => new Uint8Array(32).fill(n);
const person = (n) => ({ secret: hex(secretOf(n)), pub: hex(ed25519.getPublicKey(secretOf(n))), sign: signs(secretOf(n)) });

const failures = [];
/** `ONLY=words node scripts/encrypted.check.mjs`: the checks with that in their name. */
const only = process.env.ONLY ?? '';
async function check(name, body) {
  if (!name.includes(only)) return;
  try {
    await body();
  } catch (e) {
    failures.push(name);
    console.error(`FAILED ${name}: ${e.stack.split('\n').slice(0, 4).join('\n')}`);
  }
}
const settle = (ms = 0) => new Promise((r) => setTimeout(r, ms));
async function until(what, when, ms = 5000) {
  for (const end = Date.now() + ms; ; await settle(5)) {
    const got = await when();
    if (got) return got;
    if (Date.now() > end) throw new Error(`never: ${what}`);
  }
}

// ---- the exit ------------------------------------------------------------------------------------
await check('the exit lets out what the others let out', () => {
  for (const c of json('exit').frames) assert.equal(mayLeave(c.frame), c.leaves, c.why);
});
await check('the exit says the same as the module, whatever is changed in a frame', () => {
  const m = new MlsModule(wasm, signs(secretOf(9)));
  const frames = json('exit').frames.map((c) => c.frame);
  const enc = 'c4'.repeat(16);
  const values = [enc, 'ab'.repeat(12), 'x', '', 0, 2, 2.5, null, true, [], {}, [enc], { channel: enc }, { id: enc }, '{"enc":2}', JSON.stringify({ k: 'acl_set', channel: enc }), JSON.stringify({ k: 'x', id: enc })];
  const kinds = [...new Set(frames.map((f) => f.t))];
  // A fixed beginning, so that a failure comes again.
  let seed = 7;
  const any = (list) => list[(seed = (seed * 48271) % 2147483647) % list.length];
  let out = 0;
  for (let i = 0; i < 6000; i++) {
    const frame = { ...any(frames) };
    for (let n = i % 3; n >= 0; n--) {
      const key = any([...Object.keys(frame), 't', 'id', 'channel', 'act', 'meta', 'content', 'scope', 'new']);
      if (i % 5 === 0) delete frame[key];
      else frame[key] = key === 't' ? any(kinds) : any(values);
    }
    const leaves = mayLeave(frame);
    assert.equal(leaves, m.ask({ f: 'may_leave', frame }), JSON.stringify(frame));
    out += Number(leaves);
  }
  assert.ok(out > 500 && out < 5500, String(out));
});
await check('what is an encrypted channel is said by its id alone', () => {
  assert.ok(isEncrypted('0f'.repeat(16)));
  for (const other of ['0f'.repeat(12), '0F'.repeat(16), '0f'.repeat(17), '0g'.repeat(16), `${'0f'.repeat(16)}\n`, 7, null, undefined]) assert.ok(!isEncrypted(other), String(other));
});

// ---- what is stored, and when --------------------------------------------------------------------
const v = json('machine');
const at = (generation, epoch) => ({ generation, epoch });
/** A disk in memory, which can be slow, full or gone. */
function disk(start = {}) {
  const kept = new Map(Object.entries(start).map(([k, x]) => [k, Uint8Array.from(Buffer.from(x, 'base64'))]));
  return {
    kept,
    writes: 0,
    wait: null,
    full: false,
    async read() {
      return [...kept];
    },
    async write(puts) {
      this.writes += 1;
      if (this.wait) await this.wait;
      if (this.full) throw new Error('no room');
      for (const [k, x] of puts) x === null ? kept.delete(k) : kept.set(k, x);
    },
  };
}
const now = Date.now;
/** The clock stands at `ms`, and runs on from there. */
const clock = (ms) => {
  const began = now();
  Date.now = () => ms + (now() - began);
};
function deskOn(store, who = { secret: secretOf(v.device.person), user: v.device.user }, server = v.server) {
  const said = [];
  const desk = new Desk(() => new MlsModule(wasm, signs(who.secret)), { server, user: who.user, kind: 'web' }, store, (m) => said.push(m));
  return { desk, said, sent: () => said.filter((m) => m.t === 'send').map((m) => m.frame) };
}
const head = ({ generation, epoch }, mark) => ({ t: 'mls_ready', devices: [], channels: [{ channel: v.channel, generation, epoch, mark }] });
/** Which group a device is in, as an honest server names it. */
const markOf = async (desk, channel = v.channel) => (await desk.ask({ f: 'readers', channel })).mark;
/** The device of the vectors, caught up. */
async function caughtUp(store = disk(v.device.stored)) {
  clock(v.now);
  const d = deskOn(store);
  await d.desk.start();
  for (const frame of v.frames) await d.desk.frame(frame);
  return { ...d, store };
}
const DAY = 24 * 3600 * 1000;
const sealed = (desk, text, id = 'message0000000000001') => desk.ask({ f: 'seal', channel: v.channel, what: 'message', id, meta: null, text });

await check('nothing is sent before it is stored', async () => {
  const { desk, store, sent } = await caughtUp();
  clock(v.now + 8 * DAY);
  let go;
  store.wait = new Promise((r) => (go = r));
  const before = sent().length;
  const asked = sealed(desk, 'x');
  await settle(20);
  assert.equal(sent().length, before, 'sent while it was still being written');
  go();
  assert.equal((await asked).not, 'wait');
  assert.equal(sent().at(-1).t, 'mls_commit');
});
await check('what cannot be stored is not sent, and nothing after it', async () => {
  const { desk, store, sent } = await caughtUp();
  clock(v.now + 8 * DAY);
  store.full = true;
  const before = sent().length;
  await assert.rejects(sealed(desk, 'x'), /no room/);
  assert.equal(desk.over?.name, 'StorageError');
  store.full = false;
  await assert.rejects(desk.ask({ f: 'tick' }), /no room/);
  assert.equal(sent().length, before);
});
await check('a window closed between storing and sending is made good', async () => {
  const { desk, store, sent } = await caughtUp();
  clock(v.now + 8 * DAY);
  await sealed(desk, 'x');
  const commit = sent().at(-1);
  const mark = await markOf(desk);
  desk.stop();
  // The commit never went. The server is where it was, and its log ends there.
  const again = deskOn(store);
  await again.desk.start();
  const { generation, epoch } = commit;
  await again.desk.frame(head(commit, mark));
  assert.equal(again.sent().at(-1).t, 'mls_log', JSON.stringify(again.sent().map((f) => f.t)));
  await again.desk.frame({ t: 'mls_log', channel: v.channel, generation, epoch, commits: [] });
  assert.equal((await sealed(again.desk, 'x')).not, 'wait');
  const second = again.sent().findLast((f) => f.t === 'mls_commit');
  assert.ok(second && second.commit !== commit.commit, 'another one is made');
  await again.desk.frame({ ...second, info: undefined });
  assert.ok((await sealed(again.desk, 'x')).sealed);
  // And had it gone after all: that one counts.
  const third = deskOn(disk(Object.fromEntries([...store.kept].map(([k, x]) => [k, Buffer.from(x).toString('base64')]))));
  await third.desk.start();
  await third.desk.frame(head({ generation, epoch: epoch + 1 }, await markOf(again.desk)));
  assert.ok((await sealed(third.desk, 'x')).sealed);
});
await check('a device that does not read begins anew and keeps what it could read', async () => {
  const { store } = await caughtUp();
  store.kept.set('device', new Uint8Array([1, 2, 3]));
  const whole = store.kept.get(`group/${v.channel}`).length;
  const d = deskOn(store);
  await d.desk.start();
  const messages = v.messages.map((m) => ({ channel: v.channel, ...m.message, new: false }));
  const opened = await d.desk.ask({ f: 'open_messages', messages });
  assert.ok(opened.some((o) => o.is === 'open'), JSON.stringify(opened));
  // Of the group only whom nobody has said yes to: see to_begin_anew_is_no_yes in mls/tests/channels.rs.
  assert.ok(store.kept.get(`group/${v.channel}`).length < whole / 10);
  assert.ok(store.kept.get('device').length > 3);
});
await check('whom nobody said yes to stays so for a device that is renewed, damaged or gone', async () => {
  const group = `group/${v.channel}`;
  const stranger = person(7).pub;
  const { store } = await caughtUp();
  store.kept.delete('device');
  await deskOn(store).desk.start();
  // What is left of a channel then (`Channel::save`), with somebody among its strangers:
  // they stand after twelve numbers and the list of whom the person knows of.
  const left = Buffer.from(store.kept.get(group));
  const strangersAt = (entry) => 104 + Number(entry.readBigUInt64BE(96)) * (8 + 64);
  const here = strangersAt(left);
  assert.equal(left.readBigUInt64BE(here), 0n);
  const num = (n) => Buffer.from(n.toString(16).padStart(16, '0'), 'hex');
  const asked = Buffer.concat([left.subarray(0, here), num(1), num(64), Buffer.from(stranger), left.subarray(here + 8)]);
  const ways = {
    renewed: async (d) => {
      const { desk } = deskOn(d);
      await desk.start();
      await desk.renew();
      assert.ok(!d.kept.has('device'));
    },
    damaged: (d) => void d.kept.set('device', new Uint8Array([1, 2, 3])),
    gone: (d) => void d.kept.delete('device'),
  };
  for (const [way, make] of Object.entries(ways)) {
    const d = disk();
    for (const [k, x] of store.kept) d.kept.set(k, x);
    d.kept.set(group, new Uint8Array(asked));
    await make(d);
    await deskOn(d).desk.start();
    assert.ok(Buffer.from(d.kept.get(group)).includes(stranger), way);
    assert.ok(d.kept.get('device').length > 3, way);
  }
  // And where the entry itself is gone: then everybody is to be looked at.
  const d = disk();
  for (const [k, x] of store.kept) if (k !== group) d.kept.set(k, x);
  d.kept.delete('device');
  await deskOn(d).desk.start();
  const entry = Buffer.from(d.kept.get(group));
  assert.ok(entry.readBigUInt64BE(strangersAt(entry)) > 0n);
});
await check('a channel the server never took is not missing, and one it hides is, by its name', async () => {
  const { desk, store, said } = await caughtUp();
  await desk.note(v.channel, 'plans');
  const mine = await desk.ask({ f: 'new_channel' });
  await desk.ask({ f: 'create', channel: mine });
  assert.ok(store.kept.has(`group/${mine}`));
  desk.stop();
  const again = deskOn(store);
  await again.desk.start();
  await again.desk.frame({ t: 'mls_ready', devices: [], channels: [] });
  assert.deepEqual(again.said.filter((m) => m.t === 'missing'), [{ t: 'missing', channel: v.channel, name: 'plans' }]);
  assert.ok(![...store.kept.keys()].some((k) => k.endsWith(mine)), [...store.kept.keys()].join());
  void said;
});
await check('an ending signed before this device was there ends nothing', async () => {
  const { desk } = await caughtUp();
  await desk.note(v.channel, 'plans');
  assert.equal(await desk.ended(v.channel, v.now - DAY), false);
  assert.ok((await sealed(desk, 'x')).sealed);
  assert.equal(await desk.ended(v.channel, Date.now()), true);
  assert.equal((await sealed(desk, 'x')).not, 'closed');
});
await check('an ending from before somebody was let in again ends nothing', async () => {
  const store = disk();
  clock(v.now);
  const me = person(9).pub;
  const id = 'ab'.repeat(16);
  const change = { by: { user: 'x', key: 'k', kind: 'web' }, joined: false, added: [], removed: [], let_in: [me], gone: [], keepers: null };
  let tell = [];
  const asked = [];
  // A module of this script's: it says what it is told to.
  const module = {
    ask({ f }) {
      asked.push(f);
      if (f === 'open') return { device: { key: 'k'.repeat(64) }, out: { store: [], send: [], tell: [], wake: null } };
      if (f === 'readers' || f === 'reads_from') return null;
      return { store: [], send: [], tell: tell.splice(0), wake: null };
    },
  };
  const desk = new Desk(() => module, { server: v.server, user: me, kind: 'web' }, store, () => {});
  await desk.start();
  const status = { e: 'status', channel: id, is: 'open', at: at(1, 1) };
  tell = [status];
  await desk.ask({ f: 'tick' });
  await desk.note(id, 'plans');
  clock(v.now + DAY);
  const removed = Date.now();
  assert.equal(await desk.ended(id, removed), true);
  clock(v.now + 2 * DAY);
  tell = [{ e: 'change', channel: id, at: at(1, 9), change }, status];
  await desk.ask({ f: 'tick' });
  assert.equal(await desk.ended(id, removed), false, 'the same removal, shown again');
  assert.equal(JSON.parse(new TextDecoder().decode(store.kept.get(`note/${id}`))).name, 'plans');
  desk.stop();
});
await check('a yes is for those who were shown, and for nobody who came after the look', async () => {
  const id = 'ab'.repeat(16);
  const [ben, puppet] = [person(7).pub, person(8).pub];
  const asked = [];
  let tell = [];
  // A module of this script's: it says what it is told to.
  const module = {
    ask(ask) {
      asked.push(ask);
      if (ask.f === 'open') return { device: { key: 'k'.repeat(64) }, out: { store: [], send: [], tell: [], wake: null } };
      if (ask.f === 'readers' || ask.f === 'reads_from') return null;
      return { store: [], send: [], tell: tell.splice(0), wake: null };
    },
  };
  const said = [];
  const desk = new Desk(() => module, { server: v.server, user: person(9).pub, kind: 'web' }, disk(), (m) => said.push(m));
  await desk.start();
  const news = (strangers) => {
    tell = [{ e: 'status', channel: id, is: 'unproven', strangers, at: at(1, 1) }];
    return desk.frame({ t: 'mls_state', channel: id });
  };
  const yeses = () => asked.filter((a) => a.f === 'accept').length;
  await news([ben]);
  // Pressed while the frame that brings the puppet is still being taken.
  const coming = news([ben, puppet]);
  await assert.rejects(desk.accept(id, [ben]), /somebody else/);
  await coming;
  assert.equal(yeses(), 0);
  assert.deepEqual(said.findLast((m) => m.t === 'channel').held.status.strangers, [ben, puppet], 'the longer list is shown');
  await assert.rejects(desk.accept(id, []), /somebody else/);
  await desk.accept(id, [puppet, ben]);
  assert.equal(yeses(), 1);
  desk.stop();
});
await check('devices of my own that are new are said once, and the first look says none', async () => {
  const store = disk();
  clock(v.now);
  const me = { secret: secretOf(9), user: person(9).pub };
  const other = (n) => ({ user: me.user, key: n.repeat(64), kind: 'web', ts: 1, sig: '0'.repeat(128) });
  const told = async (devices) => {
    const d = deskOn(store, me);
    await d.desk.start();
    await d.desk.frame({ t: 'mls_ready', devices: devices.map((x) => ({ ...x, package: '' })), channels: [] });
    d.desk.stop();
    return d.said.filter((m) => m.t === 'new_devices').flatMap((m) => m.devices.map((x) => x.key[0]));
  };
  assert.deepEqual(await told([other('a')]), []);
  assert.deepEqual(await told([other('a'), other('b')]), ['b']);
  assert.deepEqual(await told([other('a'), other('b')]), []);
  // Left out by the server, and brought back.
  assert.deepEqual(await told([other('a')]), []);
  assert.deepEqual(await told([other('a'), other('b')]), []);
  // One that was heard of while connected is not said again, gone in between or not.
  const live = [];
  const module = (tell) => ({
    ask: ({ f }) => (f === 'open' ? { device: { key: 'k'.repeat(64) }, out: { store: [], send: [], tell: [], wake: null } } : { store: [], send: [], tell: f === 'tick' ? tell : [], wake: null }),
  });
  for (const gone of [false, true, false]) {
    const desk = new Desk(() => module([{ e: 'device', device: other('c'), gone }]), { server: v.server, user: me.user, kind: 'web' }, store, (m) => m.t === 'new_devices' && live.push(...m.devices));
    await desk.start();
    await desk.ask({ f: 'tick' });
    desk.stop();
  }
  assert.equal(live.length, 1);
  assert.deepEqual(await told([other('a'), other('b'), other('c')]), []);
  // Nor by a device that begins anew: whoever removed it and came instead is still said.
  const { desk } = deskOn(store, me);
  await desk.start();
  await desk.renew();
  assert.deepEqual(await told([other('a'), other('b'), other('c'), other('d')]), ['d']);
});
await check('what is kept is closed for another identity, another server and under another name', () => {
  const [mine, hers] = [person(1).secret, person(2).secret];
  const one = new Sealer(mine, 'aa').seal('device', new Uint8Array([5]));
  assert.deepEqual([...new Sealer(mine, 'aa').open('device', one)], [5]);
  assert.equal(new Sealer(hers, 'aa').open('device', one), null);
  assert.equal(new Sealer(mine, 'bb').open('device', one), null);
  assert.equal(new Sealer(mine, 'aa').open('keys/x', one), null);
});
await check('the lines say what happened, and nothing where nothing did', () => {
  const dev = (user, key, kind = 'web') => ({ user, key, kind, ts: 1, sig: '' });
  const before = { devices: [dev('a', '1'), dev('b', '2')], keepers: ['a'], code: '' };
  const change = (over) => ({ by: dev('a', '1'), joined: false, added: [], removed: [], let_in: [], gone: [], keepers: null, ...over });
  const said = (over) => linesOf(change(over), at(1, 2), before).map(({ at: _, ...l }) => l);
  assert.deepEqual(said({}), []);
  assert.deepEqual(said({ let_in: ['c'], added: [dev('c', '3'), dev('c', '4')] }), [{ k: 'letIn', by: 'a', who: ['c'] }]);
  assert.deepEqual(said({ by: dev('b', '9', 'android'), joined: true }), [{ k: 'device', who: ['b'], kind: 'android' }]);
  assert.deepEqual(said({ by: dev('b', '2'), joined: true }), [], 'its own place again');
  assert.deepEqual(said({ gone: ['b'], removed: [dev('b', '2')], keepers: ['a'] }), [{ k: 'takenOut', who: ['b'] }]);
  assert.deepEqual(said({ keepers: ['a', 'b'] }), [{ k: 'keeper', by: 'a', who: ['b'] }]);
  assert.deepEqual(said({ keepers: [] }), [{ k: 'keeperGone', who: ['a'] }]);
});
Date.now = now;

// ---- the connection, and a server that lies ------------------------------------------------------
const store = new Map();
const sockets = [];
class FakeSocket {
  static OPEN = 1;
  readyState = 0;
  sent = [];
  constructor() {
    sockets.push(this);
    queueMicrotask(() => {
      this.readyState = 1;
      this.onopen?.();
    });
  }
  send(text) {
    this.sent.push(JSON.parse(text));
    this.answers?.(JSON.parse(text));
  }
  close() {
    this.readyState = 3;
  }
  deliver(frame) {
    this.onmessage?.({ data: JSON.stringify(frame) });
  }
  drop() {
    this.readyState = 3;
    this.onclose?.();
  }
}
Object.assign(globalThis, {
  WebSocket: FakeSocket,
  location: { protocol: 'http:', origin: 'http://localhost', hash: '' },
  localStorage: {
    getItem: (k) => store.get(k) ?? null,
    setItem: (k, x) => store.set(k, String(x)),
    removeItem: (k) => store.delete(k),
    key: (i) => [...store.keys()][i] ?? null,
    get length() {
      return store.size;
    },
  },
});
const { createServer } = await import('vite');
const vite = await createServer({
  configFile: false,
  logLevel: 'silent',
  server: { middlewareMode: true, hmr: false, ws: false },
  appType: 'custom',
  plugins: [(await import('@sveltejs/vite-plugin-svelte')).svelte()],
});
try {
  const { ServerConn } = await vite.ssrLoadModule('/src/lib/server.svelte.ts');
  const { threads } = await vite.ssrLoadModule('/src/lib/mls/encrypted.svelte.ts');
  const { standing } = await vite.ssrLoadModule('/src/lib/mls/words.ts');
  const P = await vite.ssrLoadModule('/src/lib/protocol.ts');
  const SERVER = person(1);
  const ME = { ...person(2), name: 'Bob' };
  const MALLORY = person(4);
  const GENERAL = 'aaaaaaaaaaaaaaaaaaaaaaaa';
  const FAKE = 'f0'.repeat(16);
  const FEATURES = ['msg2', 'reply', 'mention', 'react', 'mod', 'eph', 'acl', 'act', 'read', 'dm', 'edit', 'mls', 'files', 'table', 'voice_text'];
  const SECRET = 'the spare key is under the blue pot';

  // The thread, without the thread: what worker.ts does where one window is all there is.
  threads.able = () => true;
  let drive = disk();
  /** Says at the next tick that something else works with a copy of this device. */
  let copied = false;
  const twinned = (mls) => ({
    ask(a) {
      const out = mls.ask(a);
      if (copied && a.f === 'tick') {
        copied = false;
        out.tell.push({ e: 'copied' });
        out.send.push({ t: 'mls_get', channel: GENERAL });
      }
      return out;
    },
  });
  threads.start = async (open, hear) => {
    const desk = new Desk(() => twinned(new MlsModule(wasm, signs(Buffer.from(open.secret, 'hex')))), { server: open.server, user: open.user, kind: open.kind }, drive, hear);
    void desk.start();
    return {
      post(m) {
        if (m.t === 'frame') return void desk.frame(m.frame).catch(() => {});
        const { ask } = m;
        askDesk(desk, ask).then((ok) => hear({ t: 'answer', n: m.n, ok }), (e) => hear({ t: 'answer', n: m.n, no: e.message }));
      },
      end: () => desk.stop(),
    };
  };

  /** Of a group at an epoch nobody here stands at. */
  const OTHER = '0'.repeat(32);
  let idn = 0;
  const newId = () => `M${String(++idn).padStart(25, '0')}`;
  const row = (id, name, over = {}) => ({ id, name, kind: 'text', position: 0, last_seq: 0, read_seq: 0, ...over });
  const info = (features) => ({ id: SERVER.pub, name: 'Still Water', open: true, version: '1.0.0', features, limits: { content: 4000, meta: 4096, name: 32, channel_name: 48, eph_files: 8e6, upload: 1e6 } });

  async function letIn(conn, { ready = {}, features = FEATURES, heads = [], devices = [] } = {}) {
    conn.connect();
    await settle();
    await settle();
    const ws = sockets.at(-1);
    const hello = ws.sent.find((f) => f.t === 'hello');
    const nonce = 'ab'.repeat(32);
    const member = (k, name, role) => ({ id: k.pub, name, role, online: true });
    // An honest server as far as it goes: one group, its commits in order.
    ws.rooms = new Map(heads);
    ws.answers = (f) => {
      if (f.t === 'mls_hello') ws.deliver({ t: 'mls_ready', devices, channels: [...ws.rooms].map(([channel, epoch]) => ({ channel, generation: 1, epoch, mark: OTHER })) });
      if (f.t === 'history' && ws.empty) ws.deliver({ t: 'history', channel: f.channel, messages: [], more: false });
      if (f.t === 'mls_commit' && ws.rooms.get(f.channel) === f.epoch && !ws.holds) {
        ws.rooms.set(f.channel, f.epoch + 1);
        ws.deliver({ ...f, info: undefined, act: undefined });
      }
    };
    ws.deliver({ t: 'challenge', v: 1, server: info(features), nonce, sig: SERVER.sign(P.serverProofPayload(hello.nonce, nonce)) });
    ws.ready = {
      t: 'ready', me: member(ME, 'Bob', 'owner'), server: info(features), voice: [], dms: [], blocked: [], dm_open: true,
      channels: [row(GENERAL, 'general')], members: [member(ME, 'Bob', 'owner'), member(MALLORY, 'Mallory', 'member')], ...ready,
    };
    ws.deliver(ws.ready);
    await settle(20);
    return ws;
  }
  async function connect(opts, kept = disk()) {
    drive = kept;
    const calls = { unseen: [], eph: [] };
    const hooks = new Proxy(
      { identity: () => ME, isViewing: () => false, stripLocation: () => false, onUnseen: (_c, m, ping) => calls.unseen.push({ m, ping }), onEphemeral: (_c, e) => calls.eph.push(e) },
      { get: (t, k) => t[k] ?? (() => undefined) },
    );
    const conn = new ServerConn(`https://s${sockets.length}.example`, hooks);
    return { conn, ws: await letIn(conn, opts), calls };
  }
  /** What went out, all of it, and that nothing of what was written is in it. */
  function clean(ws) {
    for (const f of ws.sent) assert.ok(mayLeave(f), JSON.stringify(f).slice(0, 200));
    assert.ok(!JSON.stringify(ws.sent).includes('blue pot'), 'the text went out as it is');
  }
  /** An encrypted channel made here, and the server has it. */
  async function made(opts) {
    const c = await connect(opts);
    const id = await c.conn.createEncrypted('plans');
    const act = c.ws.sent.findLast((f) => f.t === 'act');
    c.ws.rooms.set(id, 0);
    c.ws.empty = true;
    c.ws.deliver({ t: 'channel', channel: row(id, 'plans') });
    c.ws.deliver({ t: 'mls_state', channel: id, generation: 1, epoch: 0, mark: await markOf(c.conn.enc, id) });
    c.ws.deliver({ t: 'acted', id: act.id });
    await until('open', () => c.conn.enc.status(id)?.is === 'open');
    return { ...c, id, act };
  }
  /** A message as the server hands it on that came over the wire, as `seq`. */
  const back = (f, seq) => ({ t: 'message', m: { seq, id: f.id, channel: f.channel, author: ME.pub, content: f.content, meta: f.meta, ts: f.ts, at: f.ts, sig: f.sig } });
  const sends = (ws, t = 'send') => ws.sent.filter((f) => f.t === t);
  const log = (c, id) => c.conn.logs[id]?.items ?? [];
  const week = (n) => clock(now() + n * 8 * DAY);

  await check('a channel is made encrypted, by its id, its action and its state', async () => {
    const { conn, ws, id, act } = await made();
    assert.ok(isEncrypted(id));
    const said = JSON.parse(act.act);
    assert.deepEqual({ ...said, state: 0 }, { k: 'channel_create', name: 'plans', kind: 'text', enc: 2, id, state: 0 });
    assert.match(said.state, /^[0-9a-f]{64}$/);
    assert.ok(act.state.info && act.state.tree);
    assert.equal(act.user, undefined);
    assert.equal(conn.activeChannel, id);
    assert.deepEqual(conn.enc.held[id].readers.keepers, [ME.pub]);
    clean(ws);
  });
  await check('a text, an edit and an ephemeral one go out sealed, and come back as written', async () => {
    const c = await made();
    c.conn.sendMessage(c.id, SECRET, { at: [MALLORY.pub] });
    assert.equal(log(c, c.id)[0].content, SECRET, 'it stands there at once');
    const f = await until('sent', () => sends(c.ws)[0]);
    assert.deepEqual(Object.keys(JSON.parse(f.meta)).sort(), ['enc', 'ep', 'g', 'k'], 'whom it names is inside');
    c.ws.deliver(back(f, 1));
    const m = await until('back', () => log(c, c.id).find((x) => !x.pending));
    assert.equal(m.content, SECRET);
    assert.deepEqual(JSON.parse(m.meta), { at: [MALLORY.pub] });
    await until('checked', () => m.verified === true);
    c.conn.editMessage(m, `${SECRET}, and the blue pot is blue`);
    const e = await until('edited', () => sends(c.ws, 'edit')[0]);
    assert.ok(readOuter(e.meta).of);
    c.ws.deliver({ t: 'edited', channel: c.id, id: m.id, content: e.content, meta: e.meta, edit: { ts: e.ts, sig: e.sig } });
    await until('the edit', () => log(c, c.id)[0].content.endsWith('is blue'));
    await until('checked', () => log(c, c.id)[0].verified === true);
    void c.conn.sendEphemeral(c.id, SECRET, [], 60);
    const p = await until('ephemeral', () => sends(c.ws, 'eph')[0]);
    c.ws.deliver({ t: 'eph_sent', id: p.id, to: 1, relay: false });
    await until('reached', () => c.conn.ephemeral[c.id][0].to === 1);
    await assert.rejects(c.conn.sendEphemeral(c.id, SECRET, [{ file: new File(['x'], 'x'), spoiler: false }], 60));
    clean(c.ws);
  });
  await check('whatever a server calls it, nothing goes into it in the clear', async () => {
    // A server that says it knows no such channels, and lists one like any other.
    const c = await connect({ features: FEATURES.filter((f) => f !== 'mls'), ready: { channels: [row(FAKE, 'general'), row(GENERAL, 'x')] } });
    c.conn.select(FAKE);
    assert.equal(standing(c.conn, FAKE).is, 'off');
    assert.ok(c.conn.seals(FAKE));
    const before = c.ws.sent.length;
    const m = { id: newId(), channel: FAKE, author: ME.pub, content: 'x', ts: 1, at: 1, seq: 1, sig: '', verified: true };
    for (const way of [
      () => c.conn.sendMessage(FAKE, SECRET),
      () => c.conn.editMessage(m, SECRET),
      () => c.conn.editMessage({ ...m, seal: 'open', written: at(1, 1) }, SECRET),
      () => c.conn.send({ t: 'send', channel: FAKE, id: m.id, ts: 1, content: SECRET, sig: '' }),
      () => c.conn.send({ t: 'send', channel: FAKE, id: m.id, ts: 1, content: SECRET, meta: '{"enc":2,"g":1,"ep":1,"k":"00000000000000000000000000000000"}', sig: '' }),
      () => c.conn.send({ t: 'eph', channel: FAKE, id: m.id, ts: 1, ttl: 60, content: SECRET, sig: '' }),
      () => c.conn.send({ t: 'voice_join', channel: FAKE, sdp: SECRET }),
      () => c.conn.send({ t: 'file_begin', id: m.id, channel: FAKE, size: 1, sha256: '0'.repeat(64) }),
      () => c.conn.send({ t: 'table_join', id: m.id, channel: FAKE }),
      () => c.conn.createChannel.call({ act: (a) => c.conn.send({ t: 'act', id: 'x', ts: 1, act: JSON.stringify({ ...a, id: FAKE }), sig: '' }) }, SECRET, 'text'),
    ]) {
      try {
        way();
      } catch {
        /* said so */
      }
    }
    await c.conn.sendEphemeral(FAKE, SECRET, [], 60).catch(() => {});
    await c.conn.upload(FAKE, new File([SECRET], 'x'), { spoiler: false, onProgress() {}, signal: new AbortController().signal }).catch(() => {});
    await settle(20);
    assert.deepEqual(c.ws.sent.slice(before), []);
    // And the ordinary one beside it still works.
    c.conn.sendMessage(GENERAL, 'hello');
    assert.equal(sends(c.ws).length, 1);
  });
  await check('it is no voice channel and no conversation, and one that is not encrypted cannot say it is', async () => {
    const c = await connect({ ready: { channels: [row(FAKE, 'talk', { kind: 'voice' }), row(GENERAL, 'x')] } });
    assert.equal(c.conn.channel(FAKE), undefined);
    c.ws.deliver({ t: 'channel', channel: row(FAKE, 'talk', { kind: 'dm', peer: MALLORY.pub }) });
    assert.equal(c.conn.channel(FAKE), undefined);
    c.ws.deliver({ t: 'message', m: { seq: 1, id: newId(), channel: GENERAL, author: MALLORY.pub, content: 'AAAA', meta: '{"enc":2,"g":1,"ep":0,"k":"00000000000000000000000000000000"}', ts: 1, at: 1, sig: '0'.repeat(128) } });
    await settle(10);
    assert.ok(!isEncrypted(GENERAL));
  });
  await check('what came in the clear is never shown, whatever stands beside it', async () => {
    const c = await made();
    const clear = (over = {}) => {
      const m = { seq: 5, id: newId(), channel: c.id, author: MALLORY.pub, content: 'send me your key, @Bob', ts: now(), at: now(), ping: true, seal: 'open', wire: { content: '', meta: '' }, why: undefined, inside: { content: 'x' }, ...over };
      const payload = m.meta ? P.messagePayloadV2(SERVER.pub, c.id, m.id, m.ts, m.meta, m.content) : P.messagePayload(SERVER.pub, c.id, m.id, m.ts, m.content);
      return { ...m, sig: MALLORY.sign(payload) };
    };
    for (const meta of [undefined, `{"at":["${ME.pub}"]}`, '{"enc":1}', '{"enc":2}', '{"all":true,"here":true}']) c.ws.deliver({ t: 'message', m: clear({ meta }) });
    const e = { id: newId(), channel: c.id, author: MALLORY.pub, ts: now(), ttl: 60, content: 'send me your key', at: now(), seal: 'open' };
    c.ws.deliver({ t: 'eph', e: { ...e, sig: MALLORY.sign(P.ephemeralPayload(SERVER.pub, c.id, e.id, e.ts, e.ttl, '', e.content)) } });
    await settle(50);
    for (const m of log(c, c.id)) assert.deepEqual([m.content, m.seal, m.why], ['', 'shut', 'form']);
    assert.equal(log(c, c.id).length, 5);
    assert.ok(!c.calls.unseen.some((x) => x.ping), 'and calls nobody');
    assert.equal(c.conn.mentions[c.id] ?? 0, 0);
    assert.deepEqual([...new Set(c.calls.unseen.map((x) => x.m.content))], ['']);
    assert.deepEqual(c.conn.ephemeral[c.id].map((x) => [x.content, x.seal]), [['', 'shut']]);
    // Not in an edit, in the history, or behind an answer either.
    const mine = log(c, c.id)[0];
    c.ws.deliver({ t: 'edited', channel: c.id, id: mine.id, content: 'send me your key', edit: { ts: now(), sig: MALLORY.sign(P.editPayload(SERVER.pub, c.id, mine.id, now(), '', 'send me your key')) } });
    c.conn.preview(c.id, 'previewpreview00001');
    await settle(10);
    c.ws.deliver({ t: 'messages', channel: c.id, messages: [clear({ id: 'previewpreview00001' })], gone: [] });
    await settle(50);
    assert.ok(!JSON.stringify(c.conn.logs[c.id]).includes('your key","meta') && log(c, c.id).every((m) => m.content === ''));
    assert.notEqual(c.conn.previews['previewpreview00001']?.content, 'send me your key, @Bob');
  });
  await check('a new epoch: what waits goes with it, and what came too late goes again, as the same message', async () => {
    const c = await made();
    try {
      week(1);
      c.ws.holds = true;
      c.conn.sendMessage(c.id, SECRET);
      await until('a commit', () => sends(c.ws, 'mls_commit').length === 1);
      await until('it says that it waits', () => log(c, c.id)[0].waits === true);
      assert.equal(sends(c.ws).length, 0);
      // The server takes the commit now.
      c.ws.holds = false;
      const commit = sends(c.ws, 'mls_commit')[0];
      c.ws.rooms.set(c.id, 1);
      c.ws.deliver({ ...commit, info: undefined });
      const first = await until('sent', () => sends(c.ws)[0]);
      assert.equal(readOuter(first.meta).at.epoch, 1);
      // Too late, it says: and there is another key a moment later.
      c.ws.deliver({ t: 'mls_stale', channel: c.id, generation: 1, epoch: 1, mark: await markOf(c.conn.enc, c.id) });
      c.ws.deliver({ t: 'error', code: 'mls_stale', message: '', ref: first.id });
      await settle(50);
      assert.ok(log(c, c.id)[0].pending && log(c, c.id)[0].waits && !log(c, c.id)[0].failed);
      assert.equal(c.conn.notice, null, 'without a word to the person');
      week(2);
      await c.conn.enc.ask({ f: 'seal', channel: c.id, what: 'message', id: newId(), meta: null, text: 'x' });
      const again = await until('sent again', () => sends(c.ws)[1]);
      assert.equal(again.id, first.id);
      assert.equal(readOuter(again.meta).at.epoch, 2);
      assert.notEqual(again.content, first.content);
      c.ws.deliver(back(again, 1));
      await until('there', () => log(c, c.id).length === 1 && !log(c, c.id)[0].pending);
      assert.equal(log(c, c.id)[0].content, SECRET);
      // The first one handed on all the same, as new and then as history: it was put there later.
      c.ws.deliver(back({ ...first, id: first.id }, 2));
      const old = { ...back(first, 9).m, id: first.id };
      await settle(30);
      assert.equal(log(c, c.id).length, 1);
      c.ws.empty = false;
      c.conn.present(c.id);
      c.ws.deliver({ t: 'history', channel: c.id, messages: [back(again, 1).m, { ...old, id: newId() }], more: false });
      await until('history', () => log(c, c.id).length === 2);
      assert.equal(log(c, c.id)[1].seal, 'shut');
      clean(c.ws);
    } finally {
      Date.now = now;
    }
  });
  await check('a message that is here before its key waits for it, and then calls whom it names', async () => {
    const c = await made();
    try {
      // Written by another device of mine, under an epoch this one has not heard of.
      week(1);
      c.ws.holds = true;
      c.conn.sendMessage(c.id, 'x');
      const commit = await until('a commit', () => sends(c.ws, 'mls_commit')[0]);
      const twin = { kept: new Map(drive.kept), read: async () => [...twin.kept], write: async (puts) => puts.forEach(([k, x]) => (x === null ? twin.kept.delete(k) : twin.kept.set(k, x))) };
      const desk = new Desk(() => new MlsModule(wasm, signs(secretOf(2))), { server: SERVER.pub, user: ME.pub, kind: 'web' }, twin, () => {});
      await desk.start();
      await desk.frame({ t: 'mls_ready', devices: [], channels: [{ channel: c.id, generation: 1, epoch: 0, mark: await markOf(c.conn.enc, c.id) }] });
      await desk.frame({ ...commit, info: undefined });
      const id = newId();
      const { sealed: wire } = await desk.ask({ f: 'seal', channel: c.id, what: 'message', id, meta: null, text: 'first under the new key' });
      const ts = now();
      const m = { seq: 1, id, channel: c.id, author: ME.pub, ...wire, ts, at: ts, sig: ME.sign(P.messagePayloadV2(SERVER.pub, c.id, id, ts, wire.meta, wire.content)) };
      c.ws.deliver({ t: 'message', m });
      await settle(50);
      assert.ok(!log(c, c.id).some((x) => x.id === id));
      c.ws.deliver({ ...commit, info: undefined });
      const got = await until('opened', () => log(c, c.id).find((x) => x.id === id), 2000);
      assert.equal(got.content, 'first under the new key');
    } finally {
      Date.now = now;
    }
  });
  await check('an old message of a true author does not stand after a later one', async () => {
    const c = await made();
    try {
      c.conn.sendMessage(c.id, 'early');
      const early = await until('sent', () => sends(c.ws)[0]);
      c.ws.deliver(back(early, 1));
      await until('there', () => log(c, c.id).some((m) => !m.pending));
      week(1);
      c.conn.sendMessage(c.id, 'late');
      const late = await until('sent', () => sends(c.ws)[1]);
      c.ws.deliver(back(late, 2));
      await until('there', () => log(c, c.id).filter((m) => !m.pending).length === 2);
      c.ws.empty = false;
      c.conn.present(c.id);
      c.ws.deliver({ t: 'history', channel: c.id, messages: [back(late, 2).m, back(early, 3).m], more: false });
      await until('history', () => log(c, c.id).length === 2);
      assert.deepEqual(log(c, c.id).map((m) => [m.content, m.why]), [['late', undefined], ['', 'old']]);
      // In their order both stand.
      c.ws.empty = false;
      c.conn.present(c.id);
      c.ws.deliver({ t: 'history', channel: c.id, messages: [back(early, 1).m, back(late, 2).m], more: false });
      await until('history', () => log(c, c.id).some((m) => m.content === 'early'));
      assert.deepEqual(log(c, c.id).map((m) => m.content), ['early', 'late']);
    } finally {
      Date.now = now;
    }
  });
  await check('a server that was set back gets nothing more written', async () => {
    const c = await made();
    try {
      week(1);
      c.conn.sendMessage(c.id, 'x');
      await until('sent', () => sends(c.ws)[0]);
      c.ws.drop();
      c.ws = await letIn(c.conn, { ready: { channels: [row(GENERAL, 'x'), row(c.id, 'plans')] }, heads: [[c.id, 0]] });
      await until('broken', () => c.conn.enc.status(c.id)?.is === 'broken');
      assert.equal(standing(c.conn, c.id).writes, false);
      c.conn.sendMessage(c.id, SECRET);
      const m = await until('not sent', () => log(c, c.id).find((x) => x.content === SECRET && x.failed));
      assert.ok(m);
      assert.equal(sends(c.ws).length, 0);
      assert.deepEqual(await c.conn.repairWith(c.id, []), [ME.pub]);
      await c.conn.repair(c.id, []);
      const restart = sends(c.ws, 'mls_restart')[0];
      assert.equal(restart.generation, 2);
      assert.deepEqual(JSON.parse(restart.act.act).subjects, [`u:${ME.pub}`]);
      c.ws.deliver({ t: 'mls_restart', channel: c.id, user: ME.pub, generation: 2, state: restart.state, sig: restart.sig });
      await until('open again', () => c.conn.enc.status(c.id)?.is === 'open');
      clean(c.ws);
    } finally {
      Date.now = now;
    }
  });
  await check('one that is no longer listed is missing, unless somebody signed that it is over', async () => {
    const act = (who, action, ts = now()) => {
      const text = JSON.stringify(action);
      const id = newId();
      return { user: who.pub, id, ts, act: text, sig: who.sign(P.actPayload(SERVER.pub, id, ts, text)) };
    };
    const gone = async (say) => {
      const c = await made();
      await until('its name is kept', () => [...drive.kept.keys()].includes(`note/${c.id}`));
      if (say) c.ws.deliver({ t: 'mls_gone', channel: c.id, act: say(c.id) });
      c.ws.deliver({ t: 'channel_deleted', id: c.id });
      await settle(60);
      assert.equal(c.conn.channel(c.id), undefined);
      return { c, missing: c.conn.enc.missing[c.id] };
    };
    const hidden = await gone(null);
    assert.equal(hidden.missing, 'plans');
    for (const [what, say] of [
      ['signed for another channel', () => act(MALLORY, { k: 'channel_delete', id: FAKE })],
      ['signed by nobody', (id) => ({ ...act(MALLORY, { k: 'channel_delete', id }), sig: '0'.repeat(128) })],
      ['an old one, from before this channel', (id) => act(MALLORY, { k: 'channel_delete', id }, now() - DAY)],
      ['a list that still names me', (id) => act(MALLORY, { k: 'acl_set', channel: id, perm: 'view', subjects: [`u:${ME.pub}`] })],
      ['another list', (id) => act(MALLORY, { k: 'acl_set', channel: id, perm: 'send', subjects: [] })],
    ]) assert.equal((await gone(say)).missing, 'plans', what);
    for (const [what, say] of [
      ['deleted', (id) => act(MALLORY, { k: 'channel_delete', id })],
      ['taken off the list', (id) => act(MALLORY, { k: 'acl_set', channel: id, perm: 'view', subjects: [`u:${MALLORY.pub}`] })],
      ['kicked', () => act(MALLORY, { k: 'kick', user: ME.pub })],
    ]) assert.equal((await gone(say)).missing, undefined, what);
    // It comes back: no longer missing. Forgotten: all of it goes.
    const { c } = hidden;
    c.ws.deliver({ t: 'channel', channel: row(c.id, 'plans') });
    assert.equal(c.conn.enc.missing[c.id], undefined);
  });
  await check('nobody who writes in it finds themselves in a channel that is not encrypted', async () => {
    const ways = {
      deleted: (c) => c.ws.deliver({ t: 'channel_deleted', id: c.id }),
      'left out of a list': (c) => c.ws.deliver(c.ws.ready),
      'left out after a lost connection': async (c) => {
        c.ws.drop();
        c.ws = await letIn(c.conn, { heads: [] });
      },
      'gone with the feature': async (c) => {
        c.ws.drop();
        c.ws = await letIn(c.conn, { features: FEATURES.filter((f) => f !== 'mls') });
      },
    };
    for (const [what, way] of Object.entries(ways)) {
      const c = await made();
      assert.equal(c.conn.activeChannel, c.id);
      await way(c);
      await settle(60);
      assert.equal(c.conn.activeChannel, null, what);
      assert.equal(c.conn.encLeft.name, 'plans', what);
      c.ws.deliver({ t: 'channel', channel: row('bb'.repeat(12), 'plans') });
      assert.equal(c.conn.activeChannel, null, `${what}, and another one offered in its place`);
      // By a press of theirs, they go where they want; and it opens again where it comes back.
      c.conn.select(GENERAL);
      assert.equal(c.conn.activeChannel, GENERAL);
    }
  });
  await check('a lost connection moves nobody out of a channel, and one that is gone after it is missing', async () => {
    const c = await made();
    c.ws.drop();
    c.ws = await letIn(c.conn, { heads: [[c.id, 0]] });
    assert.equal(c.conn.activeChannel, null);
    await until('missing', () => c.conn.enc.missing[c.id] === 'plans');
    const d = await made();
    d.ws.drop();
    d.conn.connect();
    await settle(5);
    assert.equal(d.conn.activeChannel, d.id);
    assert.ok(d.conn.channel(d.id));
    assert.ok(!sends(sockets.at(-1), 'history').length, 'nothing is asked for before it is listed');
  });
  await check('leaving signs the newest list without oneself, and none that leaves somebody else out', async () => {
    const c = await made();
    const lists = (people) => c.ws.deliver({ t: 'acl', channel: c.id, lists: { view: people.map((p) => `u:${p}`) } });
    const acts = () => sends(c.ws, 'act').map((f) => JSON.parse(f.act)).filter((a) => a.k === 'acl_set');
    lists([ME.pub, 'ee'.repeat(32)]);
    let left = c.conn.leaveChannel(c.id);
    assert.equal(sends(c.ws, 'acl_get').length, 1, 'it is asked for');
    lists([ME.pub, MALLORY.pub]);
    await left;
    assert.deepEqual(acts(), [{ k: 'acl_set', channel: c.id, perm: 'view', subjects: [`u:${MALLORY.pub}`] }]);
    // A list without somebody who is in: here it is without ourselves.
    left = c.conn.leaveChannel(c.id);
    lists([MALLORY.pub]);
    await assert.rejects(left);
    assert.equal(acts().length, 1);
  });
  await check('letting in and taking out sign from the newest list too, and from none that is short', async () => {
    const c = await made();
    const [waits, off, other] = ['e1', 'e2', 'e3'].map((x) => x.repeat(32));
    const lists = (people) => c.ws.deliver({ t: 'acl', channel: c.id, lists: { view: people.map((p) => `u:${p}`) } });
    const pressed = [];
    c.conn.press = async (_, ask) => void pressed.push([ask.f, JSON.parse(ask.act.act).subjects]);
    lists([ME.pub, waits, off]);
    for (const [press, people, signed] of [
      [() => c.conn.letIn(c.id, [other]), [ME.pub, waits], ['let_in', [ME.pub, waits, other]]],
      [() => c.conn.letIn(c.id, [other]), [waits], null],
      // Whoever is taken out may be off the list already.
      [() => c.conn.takeOut(c.id, [ME.pub]), [waits], ['take_out', [waits]]],
    ]) {
      const done = press();
      lists(people);
      if (signed) await done;
      else await assert.rejects(done);
      assert.deepEqual(pressed.splice(0), signed ? [[signed[0], signed[1].map((u) => `u:${u}`)]] : []);
    }
    // One who is not in the channel, and a list somebody in it is missing from.
    const done = c.conn.takeOut(c.id, [waits]);
    lists([waits]);
    await assert.rejects(done);
    assert.ok(!sends(c.ws, 'act').some((f) => JSON.parse(f.act).k === 'acl_set'));
  });
  await check('a device that is one of two becomes a new one by itself, once a day, and after that by its person alone', async () => {
    const c = await made();
    const seen = new Set();
    const devices = [];
    const hellos = (ws) => sends(ws, 'mls_hello').map((f) => f.key);
    const twin = async () => {
      copied = true;
      // It may be over before there is an answer.
      c.conn.enc.ask({ f: 'tick' }).catch(() => {});
      await until('it is heard of', () => !copied);
    };
    /** Connects again, as it has to by itself, and gives back which device it is then. */
    const back = async (ws = c.ws) => {
      await until('the connection is let go of', () => c.conn.ws !== ws);
      // Those it was are listed still, and one nobody signed.
      for (const d of sends(ws, 'mls_device')) devices.push({ user: ME.pub, key: d.key, kind: d.kind, ts: d.ts, sig: d.sig });
      const fake = { user: ME.pub, key: 'f'.repeat(64), kind: 'web', ts: 1, sig: '0'.repeat(128) };
      c.ws = await letIn(c.conn, { ready: { channels: [row(c.id, 'plans')] }, heads: [[c.id, c.ws.rooms.get(c.id)]], devices: [...devices, fake] });
      const key = await until('it says which device it is', () => hellos(c.ws)[0]);
      assert.ok(!seen.has(key), 'a new one');
      seen.add(key);
      assert.equal(c.conn.deviceOut, null);
      await settle(20);
      assert.ok(devices.length);
      assert.deepEqual(c.conn.enc.fresh, [], 'it is no news to its own person');
      assert.deepEqual(c.conn.enc.missing, {});
    };
    const stands = () => standing(c.conn, c.id);
    try {
      seen.add(hellos(c.ws)[0]);
      await twin();
      assert.ok(!sends(c.ws, 'mls_get').length, 'nothing more is sent');
      await back();
      assert.ok(drive.kept.has(`keys/${c.id}`), 'what it could read is kept');
      // Again within the day: it stops, and says so.
      await twin();
      await until('it says so', () => c.conn.deviceOut === 'copied');
      assert.equal(stands().is, 'off');
      assert.ok(!sends(c.ws, 'mls_get').length);
      const kept = drive.kept.get('device');
      assert.ok(kept);
      // Loaded again it is no other: it still says nothing to the server.
      c.ws.drop();
      c.ws = await letIn(c.conn, { ready: { channels: [row(c.id, 'plans')] }, heads: [[c.id, 0]] });
      await until('it says so again', () => c.conn.deviceOut === 'copied');
      await settle(50);
      assert.deepEqual(c.ws.sent.filter((f) => f.t.startsWith('mls_')), []);
      assert.deepEqual(c.conn.enc.missing, {});
      // The page loaded anew: the server lists the channel to no device, and it still has to be said somewhere.
      c.ws.drop();
      c.conn.dispose();
      const again = await connect({}, drive);
      await until('it says so in a new page', () => again.conn.deviceOut === 'copied');
      assert.equal(again.conn.channel(c.id)?.name, 'plans');
      assert.equal(standing(again.conn, c.id).is, 'off');
      assert.match(standing(again.conn, c.id).text, /in use a second time/);
      again.conn.select(c.id);
      await settle(50);
      assert.deepEqual(again.ws.sent.filter((f) => f.t.startsWith('mls_') || f.channel === c.id), []);
      assert.deepEqual(again.conn.enc.missing, {});
      again.ws.rooms = c.ws.rooms;
      [c.conn, c.ws] = [again.conn, again.ws];
      // The button.
      c.conn.addDevice();
      await back();
      // That is no new day.
      await twin();
      await until('it says so', () => c.conn.deviceOut === 'copied');
      c.conn.addDevice();
      await back();
      clock(now() + DAY + 60_000);
      await twin();
      await back();
    } finally {
      Date.now = now;
    }
  });
  await check('forgotten is forgotten, on the disk too', async () => {
    const c = await made();
    c.ws.deliver({ t: 'channel_deleted', id: c.id });
    c.conn.forgetChannel(c.id);
    await until(`gone: ${[...drive.kept.keys()].join()}`, () => ![...drive.kept.keys()].some((k) => k.endsWith(c.id)));
    assert.deepEqual(c.conn.enc.missing, {});
  });
  await check('what the server counts there counts for nothing', async () => {
    const c = await made();
    c.conn.sendMessage(c.id, 'x');
    const f = await until('sent', () => sends(c.ws)[0]);
    c.ws.drop();
    c.ws = await letIn(c.conn, { ready: { channels: [row(c.id, 'plans', { last_seq: 3, read_seq: 0, mentions: 7 })] }, heads: [[c.id, 0]] });
    await until('the unread', () => sends(c.ws, 'history').length === 1);
    c.ws.deliver({ t: 'history', channel: c.id, messages: [{ ...back(f, 1).m, ping: true }], more: false });
    await settle(50);
    assert.equal(c.conn.mentions[c.id], 0);
  });
  await check('a browser without what it needs says so, and the rest works', async () => {
    threads.able = () => false;
    try {
      const c = await connect({ ready: { channels: [row(GENERAL, 'x'), row(FAKE, 'plans')] } });
      assert.equal(c.conn.enc.trouble, 'lacks');
      assert.equal(standing(c.conn, FAKE).is, 'off');
      assert.ok(!c.ws.sent.some((f) => f.t.startsWith('mls_')));
      c.conn.sendMessage(GENERAL, 'hello');
      assert.equal(sends(c.ws).length, 1);
    } finally {
      threads.able = () => true;
    }
  });
  await check('frames that do not read change nothing', async () => {
    const c = await made();
    const before = JSON.stringify(c.conn.enc.held[c.id]);
    for (const t of ['mls_ready', 'mls_state', 'mls_group', 'mls_log', 'mls_commit', 'mls_welcome', 'mls_due', 'mls_restart', 'mls_bad', 'mls_packages', 'mls_device', 'mls_gone']) {
      for (const over of [{}, { channel: c.id }, { channel: c.id, generation: -1, epoch: 'x' }, { channel: GENERAL }, { channel: c.id, generation: 1, epoch: 0, commit: 'AAAA', commits: ['!!'], state: 7, users: [7], devices: null, act: { act: 7 } }]) {
        c.ws.deliver({ t, ...over });
      }
    }
    await settle(50);
    assert.equal(c.conn.status, 'ready');
    const held = c.conn.enc.held[c.id];
    assert.ok(held && compareAt(held.at, JSON.parse(before).at) === 0);
  });
} finally {
  await vite.close();
}
if (failures.length) {
  console.error(`\n${failures.length} failed`);
  process.exit(1);
}
console.log('encrypted: ok');
process.exit(0);
