// Self-check for src/lib/look.ts: `node scripts/look.check.mjs`.
// What a server says of an item becomes a picture or nothing, and a chosen file a card picture
// of the shape a server takes.
import assert from 'node:assert/strict';
import { cardCut, cardLook, factsOf, fitsCard, lookOf } from '../src/lib/look.ts';
import { FINISHES, ODDS, TIERS } from '../src/lib/skin.ts';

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

console.log('look ok');
