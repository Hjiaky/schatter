// Self-check for src/lib/dm.ts: `node scripts/dm.check.mjs`. The vectors are the Rust core's too
// (core/tests/dm.rs): each side opens what the other sealed, and seals to the same bytes.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { Conversation, PINS_MOST, Pins, SEALED_SIZES, answersOnly, dmChannelId, fromBase64, isSealed, joinMeta, outerFiles, readOuterFiles, sealedFileLen, splitMeta, toBase64 } from '../src/lib/dm.ts';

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
for (const n of [0, 1, 100, 125, 126, 2000, 16000, 24573]) assert.ok(SEALED_SIZES.includes(fromBase64(talk.seal('msg', ada.id, 'samesamesamesame1', '', 'x'.repeat(n))).length - 40), String(n));
assert.equal(talk.seal('msg', ada.id, 'samesamesamesame1', '', 'x'.repeat(24574)), null);
assert.equal(talk.seal('msg', ada.id, 'samesamesamesame1', '{\n}', 'x'), null, 'a meta of two lines');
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
assert.ok(!isSealed(undefined) && !isSealed('{"re":"enc"}') && !isSealed('"enc"') && !isSealed('{"enc"'));
assert.equal(answersOnly('{"re":"x","enc":3,"cmds":["/a"]}'), '{"re":"x"}');
assert.equal(answersOnly('{"re":1}'), undefined);

const h = 'ab'.repeat(32);
assert.deepEqual(readOuterFiles(outerFiles([{ s: 5, h }])), [{ s: 5, h }]);
assert.deepEqual(readOuterFiles(outerFiles([])), []);
for (const bad of [undefined, 'x', '{}', '{"enc":1,"re":"x"}', '{"enc":1,"files":[]}', '{"enc":1,"files":{}}', '{"enc":1,"files":[null]}', `{"enc":1,"files":[{"s":0,"h":"${h}"}]}`, '{"enc":1,"files":[{"s":1,"h":"x"}]}', `{"enc":1,"files":[${Array(11).fill(`{"s":1,"h":"${h}"}`)}]}`]) assert.equal(readOuterFiles(bad), null, bad);

// Whom nothing is written to in the clear any more: kept, and with an end that leads to a seal.
let kept = '';
const pins = new Pins(() => kept, (text) => (kept = text));
assert.ok(!pins.has(mo.id));
pins.add(mo.id);
assert.ok(pins.has(mo.id) && !pins.has(eve.id));
assert.ok(new Pins(() => kept, () => {}).has(mo.id));
for (const damaged of [null, 7, {}, 'zz', `${kept}!`]) assert.ok(!new Pins(() => damaged, () => {}).has(mo.id));
// Another window adds someone: both are kept.
const window2 = new Pins(() => kept, (text) => (kept = text));
window2.add(ada.id);
pins.add('0f'.repeat(32));
assert.equal(kept.length, 3 * 16);
for (let i = 0; i < PINS_MOST; i++) pins.add(i.toString(16).padStart(8, '0').repeat(8));
assert.equal(kept.length, 16 * PINS_MOST);
assert.ok(pins.has(eve.id), 'past its end everyone is remembered');
const long = kept;
pins.add(eve.id);
assert.equal(kept, long);
assert.ok(new Pins(() => kept, () => {}).has(eve.id));
console.log('dm ok');
