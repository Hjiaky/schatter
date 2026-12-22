// Self-check for nameProblem and limitOf in src/lib/protocol.ts: `node scripts/names.check.mjs`.
//
// The rule is the server's (`clean_name` and `is_invisible` in server/src/ws.rs); the cases
// of its own tests are repeated here, so that the two are seen to agree. Characters that
// cannot be seen are written as numbers.
import assert from 'node:assert/strict';
import { MAX_SCREEN_TITLE, cleanScreenTitle, isolated, limitOf, nameKey, nameProblem, screenTitleOk, sharedNames } from '../src/lib/protocol.ts';

const c = (...points) => String.fromCodePoint(...points);
const ok = (name, max = 32) => assert.equal(nameProblem(name, max), null, JSON.stringify(name));
const not = (name, why, max = 32) => assert.equal(nameProblem(name, max), why, JSON.stringify(name));

// names_are_trimmed_and_validated
ok('  Ada  ');
not('   ', 'empty');
not('', 'empty');
not('a\nb', 'invisible');
not(`admin${c(0x202e)}nimda`, 'invisible');
not(`Oli${c(0x200b)}via`, 'invisible');
not('x'.repeat(33), 'long');
ok('x'.repeat(32));
ok(c(0xfc).repeat(32));

// what_cannot_be_seen_is_in_no_name
for (const blank of [c(0x3164), c(0x2800, 0x2800), c(0x115f), `a${c(0x2028)}b`]) not(blank, 'invisible');

// Every range the server lists, at both ends, and the neighbours it does not list.
const refused = [
  [0x00, 0x1f], [0x7f, 0x9f], [0xad, 0xad], [0x61c, 0x61c], [0x180e, 0x180e], [0x200b, 0x200f],
  [0x202a, 0x202e], [0x2060, 0x2069], [0xfeff, 0xfeff], [0x2028, 0x2029], [0x115f, 0x1160],
  [0x2800, 0x2800], [0x3164, 0x3164], [0xffa0, 0xffa0], [0xe0000, 0xe0fff], [0xfff9, 0xfffb],
];
for (const [from, to] of refused) {
  not(`a${c(from)}b`, 'invisible');
  not(`a${c(to)}b`, 'invisible');
}
for (const fine of [0x20, 0x7e, 0xa0, 0xac, 0xae, 0x61b, 0x115e, 0x1161, 0x200a, 0x2010, 0x202f, 0x205f, 0x206a, 0x27ff, 0x2801, 0xfe0f, 0xfff8, 0xfffc, 0x1f600]) {
  ok(`a${c(fine)}b`);
}

// The case of the issue: an emoji made of two joined by U+200D is refused and the reason is
// the joiner, not the length; the same people side by side are fine.
const woman = 0x1f469;
const laptop = 0x1f4bb;
not(`Ada ${c(woman, 0x200d, laptop)}`, 'invisible');
ok(`Ada ${c(woman, laptop)}`);
// A flag is two letters without a joiner, a skin tone a modifier without one.
ok(c(0x1f1e9, 0x1f1ea));
ok(c(0x1f44b, 0x1f3fd));

// Length is counted in characters as the server counts them, not in the units a browser's
// `maxlength` counts: 32 emoji are 32, and 33 are one too many.
ok(c(woman).repeat(32));
not(c(woman).repeat(33), 'long');
// What is trimmed does not count, and the server trims Unicode's white space.
ok(` ${c(0x3000)}${'x'.repeat(32)}${c(0x85)}\t`);
not(c(0x2000, 0x3000, 0xa0), 'empty');
// Half of a pair is no character and cannot be sent.
not(`a${c(woman)[0]}`, 'invisible');
// Another limit, as for channels and the server's own name.
ok('y'.repeat(48), 48);
not('y'.repeat(49), 'long', 48);

// Limits: what the server says, and what servers allowed before they said.
const info = (limits) => ({ id: 'x', name: 'x', open: true, version: '1', limits });
assert.equal(limitOf(null, 'content'), 4000);
assert.equal(limitOf(info(undefined), 'name'), 32);
assert.equal(limitOf(info(undefined), 'channel_name'), 48);
const old = info({ content: 2000, meta: 4096, name: 24, channel_name: 40 });
assert.equal(limitOf(old, 'content'), 2000);
assert.equal(limitOf(old, 'name'), 24);
assert.equal(limitOf(old, 'channel_name'), 40);
// An older server names neither of these three.
assert.equal(limitOf(old, 'server_name'), 48);
assert.equal(limitOf(old, 'topic'), 200);
assert.equal(limitOf(old, 'reason'), 200);
const now = info({ content: 4000, meta: 4096, name: 32, channel_name: 48, server_name: 64, topic: 300, reason: 100 });
assert.equal(limitOf(now, 'server_name'), 64);
assert.equal(limitOf(now, 'topic'), 300);
assert.equal(limitOf(now, 'reason'), 100);
// What is no length is not taken for one.
for (const odd of [0, -5, 1.5, NaN, Infinity, '64', null]) {
  assert.equal(limitOf(info({ content: 4000, meta: 4096, name: odd, channel_name: 48 }), 'name'), 32, String(odd));
}

// Two people bear the same name where it reads the same: whatever its case, its spaces, and
// the form its letters are written in.
const sameAs = (a, b) => assert.equal(nameKey(a), nameKey(b), `${JSON.stringify(a)} and ${JSON.stringify(b)}`);
const apart = (a, b) => assert.notEqual(nameKey(a), nameKey(b), `${JSON.stringify(a)} and ${JSON.stringify(b)}`);
sameAs('Alice', 'alice');
sameAs('Alice', '  ALICE ');
sameAs('Ada  Lovelace', `Ada${c(0xa0)}Lovelace`);
sameAs('Alice', c(0xff21, 0xff4c, 0xff49, 0xff43, 0xff45)); // full width
sameAs('Sofie', `So${c(0xfb01)}e`); // the ligature fi
sameAs('Zoë', `Zoe${c(0x308)}`); // composed and not
sameAs('Strasse', 'Straße');
sameAs('ΟΔΥΣΣΕΥΣ', 'οδυσσευς');
apart('Alice', 'Alicia');
apart('Alice', 'Al ice');
// Known and left open: letters of another script that look the same.
apart('Alice', `${c(0x410)}lice`);

const shared = (...people) => [...sharedNames(people)].sort();
assert.deepEqual(shared(['a', 'Alice'], ['b', 'Bob']), []);
assert.deepEqual(shared(['a', 'Alice'], ['b', 'Bob'], ['s', ' alice']), ['a', 's']);
assert.deepEqual(shared(['a', 'Alice'], ['s', 'ALICE'], ['t', 'alice'], ['b', 'Bob']), ['a', 's', 't']);
// One person listed twice bears their own name once; what is no name is nobody's.
assert.deepEqual(shared(['a', 'Alice'], ['a', 'alice']), []);
assert.deepEqual(shared(['a', undefined], ['b', undefined], ['c', 7], ['d', 7]), []);

// What a screen share is called. The rule is `proto::screen_title_ok` and the server's
// `clean_screen_title`; the cases of their tests are repeated here.
assert.equal(MAX_SCREEN_TITLE, 64);
for (const good of ['Factorio', 'x', 'Baldur’s Gate 3 – Akt 2', `می${c(0x200c)}خواهم`, `${c(0x1f468, 0x200d, 0x1f469)} at home`, 'é'.repeat(64), c(0x1f980).repeat(64)]) {
  assert.ok(screenTitleOk(good), JSON.stringify(good));
  // What a server takes is sent as it is.
  assert.equal(cleanScreenTitle(good), good);
}
for (const bad of [
  '', ' ', ' Factorio', 'Factorio ', `Factorio${c(0x3000)}`, 'two\nlines', 'a\tb', `a${c(0)}b`, `a${c(0x7f)}b`, `a${c(0x85)}b`,
  `gpj.${c(0x202e)}exe`, `a${c(0x202a)}b`, `a${c(0x2066)}b`, `a${c(0x2069)}b`, `a${c(0x2028)}b`, `a${c(0x2029)}b`,
  c(0x200b), c(0x2800, 0x3164), `${c(0x200d)} ${c(0xfeff)}`,
  'x'.repeat(65), c(0x1f980).repeat(65), `half${String.fromCharCode(0xd83e)}`, 5, null, undefined, ['x'], {},
]) {
  assert.ok(!screenTitleOk(bad), JSON.stringify(bad));
  // Whatever a window is called or someone types: what comes out is a title, or none.
  const cleaned = cleanScreenTitle(bad);
  assert.ok(cleaned === '' || screenTitleOk(cleaned), `${JSON.stringify(bad)} became ${JSON.stringify(cleaned)}`);
}
assert.equal(cleanScreenTitle('  Factorio  '), 'Factorio');
assert.equal(cleanScreenTitle('bank\tstatement\n–  Firefox'), 'bank statement – Firefox');
assert.equal(cleanScreenTitle(`photo${c(0x202e)}gpj.exe`), 'photo gpj.exe');
// Longer than a title: cut, and said so.
assert.equal(cleanScreenTitle('x'.repeat(200)), `${'x'.repeat(63)}…`);
assert.equal(cleanScreenTitle(`${'x'.repeat(62)} yz and more`), `${'x'.repeat(62)}…`);
assert.equal([...cleanScreenTitle(c(0x1f980).repeat(500))].length, 64);
assert.ok(screenTitleOk(cleanScreenTitle('y'.repeat(100_000))));
// Nothing to read is no title: the server refuses one that shows nothing.
for (const blank of ['', '   ', c(0x200b), c(0x2800, 0x3164), `${c(0x200d)} ${c(0xfeff)}`, `${c(0x200b).repeat(63)}Factorio`, '\n\t', 7, null]) {
  assert.equal(cleanScreenTitle(blank), '', JSON.stringify(blank));
}
// Set apart in the sentence it is put into, and unable to end that early.
assert.equal(isolated('Factorio'), `${c(0x2068)}Factorio${c(0x2069)}`);
assert.ok(!screenTitleOk(`a${c(0x2069)}b`) && !screenTitleOk(`a${c(0x2068)}b`));

console.log('names: ok');
