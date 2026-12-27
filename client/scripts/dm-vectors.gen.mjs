// Writes core/tests/dm-vectors.json, what the web client seals, for the Rust core to open and to
// seal to the same bytes: `node scripts/dm-vectors.gen.mjs`. Everything in it is fixed, so writing
// it again changes nothing unless the form does.
import { writeFileSync } from 'node:fs';
import { ed25519 } from '@noble/curves/ed25519.js';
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
].map(([what, v]) => ({ what, ...v }));

writeFileSync(
  new URL('../../core/tests/dm-vectors.json', import.meta.url),
  `${JSON.stringify(
    {
      about:
        'Sealed messages both sides make and open alike: core/tests/dm.rs and client/scripts/dm.check.mjs, written by client/scripts/dm-vectors.gen.mjs. texts and files: sealed to these bytes under the nonce given, and opened, by either of the two. A file is `size` bytes, the k-th of them (k * 7 + first) % 251. refused: opens for nobody. nobody: ids with which nobody has a conversation.',
      server,
      people: Object.entries(people).map(([name, secret]) => ({ name, secret, id: ids[name] })),
      channel: dmChannelId(server, ids.ada, ids.mo),
      texts,
      files,
      refused,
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
