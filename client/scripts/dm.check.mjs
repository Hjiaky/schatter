// Self-check for src/lib/dm.ts: `node scripts/dm.check.mjs`. The vectors are the Rust core's too
// (core/tests/dm.rs): each side opens what the other sealed, and seals to the same bytes.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { MAX_CHARS, Conversation, PINS_MOST, Pins, SEALED_SIZES, answersOnly, blank, dmChannelId, fromBase64, isSealed, joinMeta, object, outerFiles, readOuterFiles, sealedFileLen, splitMeta, toBase64 } from '../src/lib/dm.ts';
import { ephFiles } from '../src/lib/files.ts';

const v = JSON.parse(readFileSync(new URL('../../core/tests/dm-vectors.json', import.meta.url), 'utf8'));
const [ada, mo, eve] = v.people;
const both = [Conversation.of(ada.secret, ada.id, v.server, mo.id), Conversation.of(mo.secret, mo.id, v.server, ada.id)];
const bytes = (hex) => Uint8Array.from(hex.match(/../g), (b) => parseInt(b, 16));
assert.equal(dmChannelId(v.server, ada.id, mo.id), v.channel);
assert.equal(dmChannelId(v.server, mo.id, ada.id), v.channel);

for (const talk of both) {
  assert.equal(talk.channel, v.channel);
  for (const t of v.texts) {
    assert.equal(talk.seal(t.purpose, t.author, t.id, t.meta, t.text, bytes(t.nonce)), t.content, t.what);
    assert.deepEqual(talk.open(t.purpose, t.author, t.id, t.content), { meta: t.meta, text: t.text }, t.what);
  }
  for (const f of v.files) {
    const data = Uint8Array.from({ length: f.size }, (_, k) => (k * 7 + f.first) % 251);
    const sealed = fromBase64(f.sealed);
    assert.equal(sealed.length, sealedFileLen(f.size), f.what);
    assert.deepEqual(talk.sealFile(f.author, f.id, f.at, data, bytes(f.nonce)), sealed, f.what);
    assert.deepEqual(new Uint8Array(talk.openFile(f.author, f.id, f.at, f.size, sealed)), data, f.what);
    // Not as another of the list, of another message, of another size, nor changed.
    assert.equal(talk.openFile(f.author, f.id, f.at + 1, f.size, sealed), null);
    assert.equal(talk.openFile(f.author, `${f.id}x`, f.at, f.size, sealed), null);
    assert.equal(talk.openFile(f.author, f.id, f.at, f.size - 1, sealed), null);
    const broken = sealed.slice();
    broken[50] ^= 1;
    assert.equal(talk.openFile(f.author, f.id, f.at, f.size, broken), null);
  }
  for (const r of v.refused) assert.equal(talk.open(r.purpose, r.author, r.id, r.content), null, r.what);
}
// Someone else has another key, whoever they say they are.
const outsider = Conversation.of(eve.secret, eve.id, v.server, ada.id);
for (const t of v.texts) assert.equal(outsider.open(t.purpose, t.author, t.id, t.content), null, t.what);
for (const n of v.nobody) assert.equal(Conversation.of(ada.secret, ada.id, v.server, n.id), null, n.what);
assert.equal(Conversation.of(ada.secret, ada.id, v.server, ada.id), null, 'with oneself');

const [talk] = both;
// Each time another nonce, and so other bytes of the same length.
const [one, two] = [0, 1].map(() => talk.seal('msg', ada.id, 'samesamesamesame1', '', 'same'));
assert.notEqual(one, two);
assert.equal(one.length, two.length);
// The length is one of nine, and a text that would be a tenth is not sealed.
for (const n of [0, 1, 100, 125, 126, 2000, MAX_CHARS]) for (const c of ['x', '🦀']) assert.ok(SEALED_SIZES.includes(fromBase64(talk.seal('msg', ada.id, 'samesamesamesame1', '', c.repeat(n))).length - 40), String(n));
for (const c of ['x', '🦀']) assert.equal(talk.seal('msg', ada.id, 'samesamesamesame1', '', c.repeat(MAX_CHARS + 1)), null);
assert.equal(talk.seal('msg', ada.id, 'samesamesamesame1', 'x'.repeat(24_574), ''), null, 'more than the largest size');
assert.equal(talk.seal('msg', ada.id, 'samesamesamesame1', '{\n}', 'x'), null, 'a meta of two lines');
// What would open for nobody is not sealed.
assert.equal(talk.seal('msg', ada.id, 'samesamesamesame1', '', 'a\0b'), null, 'a text with a zero in it');
assert.equal(talk.seal('msg', ada.id, 'samesamesamesame1', 'x'.repeat(4097), 'x'), null, 'a meta of more than is read');
// Any byte changed anywhere, and any length: null, and nothing thrown.
const raw = fromBase64(one);
for (let i = 0; i < raw.length; i++) {
  const b = raw.slice();
  b[i] ^= 1 << i % 8;
  assert.equal(talk.open('msg', ada.id, 'samesamesamesame1', toBase64(b)), null);
  assert.equal(talk.open('msg', ada.id, 'samesamesamesame1', toBase64(raw.subarray(0, i))), null);
}

// What of a `meta` is outside, and back.
const split = splitMeta('{"re":"msg0000000000001","at":["x"],"all":true,"cmds":["/a"],"game":{"v":1},"x":1}');
assert.deepEqual(JSON.parse(split.outer), { re: 'msg0000000000001', enc: 1 });
assert.deepEqual(JSON.parse(split.inner), { cmds: ['/a'], game: { v: 1 } });
assert.deepEqual(JSON.parse(joinMeta(split.outer, split.inner).meta), { re: 'msg0000000000001', cmds: ['/a'], game: { v: 1 } });
assert.deepEqual(splitMeta(undefined), { outer: '{"enc":1}', inner: '' });
assert.deepEqual(joinMeta('{"enc":1}', ''), { meta: undefined });
// Someone may seal anything: a file, a mention or an answer inside is not taken from there.
assert.deepEqual(joinMeta('{"enc":1}', '{"files":[{}],"at":["x"],"re":"msg0000000000001","ttl":60}'), { meta: undefined });
for (const [outer, inner] of [['{"enc":2}', ''], ['{"enc":"1"}', ''], ['{}', ''], ['x', ''], ['{"enc":1}', '['], ['{"enc":1}', '[]']]) assert.equal(joinMeta(outer, inner), null, outer + inner);
assert.ok(isSealed('{"enc":1}') && isSealed('{"enc":7,"re":"x"}') && isSealed('{"\\u0065nc":null}'));
assert.ok(!isSealed(undefined));
assert.equal(answersOnly('{"re":"x","enc":3,"cmds":["/a"]}'), '{"re":"x"}');
assert.equal(answersOnly('{"re":1}'), undefined);

// A file is not left out without a word, and what cannot be read is not sent without it.
for (const bad of ['{"files":[{}]}', '{"files":null}', '[', '[]']) assert.equal(splitMeta(bad), null, bad);
// Both clients read the same, or one shows what the other calls damaged.
for (const c of v.blank) assert.equal(blank(c.text), c.blank, JSON.stringify(c.text));
for (const c of v.metas) {
  const joined = joinMeta(c.outer, c.inner);
  assert.deepEqual(joined && JSON.parse(joined.meta ?? '{}'), c.read && JSON.parse(c.read), `${c.outer} ${c.inner.slice(0, 60)}`);
}
for (const c of v.sealed) assert.equal(isSealed(c.meta), c.sealed, c.meta.slice(0, 60));
for (const c of v.outer_files) assert.equal(readOuterFiles(c.meta) !== null, c.reads, c.meta);
for (const c of v.inner_files) assert.equal(ephFiles(object(c.meta)) !== null, c.reads, c.meta);

const h = 'ab'.repeat(32);
assert.deepEqual(readOuterFiles(outerFiles([{ s: 5, h }])), [{ s: 5, h }]);
assert.deepEqual(readOuterFiles(outerFiles([])), []);
for (const bad of [undefined, 'x', '{}', '{"enc":1,"re":"x"}', '{"enc":1,"files":[]}', '{"enc":1,"files":{}}', '{"enc":1,"files":[null]}', `{"enc":1,"files":[{"s":0,"h":"${h}"}]}`, '{"enc":1,"files":[{"s":1,"h":"x"}]}', `{"enc":1,"files":[${Array(11).fill(`{"s":1,"h":"${h}"}`)}]}`]) assert.equal(readOuterFiles(bad), null, bad);

// Whom nothing is written to in the clear any more, and which conversation that is: kept, and with an
// end that leads to a seal.
let [kept, talks] = ['', ''];
const window1 = () => new Pins({ read: () => kept, write: (text) => (kept = text) }, { read: () => talks, write: (text) => (talks = text) });
const pins = window1();
const window2 = window1();
const channel = (n) => n.toString(16).padStart(24, '0');
assert.ok(!pins.has(mo.id) && !pins.hasTalk(v.channel) && !window2.has(mo.id));
pins.add([[mo.id, v.channel]]);
assert.ok(pins.has(mo.id) && pins.hasTalk(v.channel) && !pins.has(eve.id) && !pins.hasTalk(channel(1)));
assert.ok(window1().has(mo.id) && window1().hasTalk(v.channel));
// A window that was open all along knows it as well.
const before = window2.changes;
assert.ok(!window2.has(mo.id), 'not before it is asked');
window2.look();
assert.ok(window2.has(mo.id) && window2.hasTalk(v.channel));
assert.ok(window2.changes > before);
for (const damaged of [null, 7, {}, 'zz', `${kept}!`]) assert.ok(!new Pins({ read: () => damaged, write: () => {} }).has(mo.id));
// Another window adds someone: both are kept.
window2.add([[ada.id, channel(2)]]);
pins.add([['0f'.repeat(32), channel(3)]]);
assert.equal(kept.length, 3 * 16);
assert.equal(talks.length, 2 * 16, 'ids that begin alike are one');
// What an older version kept has the people alone, and counts.
const older = new Pins({ read: () => kept, write: () => {} });
assert.ok(older.has(mo.id) && older.names(mo.id) && !older.hasTalk(v.channel));
let written = 0;
const many = new Pins({ read: () => null, write: () => (written += 1) });
many.add(Array.from({ length: PINS_MOST + 5 }, (_, i) => [i.toString(16).padStart(8, '0').repeat(8), channel(i)]));
assert.equal(written, 1);
assert.ok(many.has(eve.id) && !many.names(eve.id), 'past its end everyone is remembered');
many.add([[eve.id, v.channel]]);
assert.equal(written, 1);
console.log('dm ok');
