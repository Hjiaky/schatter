// Self-check for src/lib/cases.ts: `node scripts/cases.check.mjs`.
// What a server says of cards and cases, read as from a server that lies.
import assert from 'node:assert/strict';
import { MAX_ITEMS, NO_CASES, applyCases, fusable, mendMember, readCard, readCases, readCasesGroup, readGain, readItem, readSkin, readTakes } from '../src/lib/cases.ts';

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
// The bound is ours: above what a server holds a member to, and no number a server says moves it.
assert.ok(MAX_ITEMS >= 640 && MAX_ITEMS <= 4096, String(MAX_ITEMS));
assert.equal(readCases({ n: 1, max: 1e9, limit: 1e9, items: many }), null);

// A change says what changed. It is held against what we have, and taken whole or not at all.
const have = readCases(shelf);
const kept = JSON.stringify(have);
const counts = (worn) => ({ n: 1, today: 1, ms: 5, worn });
assert.deepEqual(applyCases(have, { cases: counts('aa') }), { n: 1, today: 1, ms: 5, worn: 'aa', items: have.items });
assert.deepEqual(applyCases(have, { cases: { n: 0 } }), { n: 0, today: 0, ms: 0, worn: undefined, items: have.items });
assert.deepEqual(applyCases(have, { cases: counts('ac'), add: item('ac', 2, 7) })?.items, [...have.items, item('ac', 2, 7)]);
assert.deepEqual(applyCases(have, { cases: counts('ab'), drop: 'aa' })?.items, [item('ab')]);
assert.deepEqual(applyCases(have, { cases: counts('ac'), drop: 'aa', add: item('ac') })?.items, [item('ab'), item('ac')]);
assert.deepEqual(applyCases(have, { cases: counts(null), add: null, drop: null })?.items, have.items);
assert.deepEqual(applyCases(NO_CASES, { cases: counts('aa'), add: item('aa') })?.items, [item('aa')]);
// Items listed in a change are not ours for that: they are not read, however many.
assert.deepEqual(applyCases(have, { cases: { n: 1, items: many } })?.items, have.items);
assert.deepEqual(applyCases(have, { cases: { n: 1 }, items: many })?.items, have.items);
for (const bad of [
  {},
  { cases: null },
  { cases: [] },
  { cases: { n: -1 } },
  { cases: { n: '1' } },
  { cases: { n: 1e12 } },
  // An item that is none, or one we hold already.
  { cases: { n: 1 }, add: item('ac', 9) },
  { cases: { n: 1 }, add: item('<img src=x>') },
  { cases: { n: 1 }, add: 'ac' },
  { cases: { n: 1 }, add: [item('ac')] },
  { cases: { n: 1 }, add: item('aa', 1) },
  // One gone that we do not hold, or that is no id.
  { cases: { n: 1 }, drop: 'zz' },
  { cases: { n: 1 }, drop: 5 },
  { cases: { n: 1 }, drop: ['aa'] },
  { cases: { n: 1 }, drop: { id: 'aa' } },
  // The same id gone and new at once.
  { cases: { n: 1 }, drop: 'aa', add: item('aa') },
  // Wearing what is not on the shelf, what just went, or what is no id.
  { cases: counts('zz') },
  { cases: counts('aa'), drop: 'aa' },
  { cases: counts(5) },
  { cases: counts('many'), items: [item('many')] },
]) {
  assert.equal(applyCases(have, bad), null, JSON.stringify(bad));
}
assert.equal(JSON.stringify(have), kept, 'a change that cannot be left its mark');
// A server that adds for ever: the shelf fills to our bound and takes no more, until one goes.
let grown = NO_CASES;
let taken = 0;
for (let n = 0; n < MAX_ITEMS + 500; n++) {
  const next = applyCases(grown, { cases: { n: 1 }, add: item(`g${n}`) });
  if (next) {
    grown = next;
    taken += 1;
  }
}
assert.equal(taken, MAX_ITEMS);
assert.equal(grown.items.length, MAX_ITEMS);
assert.equal(applyCases(grown, { cases: { n: 1 }, add: item('more') }), null);
assert.equal(applyCases(grown, { cases: { n: 1 }, drop: 'g0', add: item('more') })?.items.length, MAX_ITEMS);
// A shelf as long as ours can be, from `ready`, takes no more either.
const fullShelf = readCases({ n: 1, items: many.slice(1) });
assert.equal(applyCases(fullShelf, { cases: { n: 1 }, add: item('more') }), null);
assert.equal(applyCases(fullShelf, { cases: { n: 1 }, drop: 'i1' })?.items.length, MAX_ITEMS - 1);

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

// Fusing: ten `cases` frames, as a server from now on sends them, leave a shelf without the ten
// and with the one, whoever applies them one after another; and a tenth frame that is lost, or
// comes twice, is no shelf at all.
{
  const shelf = { ...NO_CASES, worn: 'w', items: [{ id: 'w', tier: 0, seed: 0, heat: 0 }, ...Array.from({ length: 12 }, (_, i) => ({ id: `g${i}`, tier: 0, seed: i, heat: 5 }))] };
  const given = shelf.items.slice(1, 11).map((i) => i.id);
  const made = { id: 'new', tier: 1, seed: 7, heat: 500 };
  const frames = given.map((drop, i) => ({ cases: { n: 0, today: 0, ms: 0, worn: 'w' }, drop, ...(i === 9 ? { add: made } : {}) }));
  let held = shelf;
  for (const frame of frames) {
    held = applyCases(held, frame);
    assert.ok(held);
  }
  assert.deepEqual(held.items.map((i) => i.id), ['w', 'g10', 'g11', 'new']);
  assert.equal(applyCases(held, frames[9]), null);

  // What can be given up: a tier's own, oldest first, never what is on the card, never of the rarest.
  assert.deepEqual(fusable(shelf, 0).map((i) => i.id), shelf.items.slice(1).map((i) => i.id));
  assert.deepEqual(fusable({ ...shelf, items: [...shelf.items, { ...made, tier: 4 }] }, 4), []);
  assert.deepEqual(fusable(shelf, 1), []);
  // How many it takes is the server's word, as far as there are places for it.
  assert.equal(readTakes(10), 10);
  assert.equal(readTakes(5), 5);
  for (const bad of [undefined, null, 0, 1, -10, 2.5, 21, 1e9, '10', [10], NaN]) assert.equal(readTakes(bad), 0, String(bad));
}

console.log('cases: ok');
