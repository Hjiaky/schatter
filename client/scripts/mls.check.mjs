// Self-check for the module of encrypted channels (src/lib/mls): `node scripts/mls.check.mjs`.
//
// The same disk, frames and messages as mls/tests/vectors.rs gives the Rust side, and the same
// bytes, code and words out of them. With a path after it, writes there what the module makes
// itself, for the Rust side to take (mls/build.sh --check).
import assert from 'node:assert/strict';
import { readFileSync, writeFileSync } from 'node:fs';
import { ed25519 } from '@noble/curves/ed25519.js';
import { MlsModule } from '../src/lib/mls/module.ts';

const read = (path) => readFileSync(new URL(path, import.meta.url));
const json = (name) => JSON.parse(read(`../../mls/tests/vectors/${name}.json`).toString());
const module = new WebAssembly.Module(read('../src/lib/mls/mls.wasm'));
const hex = (bytes) => Buffer.from(bytes).toString('hex');
const secret = (person) => new Uint8Array(32).fill(person);
const signs = (person) => (text) => hex(ed25519.sign(new TextEncoder().encode(text), secret(person)));

// Nothing of JavaScript's is asked for but what module.ts gives.
assert.deepEqual([...new Set(WebAssembly.Module.imports(module).map((i) => i.module))].sort(), [
  'env',
  'wasi_snapshot_preview1',
]);

// ---- a device comes back
const v = json('machine');
const open = (disk, now) => {
  const m = new MlsModule(module, signs(disk.person));
  m.ask({ f: 'open', server: v.server, user: disk.user, kind: 'native', stored: disk.stored, now });
  return m;
};
const mls = open(v.device, v.now);
const disk = { ...v.device.stored };
const keep = (out) => {
  for (const [key, value] of out.store) {
    if (value === null) delete disk[key];
    else disk[key] = value;
  }
  return out;
};
keep(mls.ask({ f: 'connected', now: v.now }));
let told = [];
for (const frame of v.frames) told.push(...keep(mls.ask({ f: 'take', frame, now: v.now })).tell);
assert.equal(told.findLast((e) => e.e === 'status').is, 'open');
assert.equal(disk[`keys/${v.channel}`], v.keys);
const readers = mls.ask({ f: 'readers', channel: v.channel });
assert.equal(readers.code, v.code);
assert.equal(readers.devices.length, 3);
const messages = v.messages.map((m) => ({ channel: v.channel, ...m.message }));
assert.deepEqual(mls.ask({ f: 'open_messages', messages }), v.messages.map((m) => m.opened));
// One that is none closes itself and not the others.
assert.deepEqual(mls.ask({ f: 'open_messages', messages: [{}, null, { ...messages[0], meta: null }, messages[0]] }), [
  ...Array(3).fill({ is: 'shut', why: 'form' }),
  v.messages[0].opened,
]);

// ---- what may leave is the same here
for (const c of json('exit').frames) assert.equal(mls.ask({ f: 'may_leave', frame: c.frame }), c.leaves, c.why);

// ---- a new device, and what is no request
{
  const m = new MlsModule(module, signs(9));
  const user = hex(ed25519.getPublicKey(secret(9)));
  assert.throws(() => m.ask({ f: 'tick', now: v.now }), /not possible/);
  assert.throws(() => m.ask({ f: 'nothing' }), /sound/);
  const made = m.ask({ f: 'open', server: v.server, user, kind: 'web', stored: {}, now: v.now });
  assert.equal(made.device.user, user);
  const { key, kind, ts, sig } = made.device;
  const said = `schatter-device-v1\n${v.server}\n${key}\n${kind}\n${ts}`;
  assert.ok(ed25519.verify(Buffer.from(sig, 'hex'), new TextEncoder().encode(said), Buffer.from(user, 'hex')));
  assert.match(m.ask({ f: 'new_channel' }), /^[0-9a-f]{32}$/);
  // The time comes from the host, to the millisecond.
  assert.ok(Math.abs(ts - v.now) < 1);
  const bad = new MlsModule(module, () => 'no signature');
  assert.throws(() => bad.ask({ f: 'open', server: v.server, user, kind: 'web', stored: {}, now: v.now }), /did not sign/);
}

// ---- what it makes, for the Rust side
const to = process.argv[2];
if (to) {
  const id = 'vector00000000000010';
  const seal = (now, text) =>
    mls.ask({ f: 'seal', channel: v.channel, what: 'message', id, meta: null, text, now });
  const { sealed } = seal(v.now, 'from the browser');
  const message = { author: v.device.user, id, ...sealed, kind: 'message', new: true };
  // A week later it makes a new epoch before it writes.
  const now = v.now + 8 * 24 * 3600 * 1000;
  const later = seal(now, 'x');
  assert.equal(later.not, 'wait');
  const commit = { ...later.out.send.find((r) => r.t === 'mls_commit') };
  delete commit.info;
  mls.ask({ f: 'take', frame: commit, now });
  const { code } = mls.ask({ f: 'readers', channel: v.channel });
  assert.notEqual(code, v.code);
  writeFileSync(to, JSON.stringify({ message, commit, code, now: v.now }));
}
console.log('mls: ok');
