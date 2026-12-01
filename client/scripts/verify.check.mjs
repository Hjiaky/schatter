// Self-check for src/lib/verify.ts: `node scripts/verify.check.mjs`.
// fix-10: R11-2, R11-6. The web client takes a signature exactly where the Rust side
// (`proto::verify`, dalek's `verify_strict`) does, so that one client never shows as signed
// what another shows as forged, and a game table is not split between them.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { ed25519 } from '@noble/curves/ed25519.js';
import { verify, verifyBytes } from '../src/lib/verify.ts';
import { Checker, seal } from '../src/lib/game/seal.ts';

const hex = (b) => Buffer.from(b).toString('hex');
const L = 2n ** 252n + 27742317777372353535851937790883648493n;
const le = (b) => BigInt('0x' + Buffer.from(b).reverse().toString('hex'));
const toLe = (n) => Buffer.from(n.toString(16).padStart(64, '0'), 'hex').reverse();
const { Point } = ed25519;

const seed = new Uint8Array(32).fill(7);
const { scalar: a, pointBytes: A } = ed25519.utils.getExtendedPublicKey(seed);
const msg = new TextEncoder().encode('schatter-msg-v1\nserver\nchannel\nid\n1\nhello');

// An honest signature passes, in bytes and in hex.
const good = ed25519.sign(msg, seed);
assert.equal(verifyBytes(good, msg, A), true);
assert.equal(verify(hex(A), new TextDecoder().decode(msg), hex(good)), true);
assert.equal(verifyBytes(good, new TextEncoder().encode('other'), A), false);

// Upper-case hex is not the protocol's form (proto refuses it), nor is anything but 64/128 digits.
assert.equal(verify(hex(A).toUpperCase(), new TextDecoder().decode(msg), hex(good)), false);
assert.equal(verify(hex(A), new TextDecoder().decode(msg), hex(good).toUpperCase()), false);
for (const [k, s] of [[hex(A) + '00', hex(good)], [hex(A), hex(good) + '00'], [hex(A).slice(2), hex(good)], [7, hex(good)], [hex(A), null]]) {
  assert.equal(verify(k, 'x', s), false);
}

// 1. The key of small order (the identity) with R = identity and S = 0: noble's default takes it for any message.
const ID = Point.ZERO.toBytes();
const zeroSig = new Uint8Array([...ID, ...new Uint8Array(32)]);
assert.equal(ed25519.verify(zeroSig, msg, ID), true, 'the vector is what it says (noble default takes it)');
assert.equal(verifyBytes(zeroSig, msg, ID), false, 'small-order key refused');

// 2. An honest key, R shifted by a point of order 8: noble takes it with zip215 true and false; dalek does not.
const T = Point.fromHex('c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac037a');
assert.equal(T.isSmallOrder(), true);
let torsion = null;
for (let r = 5n; !torsion; r++) {
  const R = Point.BASE.multiply(r).add(T);
  const Rb = R.toBytes();
  const k = le(createHash('sha512').update(Rb).update(A).update(msg).digest()) % L;
  const S = (r + k * a) % L;
  const sig = new Uint8Array([...Rb, ...toLe(S)]);
  if (ed25519.verify(sig, msg, A, { zip215: false })) torsion = sig;
}
assert.equal(ed25519.verify(torsion, msg, A), true, 'the vector is what it says');
assert.equal(verifyBytes(torsion, msg, A), false, 'R with a part of small order refused');

// 3. R not canonically encoded (y >= p): dalek compares R's bytes with a canonical encoding.
const P = 2n ** 255n - 19n;
const yOf = (b) => le(Uint8Array.from(b, (x, i) => (i === 31 ? x & 0x7f : x)));
// The identity is y = 1; y = p + 1 encodes the same point and is not canonical.
const nonCanonical = toLe(P + 1n);
assert.equal(yOf(nonCanonical), P + 1n);
const nc = new Uint8Array([...nonCanonical, ...new Uint8Array(32)]);
assert.equal(verifyBytes(nc, msg, A), false);
assert.equal(verifyBytes(nc, msg, ID), false);

// 4. S not below the group order.
const big = new Uint8Array([...good.subarray(0, 32), ...toLe(le(good.subarray(32)) + L)]);
assert.equal(verifyBytes(big, msg, A), false);

// The game's checker uses the same rule: a move sealed with the torsion trick is refused.
const context = { server: 'ab'.repeat(32), table: '0123456789abcdef', module: 'cd'.repeat(32) };
const data = new Uint8Array([1, 2, 3]);
const honest = await seal(context, (text) => hex(ed25519.sign(new TextEncoder().encode(text), seed)), 1, data);
assert.deepEqual(await new Checker(context, [hex(A)]).open(hex(A), honest), { seat: 0, data });
const forged = await seal(context, (text) => {
  const m = new TextEncoder().encode(text);
  for (let r = 5n; ; r++) {
    const Rb = Point.BASE.multiply(r).add(T).toBytes();
    const k = le(createHash('sha512').update(Rb).update(A).update(m).digest()) % L;
    const sig = new Uint8Array([...Rb, ...toLe((r + k * a) % L)]);
    if (ed25519.verify(sig, m, A, { zip215: false })) return hex(sig);
  }
}, 1, data);
assert.deepEqual(await new Checker(context, [hex(A)]).open(hex(A), forged), { why: 'bad-signature' });

console.log('verify: ok');
