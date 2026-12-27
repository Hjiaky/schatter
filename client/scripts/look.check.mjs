// Self-check for src/lib/look.ts: `node scripts/look.check.mjs`.
// What a server says of an item becomes a picture or nothing, and a chosen file a card picture
// of the shape a server takes.
import assert from 'node:assert/strict';
import { cardCut, cardLook, factsOf, fitsCard, lookOf } from '../src/lib/look.ts';
import { drawn, rim } from '../src/lib/fuse.ts';
import { FINISHES, ODDS, TIERS, molten, skinOf } from '../src/lib/skin.ts';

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

// What a picture melts to: three colours whatever it is, and its own. The native client has the
// same ones in native/crates/skin (`what_a_picture_melts_to_is_the_web_client_s`).
const MOLTEN = [
  ['grey', '7', 0.5, '#305157 #478872 #bc63aa'],
  ['green', 'c0ffee', 0.25, '#274a6b #37aa7c #dc5d76'],
  ['blue', 'ff', 0.75, '#d43d16 #f79a1f #ffe682'],
  ['blue', '9e3779b9', 0.7, '#c7310f #f2701c #ffb347'],
  ['blue', 'b54cda56', 0.7, '#792559 #7332c0 #ade968'],
  ['blue', '111', 0.5, '#804299 #c99e33 #5cb3ff'],
  ['purple', '333', 0.5, '#76248f #cc33ca #d864ba'],
  ['purple', '78dde6e4', 0.3, '#596d27 #ac8a37 #5e7ede'],
  ['purple', 'daa66d2b', 0.88, '#247c7e #30c984 #ed6db8'],
];
for (const [tier, seed, heat, colours] of MOLTEN) assert.equal(molten(seed, tier, heat).join(' '), colours, `${tier} ${seed} (${skinOf(seed, tier).finish})`);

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

console.log('look ok');
