// Self-check for src/lib/look.ts: `node scripts/look.check.mjs`.
// What a server says of an item becomes a picture or nothing, and a chosen file a card picture
// of the shape a server takes.
import assert from 'node:assert/strict';
import { cardCut, cardLook, factsOf, fitsCard, lookOf } from '../src/lib/look.ts';
import { drawn, drop, rim, spark, strike } from '../src/lib/fuse.ts';
import { FINISHES, ODDS, TIERS, glowing, molten, skinOf } from '../src/lib/skin.ts';

// A rank becomes its tier's name, a seed its hexadecimal, a heat a share.
assert.deepEqual(lookOf({ tier: 0, seed: 0, heat: 0 }), { tier: 'grey', seed: '0', heat: 0 });
assert.deepEqual(lookOf({ tier: 4, seed: 4294967295, heat: 1000 }), { tier: 'gold', seed: 'ffffffff', heat: 1 });
assert.deepEqual(lookOf({ id: 'ab', tier: 2, seed: 255, heat: 250 }), { tier: 'blue', seed: 'ff', heat: 0.25 });
TIERS.forEach((tier, rank) => assert.equal(lookOf({ tier: rank, seed: 1, heat: 1 })?.tier, tier));

// Anything else is no picture, and nothing throws.
const BAD = [
  undefined,
  null,
  0,
  'gold',
  [],
  [4, 1, 1],
  {},
  { tier: 5, seed: 1, heat: 1 },
  { tier: -1, seed: 1, heat: 1 },
  { tier: 1.5, seed: 1, heat: 1 },
  { tier: '1', seed: 1, heat: 1 },
  { tier: 'gold', seed: 1, heat: 1 },
  { tier: NaN, seed: 1, heat: 1 },
  { tier: Infinity, seed: 1, heat: 1 },
  { tier: 1, seed: '1', heat: 1 },
  { tier: 1, seed: -1, heat: 1 },
  { tier: 1, seed: 4294967296, heat: 1 },
  { tier: 1, seed: 1.5, heat: 1 },
  { tier: 1, seed: 1, heat: 1001 },
  { tier: 1, seed: 1, heat: -1 },
  { tier: 1, seed: 1, heat: 0.5 },
  { tier: 1, seed: 1 },
  { tier: { valueOf: () => 1 }, seed: 1, heat: 1 },
  { tier: 'constructor', seed: 1, heat: 1 },
  { tier: '__proto__', seed: 1, heat: 1 },
];
for (const bad of BAD) {
  assert.equal(lookOf(bad), undefined, JSON.stringify(bad));
  assert.deepEqual(cardLook('key', bad), { tier: 'grey', seed: 'key', heat: 0.5 }, JSON.stringify(bad));
}
assert.deepEqual(cardLook('key', { tier: 3, seed: 16, heat: 500 }), { tier: 'purple', seed: '10', heat: 0.5 });

// What is said of a picture: a finish of its tier, a pattern number, its tier's odds.
for (const tier of TIERS) {
  for (const seed of ['0', 'ff', 'c0ffee', 'ffffffff']) {
    const facts = factsOf({ tier, seed, heat: 0.5 });
    assert.ok(FINISHES[tier].includes(facts.finish), `${tier} ${seed}: ${facts.finish}`);
    assert.ok(Number.isInteger(facts.pattern) && facts.pattern >= 0 && facts.pattern < 1000);
    assert.equal(facts.odds, ODDS[tier]);
  }
}

// A card picture: every cut is of the shape and size a server takes, and lies inside the picture.
const LIMITS = [
  [1536, 512],
  [300, 96],
  [64, 16],
];
for (const [maxW, maxH] of LIMITS) {
  for (const w of [2, 3, 7, 64, 100, 299, 640, 900, 1536, 1537, 4000, 12000]) {
    for (const h of [1, 2, 3, 31, 96, 100, 450, 512, 513, 3000]) {
      const cut = cardCut(w, h, maxW, maxH);
      if (!cut) continue;
      const where = `${w}x${h} into ${maxW}x${maxH}: ${JSON.stringify(cut)}`;
      for (const n of Object.values(cut)) assert.ok(Number.isInteger(n) && n >= 0, where);
      assert.ok(cut.dw >= 1 && cut.dh >= 1 && cut.dw <= maxW && cut.dh <= maxH && cut.dw <= 900, where);
      assert.ok(cut.dw >= 2 * cut.dh && cut.dw <= 4 * cut.dh, where);
      assert.ok(cut.sx + cut.sw <= w && cut.sy + cut.sh <= h, where);
      assert.ok(fitsCard(cut.dw, cut.dh, maxW, maxH), where);
    }
  }
}
// A picture that has the shape is not cut, only made smaller; one that is too high loses its
// top and bottom, one that is too wide its sides.
assert.deepEqual(cardCut(600, 200, 1536, 512), { sx: 0, sy: 0, sw: 600, sh: 200, dw: 600, dh: 200 });
assert.deepEqual(cardCut(1800, 600, 1536, 512), { sx: 0, sy: 0, sw: 1800, sh: 600, dw: 900, dh: 300 });
assert.deepEqual(cardCut(800, 800, 1536, 512), { sx: 0, sy: 200, sw: 800, sh: 400, dw: 800, dh: 400 });
assert.deepEqual(cardCut(1000, 100, 1536, 512), { sx: 300, sy: 0, sw: 400, sh: 100, dw: 400, dh: 100 });
// Nothing can be made of a picture one pixel wide, or of sizes that are none.
assert.equal(cardCut(1, 1, 1536, 512), null);
for (const bad of [NaN, 0, -5, Infinity]) {
  assert.equal(cardCut(bad, 100, 1536, 512), null);
  assert.equal(cardCut(100, bad, 1536, 512), null);
  assert.equal(cardCut(400, 100, bad, 512), null);
}
assert.ok(fitsCard(600, 200, 1536, 512));
for (const [w, h] of [[600, 301], [600, 149], [1537, 500], [1536, 513], [0, 0]]) assert.ok(!fitsCard(w, h, 1536, 512), `${w}x${h}`);

// What a picture melts to: three colours whatever it is, its own, and all of them bright enough to glow. The native client has the
// same ones in native/crates/skin (`what_a_picture_melts_to_is_the_web_client_s`).
const MOLTEN = [
  ['grey', '7', 0.5, '#7fd6e6 #78e6c1 #e679d0'],
  ['green', 'c0ffee', 0.25, '#549fe6 #4ae6a8 #e6617b'],
  ['blue', 'ff', 0.75, '#e64218 #f79a1f #ffe682'],
  ['blue', '9e3779b9', 0.7, '#e63911 #f2701c #ffb347'],
  ['blue', 'b54cda56', 0.7, '#e646a9 #8a3ce6 #ade968'],
  ['blue', '111', 0.5, '#c063e6 #e6b53a #5cb3ff'],
  ['purple', '333', 0.5, '#be3ae6 #e63ae4 #e66ac6'],
  ['purple', '78dde6e4', 0.3, '#bce652 #e6b94a #6183e6'],
  ['purple', 'daa66d2b', 0.88, '#42e2e6 #37e697 #ed6db8'],
];
for (const [tier, seed, heat, colours] of MOLTEN) assert.equal(molten(seed, tier, heat).join(' '), colours, `${tier} ${seed} (${skinOf(seed, tier).finish})`);

assert.deepEqual([glowing('#000000'), glowing('#010203'), glowing('#ffffff'), glowing('#e60000')], ['#000000', '#04080c', '#ffffff', '#e60000']);

// Where the pieces lie: inside the crucible at every width, none on another, none on the mould.
for (const width of [250, 280, 312, 420, 548, 700]) {
  for (const n of [2, 5, 10, 20]) {
    const r = rim(width, n);
    const apart = (a, b, w, h) => Math.abs(a.x - b.x) >= w || Math.abs(a.y - b.y) >= h;
    assert.equal(r.seats.length, n);
    r.seats.forEach((seat, i) => {
      assert.ok(Math.abs(seat.x) + r.tile.w / 2 <= width / 2 && Math.abs(seat.y) + r.tile.h / 2 <= r.height / 2, `${width} ${n} ${i}`);
      if (n <= 10) for (const other of r.seats.slice(i + 1)) assert.ok(apart(seat, other, r.tile.w, r.tile.h), `${width} ${n} ${i}: one on another`);
      if (n <= 10 && width >= 280) assert.ok(apart(seat, { x: 0, y: 0 }, (r.tile.w + r.mould.w) / 2, (r.tile.h + r.mould.h) / 2), `${width} ${n} ${i}: on the mould`);
      // They start where they lie, and all of them end in the middle.
      const [from, to] = [drawn(seat, r, 0, 1), drawn(seat, r, 1)];
      assert.ok(Math.hypot(from.x - seat.x, from.y - seat.y) < 1e-9 && Math.hypot(to.x, to.y) < 1e-9);
    });
  }
}

// What they melt to follows them, a tail behind it that is gone when it is there; and every tier is
// struck with all there is, each harder than the one before it. The native client has the same.
{
  const r = rim(548, 10);
  r.seats.forEach((seat, i) => {
    for (const c of [0, 1, 2]) {
      const [from, half, to] = [0, 0.6, 1].map((v) => drop(seat, r, i, 10, c, v, 0.87));
      assert.ok(from.seen === 0 && from.tail < 1e-9 && to.tail < 1e-9 && half.tail > 0.2 && half.seen > 0.3, `${i} ${c}`);
      assert.ok(Math.hypot(to.x, to.y) <= 13 + 1e-9, `${i} ${c}: all of them are one drop`);
    }
  });
  const all = [1, 2, 3, 4].map(strike);
  for (const [k, s] of all.entries()) {
    assert.ok(s.light >= 0.6 && s.light <= 1 && s.rings === k + 1 && s.sparks >= 16);
    if (k) for (const what of ['light', 'long', 'rings', 'sparks']) assert.ok(s[what] > all[k - 1][what], what);
    for (let i = 0; i < s.sparks; i++) {
      const out = spark(i, s.sparks);
      assert.ok(out.far > out.near + 40 && out.long <= 1 && out.long > 0.6);
    }
  }
  assert.deepEqual([strike(0), strike(9), strike(-1)], [all[0], all[3], all[0]]);
  const at = drop(r.seats[3], r, 3, 10, 1, 0.5, 0.87);
  assert.deepEqual([at.x, at.y, at.size, at.seen, at.tail].map((v) => +v.toFixed(3)), [54.674,67.905,0.798,0.949,0.847]);
}

console.log('look ok');
