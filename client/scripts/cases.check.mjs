// Self-check for src/lib/cases.ts: `node scripts/cases.check.mjs`.
// What a server says of cards and cases, read as from a server that lies.
import assert from 'node:assert/strict';
import { MAX_ITEMS, mendMember, readCard, readCases, readCasesGroup, readGain, readItem, readSkin } from '../src/lib/cases.ts';

const HASH = 'ab'.repeat(32);

// A card is a hash and nothing else: it goes into an address.
assert.equal(readCard(HASH), HASH);
for (const bad of [undefined, null, 5, '', 'AB'.repeat(32), `${HASH}0`, '../../etc/passwd', `${'ab'.repeat(31)}/x`, [HASH], { hash: HASH }]) {
  assert.equal(readCard(bad), undefined, JSON.stringify(bad));
}

// A skin is three whole numbers within their ranges. A tier is a rank, 0 to 4, never a name.
assert.deepEqual(readSkin({ tier: 0, seed: 0, heat: 0 }), { tier: 0, seed: 0, heat: 0 });
assert.deepEqual(readSkin({ tier: 4, seed: 4294967295, heat: 1000, extra: 'x' }), { tier: 4, seed: 4294967295, heat: 1000 });
for (const bad of [
  undefined,
  null,
  'skin',
  7,
  [1, 2, 3],
  {},
  { tier: 5, seed: 0, heat: 0 },
  { tier: -1, seed: 0, heat: 0 },
  { tier: 1.5, seed: 0, heat: 0 },
  { tier: '1', seed: 0, heat: 0 },
  { tier: 'rare', seed: 0, heat: 0 },
  { tier: 1, seed: 4294967296, heat: 0 },
  { tier: 1, seed: -1, heat: 0 },
  { tier: 1, seed: 'ff', heat: 0 },
  { tier: 1, seed: 0, heat: 1001 },
  { tier: 1, seed: 0, heat: 0.5 },
  { tier: 1, seed: 0, heat: NaN },
  { tier: 1, seed: Infinity, heat: 0 },
  { tier: 1, seed: 0 },
]) {
  assert.equal(readSkin(bad), undefined, JSON.stringify(bad));
}

// An item is a skin with an id of a few letters and digits.
const item = (id, tier = 0, heat = 0) => ({ id, tier, seed: 9, heat });
assert.deepEqual(readItem(item('00000000000000aa', 3, 500)), { id: '00000000000000aa', tier: 3, seed: 9, heat: 500 });
for (const bad of [item(''), item('<img src=x>'), item('a'.repeat(65)), item(5), item('aa', 5), item('aa', 0, 2000), { id: 'aa' }, null, 'aa']) {
  assert.equal(readItem(bad), undefined, JSON.stringify(bad));
}

// What we have of cases: read whole or not at all.
const shelf = { n: 2, today: 1, ms: 60_000, worn: 'aa', items: [item('aa', 4, 1000), item('ab')] };
assert.deepEqual(readCases(shelf), { n: 2, today: 1, ms: 60_000, worn: 'aa', items: [item('aa', 4, 1000), item('ab')] });
assert.deepEqual(readCases({ n: 0, items: [] }), { n: 0, today: 0, ms: 0, worn: undefined, items: [] });
// Numbers beside the point that cannot be are nothing; they do not take the shelf along.
assert.deepEqual(readCases({ n: 1, today: -4, ms: 'soon', items: [] }), { n: 1, today: 0, ms: 0, worn: undefined, items: [] });
const many = Array.from({ length: MAX_ITEMS + 1 }, (_, n) => item(`i${n}`));
for (const bad of [
  undefined,
  null,
  [],
  'cases',
  {},
  { n: 1 },
  { n: 1, items: {} },
  { n: -1, items: [] },
  { n: 1.5, items: [] },
  { n: '3', items: [] },
  { n: 1e12, items: [] },
  { n: 1, items: many },
  { n: 1, items: [item('aa'), item('aa', 1)] },
  { n: 1, items: [item('aa', 9)] },
  { n: 1, items: [null] },
  { n: 1, worn: 'zz', items: [item('aa')] },
  { n: 1, worn: 5, items: [item('aa')] },
]) {
  assert.equal(readCases(bad), null, JSON.stringify(bad)?.slice(0, 80));
}
assert.equal(readCases({ n: 1, items: many.slice(1) })?.items.length, MAX_ITEMS);

// New cases: a whole number of them, no more than are held, from a source we know.
assert.deepEqual(readGain(1, 'time', 3), { n: 1, by: 'time' });
assert.deepEqual(readGain(3, 'gift', 3), { n: 3, by: 'gift' });
for (const [gained, by] of [
  [undefined, undefined],
  [0, 'time'],
  [4, 'time'],
  [-1, 'gift'],
  [1.5, 'gift'],
  ['1', 'gift'],
  [1, 'magic'],
  [1, undefined],
  [1, { toString: () => 'time' }],
]) {
  assert.equal(readGain(gained, by, 3), null, JSON.stringify([gained, by]));
}

// A member keeps what is theirs and loses only what cannot be.
const member = { id: HASH, name: 'Mo', role: 'member', online: true, avatar: 'x' };
assert.deepEqual(mendMember({ ...member, card: HASH, skin: { tier: 2, seed: 1, heat: 3 } }), {
  ...member,
  card: HASH,
  skin: { tier: 2, seed: 1, heat: 3 },
});
const mended = mendMember({ ...member, card: 'javascript:alert(1)', skin: { tier: 'rare', seed: 1, heat: 3 } });
assert.equal(mended.card, undefined);
assert.equal(mended.skin, undefined);
assert.equal(mended.name, 'Mo');
assert.equal(mendMember(member).card, undefined);

// The group that earns is one of the groups there are.
const groups = [{ id: 'g1' }, { id: 'g2' }];
assert.equal(readCasesGroup('g2', groups), 'g2');
for (const bad of [undefined, null, '', 'g3', 5, ['g1'], { id: 'g1' }]) assert.equal(readCasesGroup(bad, groups), null);

console.log('cases: ok');
