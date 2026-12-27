// Writes core/tests/dm-vectors.json, what the web client seals, for the Rust core to open and to
// seal to the same bytes: `node scripts/dm-vectors.gen.mjs`. Everything in it is fixed, so writing
// it again changes nothing unless the form does.
import { writeFileSync } from 'node:fs';
import { xchacha20poly1305 } from '@noble/ciphers/chacha.js';
import { ed25519, x25519 } from '@noble/curves/ed25519.js';
import { hkdf } from '@noble/hashes/hkdf.js';
import { sha256 } from '@noble/hashes/sha2.js';
import { Conversation, dmChannelId } from '../src/lib/dm.ts';

const hex = (b) => Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');
const seed = (n) => n.toString(16).padStart(2, '0').repeat(32);
const idOf = (s) => hex(ed25519.getPublicKey(Uint8Array.from(s.match(/../g), (b) => parseInt(b, 16))));
const nonce = (n) => Uint8Array.from({ length: 24 }, (_, i) => (n * 31 + i) & 255);

const server = idOf(seed(0x5e));
const people = { ada: seed(0x0a), mo: seed(0x33), eve: seed(0xee) };
const ids = Object.fromEntries(Object.entries(people).map(([n, s]) => [n, idOf(s)]));
const talk = Conversation.of(people.ada, ids.ada, server, ids.mo);
const other = Conversation.of(people.ada, ids.ada, idOf(seed(0x5f)), ids.mo);
const third = Conversation.of(people.ada, ids.ada, server, ids.eve);

/** What `talk` would seal if it sealed anything: the first message's place, around any bytes. */
const sealAnything = (inside, size) => {
  const bytes = (h) => Uint8Array.from(h.match(/../g), (b) => parseInt(b, 16));
  const utf8 = (s) => new TextEncoder().encode(s);
  const channel = dmChannelId(server, ids.ada, ids.mo);
  const shared = x25519.getSharedSecret(ed25519.utils.toMontgomerySecret(bytes(people.ada)), ed25519.utils.toMontgomery(bytes(ids.mo)));
  const info = ['schatter-dm-key-v1', server, channel, ...[ids.ada, ids.mo].sort()].join('\n');
  const key = hkdf(sha256, shared, utf8('schatter-dm-v1'), utf8(info), 32);
  const plain = new Uint8Array(size);
  plain.set([inside.length >> 8, inside.length & 255, ...inside]);
  const aad = utf8(['schatter-dm-msg-v1', server, channel, ids.ada, 'vector00000000000000'].join('\n'));
  return Buffer.from([...nonce(0), ...xchacha20poly1305(key, nonce(0), aad).encrypt(plain)]).toString('base64');
};
const words = (meta, text) => new TextEncoder().encode(`${meta}\n${text}`);

const texts = [
  ['a short message', 'msg', 'ada', '', 'hi'],
  ['an answer the other way', 'msg', 'mo', '', 'Grüße, 世界 👋\nzweite Zeile'],
  ['the longest that fits the first size', 'msg', 'ada', '', 'x'.repeat(125)],
  ['one byte more', 'msg', 'ada', '', 'x'.repeat(126)],
  ['four thousand characters of four bytes', 'msg', 'mo', '', '🦀'.repeat(4000)],
  ['commands of a bot', 'msg', 'mo', '{"cmds":["/status","/größe"]}', 'Choose:'],
  ['an edit', 'edit', 'ada', '', 'hi there'],
  ['an ephemeral message', 'eph', 'mo', '', 'the door code is 4711'],
  ['a byte order mark is text', 'msg', 'ada', '', '\ufeffx'],
  ['an ephemeral message with a file', 'eph', 'ada', JSON.stringify({ files: [{ n: 'a.txt', s: 3, h: 'ab'.repeat(32), m: 'text/plain' }] }), ''],
].map(([what, purpose, author, meta, text], i) => {
  const id = `vector${String(i).padStart(14, '0')}`;
  return { what, purpose, author: ids[author], id, meta, text, nonce: hex(nonce(i)), content: talk.seal(purpose, ids[author], id, meta, text, nonce(i)) };
});

const files = [
  ['a file of three bytes', 'mo', 0, 3],
  ['one that fills its step', 'ada', 2, 16384],
  ['one byte more', 'ada', 1, 16385],
].map(([what, author, at, size], i) => {
  const data = Uint8Array.from({ length: size }, (_, k) => (k * 7 + i) % 251);
  const sealed = talk.sealFile(ids[author], 'vectorfile0000000001', at, data, nonce(100 + i));
  return { what, author: ids[author], id: 'vectorfile0000000001', at, size, first: i, nonce: hex(nonce(100 + i)), sealed: Buffer.from(sealed).toString('base64') };
});

// Each is the first message above with one thing changed: none of them opens.
const [hi] = texts;
const raw = Buffer.from(hi.content, 'base64');
const flipped = (at) => {
  const b = Buffer.from(raw);
  b[at < 0 ? b.length + at : at] ^= 1;
  return b.toString('base64');
};
const as = (change) => ({ purpose: hi.purpose, author: hi.author, id: hi.id, content: hi.content, ...change });
/** Sealed as it should be, around bytes no client would seal. */
const refused = [
  ['another author', as({ author: ids.mo })],
  ['someone who is not of the two', as({ author: ids.eve })],
  ['another id', as({ id: 'vector00000000000001' })],
  ['as an edit', as({ purpose: 'edit' })],
  ['as an ephemeral message', as({ purpose: 'eph' })],
  ['of another server', as({ content: other.seal('msg', hi.author, hi.id, '', 'hi', nonce(0)) })],
  ['of a conversation with someone else', as({ content: third.seal('msg', hi.author, hi.id, '', 'hi', nonce(0)) })],
  ['the nonce changed', as({ content: flipped(0) })],
  ['the text changed', as({ content: flipped(30) })],
  ['the tag changed', as({ content: flipped(-1) })],
  ['cut short', as({ content: raw.subarray(0, -1).toString('base64') })],
  ['cut to a smaller size', as({ content: raw.subarray(0, 104).toString('base64') })],
  ['longer', as({ content: Buffer.concat([raw, Buffer.alloc(128)]).toString('base64') })],
  ['the tag alone', as({ content: raw.subarray(0, 40).toString('base64') })],
  ['nothing', as({ content: '' })],
  ['no base64', as({ content: '*'.repeat(hi.content.length) })],
  ['base64 for addresses', as({ content: hi.content.replaceAll('+', '-').replaceAll('/', '_').replace(/^./, '-') })],
  ['another spelling', as({ content: `${hi.content}\n` })],
  ['a text in the clear', as({ content: 'hi' })],
  ['more than there is', as({ content: 'A'.repeat(40_000) })],
  // Sealed as it should be, around what no server would have taken in the clear.
  ['a character more than a message has', as({ content: sealAnything(words('', 'x'.repeat(4001)), 4096) })],
  ['the same in emoji', as({ content: sealAnything(words('', '🦀'.repeat(4001)), 16_384) })],
  ['a NUL', as({ content: sealAnything(words('', 'a\0b'), 128) })],
  ['a meta larger than one is', as({ content: sealAnything(words('x'.repeat(4097), 'hi'), 8192) })],
  ['no line between meta and text', as({ content: sealAnything(new TextEncoder().encode('hi'), 128) })],
  ['no UTF-8', as({ content: sealAnything(Uint8Array.of(10, 0xff), 128) })],
].map(([what, v]) => ({ what, ...v }));

// What of it is read, and how: one client must not show what the other calls damaged.
const blank = [
  [true, ['', ' \n\t', '\u0085', '\ufeff', '\u00a0\u2003\u3000\u2028']],
  [false, ['x', ' . ', '\u200b', '\ufeffx']],
].flatMap(([is, all]) => all.map((text) => ({ text, blank: is })));
const deep = (n) => `{"game":${'['.repeat(n - 1)}${']'.repeat(n - 1)}}`;
const metas = [
  ['{"enc":1}', '', {}],
  ['{"re":"x","enc":1}', '{"cmds":["/a"]}', { re: 'x', cmds: ['/a'] }],
  ['{"enc":1.0}', '', {}],
  ['{"enc":1e0}', '', {}],
  ['{"enc":2,"enc":1}', '', {}],
  ['{"enc":1.5}', '', null],
  ['{"enc":"1"}', '', null],
  ['{"enc":true}', '', null],
  ['{"enc":2}', '', null],
  ['{"re":1,"enc":1}', '', {}],
  ['{"re":"\\ud800","enc":1}', '', null],
  ['{"enc":1}', '{"cmds":["\\ud800"]}', null],
  ['{"enc":1}', '{"game":{"\\udc00":1}}', null],
  ['{"enc":1}', '{"cmds":["\\ud83e\\udd80"]}', { cmds: ['🦀'] }],
  ['{"enc":1}', '{"game":1e999}', null],
  ['{"enc":1}', deep(127), JSON.parse(deep(127))],
  ['{"enc":1}', deep(128), null],
  ['{"enc":1}', '{"files":[],"at":["x"],"re":"x"}', {}],
  ['{"enc":1}', '[]', null],
  ['{"enc":1}', '{"cmds":["/a"]', null],
].map(([outer, inner, read]) => ({ outer, inner, read: read && JSON.stringify(read) }));
const sealed = [
  ['{"enc":1}', true],
  ['{"enc":7,"re":"x"}', true],
  ['{"\\u0065nc":null}', true],
  // One that does not read is not read as a text either, if `enc` is in it.
  ['{"enc":1,"x":"\\ud800"}', true],
  ['{"\\u0065\\u006E\\u0063":1,"x":"\\ud800"}', true],
  ['{"enc":1', true],
  ['{"enc":1,"x":1e999}', true],
  [`{"enc":1,"x":${'['.repeat(127)}${']'.repeat(127)}}`, true],
  ['["enc"]', true],
  ['{"re":"enc"}', false],
  ['{"x":"\\ud800"}', false],
  ['{"\\u00e9nc":1', false],
  ['\\u006', false],
  ['\\u00é5nc', false],
  ['', false],
].map(([meta, is]) => ({ meta, sealed: is }));
const h = (n) => n.toString(16).padStart(2, '0').repeat(32);
const outerFiles = [
  ['{"enc":1}', true],
  [`{"enc":1,"files":[{"s":8388608,"h":"${h(1)}"}]}`, true],
  [`{"enc":1,"files":[{"s":16424.0,"h":"${h(1)}"}]}`, true],
  [`{"enc":1,"files":[{"s":8388609,"h":"${h(1)}"}]}`, false],
  [`{"enc":1,"files":[{"s":8388600,"h":"${h(1)}"},{"s":9,"h":"${h(2)}"}]}`, false],
  [`{"enc":1,"files":[{"s":0,"h":"${h(1)}"}]}`, false],
  [`{"enc":1,"files":[{"s":1.5,"h":"${h(1)}"}]}`, false],
  [`{"enc":1,"files":[{"s":1,"h":"${h(1).toUpperCase().replace('01', 'AB')}"}]}`, false],
  ['{"enc":1,"files":[]}', false],
  ['{"enc":1,"re":"x"}', false],
].map(([meta, reads]) => ({ meta, reads }));
const file = (more, n = 1) => ({ n: 'a.txt', s: 3, h: h(n), m: 'text/plain', ...more });
const innerFiles = [
  [[file({}), file({ sp: true }, 2)], true],
  [[file({ m: 'x'.repeat(100) })], true],
  [[file({ m: 'x'.repeat(101) })], false],
  [[file({ m: 'ü'.repeat(51) })], false],
  [[file({ m: '' })], false],
  [[file({ m: undefined })], false],
  [[file({ sp: false })], false],
  [[file({ w: 1, ht: 1 })], false],
  [[file({ n: '../x' })], false],
  [[file({ n: 'a\u202eb' })], false],
  [[file({}), file({})], false],
  [[file({ s: 8388608 }), file({ s: 1 }, 2)], false],
  [[], false],
].map(([files, reads]) => ({ meta: JSON.stringify({ files }), reads }));

writeFileSync(  new URL('../../core/tests/dm-vectors.json', import.meta.url),
  `${JSON.stringify(
    {
      about:
        'Sealed messages both sides make and open alike: core/tests/dm.rs and client/scripts/dm.check.mjs, written by client/scripts/dm-vectors.gen.mjs. texts and files: sealed to these bytes under the nonce given, and opened, by either of the two. A file is `size` bytes, the k-th of them (k * 7 + first) % 251. refused: opens for nobody. blank: whether a text says nothing. metas: what the meta outside and the one inside are together, null where they do not read. sealed: whether what carries a meta came sealed. outer_files and inner_files: whether a list of ephemeral files is one. nobody: ids with which nobody has a conversation.',
      server,
      people: Object.entries(people).map(([name, secret]) => ({ name, secret, id: ids[name] })),
      channel: dmChannelId(server, ids.ada, ids.mo),
      texts,
      files,
      refused,
      blank,
      metas,
      sealed,
      outer_files: outerFiles,
      inner_files: innerFiles,
      nobody: [
        ['no point', '02'.padEnd(64, '0')],
        ['the neutral point', '01'.padEnd(64, '0')],
        ['of order two', `ec${'ff'.repeat(30)}7f`],
        ['of order four', '00'.repeat(32)],
        ['of order eight', '26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc05'],
        ['another spelling of the neutral point', `ee${'ff'.repeat(30)}7f`],
        ['too short', 'ab'],
        ['upper case', ids.mo.toUpperCase()],
      ].map(([what, id]) => ({ what, id })),
    },
    null,
    1,
  )}\n`,
);
