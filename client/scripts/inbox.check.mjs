// Self-check for src/lib/inbox.ts: `node scripts/inbox.check.mjs`.
import assert from 'node:assert/strict';
import {
  INBOX_MAX,
  addEntry,
  checkEntry,
  entryKey,
  markAllRead,
  markReadWhere,
  parseInbox,
  reactionTakenBack,
  removeWhere,
  snippet,
  unreadCount,
} from '../src/lib/inbox.ts';

const NOW = 1_800_000_000_000;
const A = 'a'.repeat(64);
const B = 'b'.repeat(64);
const base = 'https://chat.example';
const mention = (msg, at = NOW, extra = {}) => ({
  kind: 'mention',
  base,
  channel: 'general1234567890',
  msg,
  from: A,
  emoji: '',
  text: `hello ${msg}`,
  at,
  read: false,
  ...extra,
});
const reaction = (msg, from = A, emoji = '👍', extra = {}) => ({
  kind: 'reaction',
  base,
  channel: 'general1234567890',
  msg,
  from,
  emoji,
  text: 'what I wrote',
  at: NOW,
  read: false,
  ...extra,
});

// Newest first; the same message again is one entry, at the top, unread again.
let list = [];
list = addEntry(list, mention('m1', NOW - 2), NOW);
list = addEntry(list, mention('m2', NOW - 1), NOW);
assert.deepEqual(list.map((e) => e.msg), ['m2', 'm1']);
list = markAllRead(list);
list = addEntry(list, mention('m1', NOW), NOW);
assert.deepEqual(list.map((e) => e.msg), ['m1', 'm2']);
assert.equal(list[0].read, false);
assert.equal(unreadCount(list), 1);

// A reaction is one per person, message and emoji.
list = addEntry(list, reaction('m3'), NOW);
list = addEntry(list, reaction('m3'), NOW);
list = addEntry(list, reaction('m3', B), NOW);
list = addEntry(list, reaction('m3', A, '🎉'), NOW);
assert.equal(list.filter((e) => e.kind === 'reaction').length, 3);
assert.notEqual(entryKey(reaction('m3')), entryKey(mention('m3')));

// Taken back, it goes; another one of the same message stays.
list = reactionTakenBack(list, base, 'm3', A, '🎉');
assert.equal(list.filter((e) => e.kind === 'reaction').length, 2);
const same = reactionTakenBack(list, base, 'm3', A, '😢');
assert.equal(same, list, 'nothing taken back: the same list');

// Read where asked, and nothing else; the same list when nothing changes.
list = markReadWhere(list, (e) => e.kind === 'reaction');
assert.equal(unreadCount(list), 1);
assert.equal(markReadWhere(list, (e) => e.kind === 'reaction'), list);
list = markAllRead(list);
assert.equal(unreadCount(list), 0);
assert.equal(markAllRead(list), list);
assert.equal(removeWhere(list, () => false), list);
assert.equal(removeWhere(list, (e) => e.msg === 'm1').length, list.length - 1);

// The list has an end.
let many = [];
for (let i = 0; i < INBOX_MAX + 30; i++) many = addEntry(many, mention(`n${i}`, NOW - 1000 + i), NOW);
assert.equal(many.length, INBOX_MAX);
assert.equal(many[0].msg, `n${INBOX_MAX + 29}`);
assert.equal(unreadCount(many), INBOX_MAX);

// fix-10 (R16-9): one server cannot push every other server's entries off the list. Past the
// end, the server with the most entries loses its oldest first.
{
  const other = 'https://other.example';
  let shared = [];
  for (let i = 0; i < 10; i++) shared = addEntry(shared, mention(`a${i}`, NOW - 5000 + i), NOW);
  for (let i = 0; i < INBOX_MAX * 2; i++) shared = addEntry(shared, mention(`b${i}`, NOW - 1000 + i, { base: other }), NOW);
  assert.equal(shared.length, INBOX_MAX);
  assert.deepEqual(
    shared.filter((e) => e.base === base).map((e) => e.msg).sort(),
    [...Array(10).keys()].map((i) => `a${i}`).sort(),
    'the quiet server keeps its entries',
  );
  assert.equal(shared[0].msg, `b${INBOX_MAX * 2 - 1}`, 'the newest is on top');
  assert.ok(!shared.some((e) => e.msg === 'b0'), 'the busy server lost its oldest');
  // Two servers both past their share: each keeps about half.
  let both = [];
  for (let i = 0; i < INBOX_MAX * 2; i++) both = addEntry(both, mention(`x${i}`, NOW - 2000 + i, { base: i % 2 ? other : base }), NOW);
  const mine = both.filter((e) => e.base === base).length;
  assert.ok(mine >= INBOX_MAX / 2 - 1 && mine <= INBOX_MAX / 2 + 1, `${mine}`);
}

// Words are cut to one short line, between characters.
assert.equal(snippet('  a\n\n b  '), 'a b');
const cut = snippet('😀'.repeat(200));
assert.equal([...cut].length, 140);
assert.ok(cut.endsWith('…'));
assert.equal(cut, cut.toWellFormed());
assert.equal(addEntry([], { ...mention('long'), text: 'x'.repeat(5000) }, NOW)[0].text.length, 140);

// What a server sent with the wrong shape is not added.
for (const bad of [
  { ...mention('m9'), from: 'nothex' },
  { ...mention('m9'), msg: 'has space' },
  { ...mention('m9'), msg: '' },
  { ...mention('m9'), channel: '../x' },
  { ...mention('m9'), base: 'javascript:alert(1)' },
  { ...mention('m9'), emoji: '👍' },
  { ...mention('m9'), kind: 'other' },
  { ...mention('m9'), at: NOW + 3_600_000 },
  { ...mention('m9'), at: Number.NaN },
  { ...mention('m9'), read: 'no' },
  { ...mention('m9'), text: 5 },
  { ...reaction('m9'), emoji: '' },
  { ...reaction('m9'), emoji: 'x'.repeat(65) },
  { kind: 'poke', base, channel: 'c1', msg: 'p1', from: A, emoji: '', text: '', at: NOW, read: false },
]) {
  assert.equal(checkEntry(bad, NOW), null, JSON.stringify(bad));
  assert.equal(addEntry(list, bad, NOW), list);
}
assert.ok(checkEntry({ kind: 'poke', base, channel: '', msg: 'p1abcdefghijklmnop', from: A, emoji: '', text: '', at: NOW, read: false }, NOW));

// What storage held: only what has the shape, once, newest first, and no more than fits.
assert.deepEqual(parseInbox(null, NOW), []);
assert.deepEqual(parseInbox({ length: 3 }, NOW), []);
assert.deepEqual(parseInbox('[]', NOW), []);
const stored = [mention('s1', NOW - 5), null, 7, { ...mention('s2'), from: 1 }, mention('s3', NOW - 1), mention('s1', NOW - 9)];
const parsed = parseInbox(JSON.parse(JSON.stringify(stored)), NOW);
assert.deepEqual(parsed.map((e) => e.msg), ['s3', 's1']);
assert.ok(parsed.every((e) => e.key === entryKey(e)));
const huge = Array.from({ length: 5000 }, (_, i) => mention(`h${i}`, NOW - i));
assert.equal(parseInbox(huge, NOW).length, INBOX_MAX);
// A key written into storage is not believed: it is made anew.
assert.equal(parseInbox([{ ...mention('k1'), key: 'r forged' }], NOW)[0].key, entryKey(mention('k1')));

console.log('inbox: ok');
