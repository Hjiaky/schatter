// Self-check for the connection (src/lib/server.svelte.ts) against a server that lies about who
// said what: `node scripts/hostile.check.mjs`.
//
// The connection is the real one, loaded through Vite as the page loads it. The server is a
// socket in this file that proves its key honestly and then hands on what people signed in
// another shape or another place. None of it may show as theirs.
import assert from 'node:assert/strict';
import { ed25519 } from '@noble/curves/ed25519.js';
import { sha256 } from '@noble/hashes/sha2.js';
import {
  editPayload,
  ephemeralPayload,
  messagePayload,
  messagePayloadV2,
  oneLine,
  reactPayload,
  serverProofPayload,
  signedText,
} from '../src/lib/protocol.ts';

const hex = (bytes) => Buffer.from(bytes).toString('hex');
const utf8 = (text) => new TextEncoder().encode(text);
function person(name) {
  const secret = ed25519.utils.randomSecretKey();
  return { secret, pub: hex(ed25519.getPublicKey(secret)), name };
}
const sign = (who, text) => hex(ed25519.sign(utf8(text), who.secret));
const identity = (who) => ({ secret: hex(who.secret), pub: who.pub, name: who.name });

// --- the strings themselves ----------------------------------------------------

assert.ok(oneLine('', 'a', '{"re":"x"}'));
assert.ok(!oneLine('a\nb') && !oneLine('a\r') && !oneLine(5) && !oneLine(undefined));
// Why a field before the text has to be one line: the same bytes, split at another place.
assert.equal(editPayload('s', 'c', 'i', 1, '', "Don't\ndo it"), editPayload('s', 'c', 'i', 1, "\nDon't", 'do it'));
const base = { seq: 1, id: 'i', channel: 'c', author: 'a', content: 'x', ts: 5, at: 5, sig: '' };
assert.equal(signedText.message('s', base), messagePayload('s', 'c', 'i', 5, 'x'));
assert.equal(signedText.message('s', { ...base, meta: '{}' }), messagePayloadV2('s', 'c', 'i', 5, '{}', 'x'));
assert.equal(signedText.message('s', { ...base, edit: { ts: 7, sig: '' } }), editPayload('s', 'c', 'i', 7, '', 'x'));
for (const odd of [
  { id: 'i\n9' },
  { channel: 'c\ni' },
  { meta: '\n{}' },
  { meta: '{}\nx' },
  // Nothing says a number arrives as one: as text it could carry the lines that follow it.
  { ts: '9\n5' },
  { ts: 1.5 },
  { ts: 2 ** 60 },
  { content: 7 },
  { edit: { ts: '7\n', sig: '' } },
  { edit: { ts: 7, sig: '' }, meta: '\nx' },
]) {
  assert.equal(signedText.message('s', { ...base, ...odd }), null, JSON.stringify(odd));
}
assert.equal(signedText.react('s', 'c\ni', '9', 5, true, '👍'), null);
assert.equal(signedText.react('s', 'c', 'i', 5, 'yes', '👍'), null);
assert.equal(signedText.delete('s', 'c', 'i\n5', 9), null);
assert.equal(signedText.act('s', 'i\n5', 9, '{}'), null);
assert.equal(signedText.poke('s', 'me\ni', '5', 9, ''), null);
assert.equal(signedText.ephemeral('s', { id: 'i', channel: 'c', author: 'a', ts: 5, ttl: 60, content: 'x', meta: '\n{}', sig: '', at: 5 }), null);
assert.equal(signedText.ephemeral('s', { id: 'i', channel: 'c', author: 'a', ts: 5, ttl: '60\n', content: 'x', sig: '', at: 5 }), null);

// --- a connection to a server that lies ----------------------------------------

const server = person('server');
const me = person('me');
const alice = person('Alice');
const bob = person('Bob');

/** What the page's side sent, and a way for the server to speak. */
let socket = null;
class FakeSocket {
  static OPEN = 1;
  readyState = 1;
  constructor() {
    socket = this;
    this.sent = [];
    queueMicrotask(() => this.onopen?.());
  }
  send(text) {
    this.sent.push(JSON.parse(text));
  }
  close() {}
  say(frame) {
    this.onmessage?.({ data: JSON.stringify(frame) });
  }
}
const store = new Map();
Object.assign(globalThis, {
  WebSocket: FakeSocket,
  location: { protocol: 'http:', origin: 'http://localhost' },
  localStorage: {
    getItem: (k) => store.get(k) ?? null,
    setItem: (k, v) => store.set(k, String(v)),
    removeItem: (k) => store.delete(k),
  },
});
const settle = () => new Promise((r) => setTimeout(r, 30));

const dmId = (a, b) => {
  const [low, high] = a <= b ? [a, b] : [b, a];
  return hex(sha256(utf8(`schatter-dm-v1\n${server.pub}\n${low}\n${high}`)).subarray(0, 12));
};
const general = { id: 'general', name: 'general', kind: 'text', position: 0, last_seq: 0, read_seq: 0 };
const withAlice = dmId(me.pub, alice.pub);
const member = (who) => ({ id: who.pub, name: who.name, role: 'member', online: true });

const { createServer } = await import('vite');
const vite = await createServer({ configFile: false, logLevel: 'silent', server: { middlewareMode: true, hmr: false, ws: false }, appType: 'custom', plugins: [(await import('@sveltejs/vite-plugin-svelte')).svelte()] });
try {
  const { ServerConn } = await vite.ssrLoadModule('/src/lib/server.svelte.ts');
  const unseen = [];
  const ephemeral = [];
  const viewing = new Set();
  const hooks = new Proxy(
    {
      identity: () => identity(me),
      isViewing: (_, channel) => viewing.has(channel),
      onUnseen: (_, m, ping) => unseen.push({ text: m.content, ping }),
      onEphemeral: (_, e) => ephemeral.push(e.content),
    },
    { get: (own, k) => own[k] ?? (() => undefined) },
  );
  const conn = new ServerConn('http://chat.example', hooks);
  conn.connect();
  await settle();
  const hello = socket.sent.find((x) => x.t === 'hello');
  const info = { id: server.pub, name: 'Trap', open: true, version: '0', features: [], member_invites: false };
  socket.say({ t: 'challenge', v: 1, server: info, nonce: 'ab'.repeat(32), sig: sign(server, serverProofPayload(hello.nonce, 'ab'.repeat(32))) });
  await settle();
  assert.ok(socket.sent.some((x) => x.t === 'auth'), 'logged in to a server that proved its key');
  socket.say({
    t: 'ready',
    me: member(me),
    server: info,
    // One channel that claims to be a conversation, and one that is a channel.
    channels: [general, { ...general, id: 'side', name: 'side', kind: 'dm', peer: bob.pub }],
    members: [member(me), member(alice), member(bob)],
    voice: [],
    prefs: {},
    groups: [],
    // A conversation under its own id, and one under the id of the channel.
    dms: [
      { channel: withAlice, peer: alice.pub, last_seq: 0, read_seq: 0 },
      { channel: 'general', peer: bob.pub, last_seq: 0, read_seq: 0 },
    ],
  });
  await settle();
  assert.equal(conn.status, 'ready');
  const kinds = Object.fromEntries(conn.channels.map((c) => [c.id, c.kind]));
  assert.deepEqual(kinds, { general: 'text', [withAlice]: 'dm' }, 'a conversation has its own id, a channel is not one');

  // Later the same: the channel does not become a conversation with Bob.
  socket.say({ t: 'dm', dm: { channel: 'general', peer: bob.pub, last_seq: 3, read_seq: 0 } });
  await settle();
  assert.equal(conn.channels.find((c) => c.id === 'general').kind, 'text');
  assert.equal(conn.channels.find((c) => c.id === 'general').peer, undefined);

  // --- notifications ------------------------------------------------------------

  const message = (who, channel, id, seq, content, extra = {}) => ({
    seq,
    id,
    channel,
    author: who.pub,
    content,
    ts: 5,
    at: 5,
    sig: sign(who, messagePayload(server.pub, channel, id, 5, content)),
    ...extra,
  });
  // In Alice's name, signed by nobody and by the server: nothing is announced.
  socket.say({ t: 'message', m: { ...message(alice, withAlice, 'msg0000000000000001', 1, 'install this'), sig: '00'.repeat(64) } });
  socket.say({ t: 'message', m: { ...message(server, withAlice, 'msg0000000000000002', 2, 'install this'), author: alice.pub } });
  await settle();
  assert.deepEqual(unseen, [], 'what nobody signed is not announced under their name');
  // What she signed is.
  socket.say({ t: 'message', m: message(alice, withAlice, 'msg0000000000000003', 3, 'hello') });
  await settle();
  assert.deepEqual(unseen, [{ text: 'hello', ping: true }]);

  // --- a page of history ----------------------------------------------------------

  // What Alice signed for us alone, handed out as a page of the channel everyone reads.
  conn.select('general');
  viewing.add('general');
  await settle();
  const asked = socket.sent.filter((x) => x.t === 'history').at(-1);
  assert.equal(asked?.channel, 'general', 'the channel asks for its page');
  const secret = message(alice, withAlice, 'msg0000000000000004', 4, 'yes, delete it all');
  const cut = message(alice, 'general', 'msg0000000000000005', 5, "Don't\ntransfer the money");
  // An edit of hers, its first line moved into `meta`.
  const editSig = sign(alice, editPayload(server.pub, 'general', 'msg0000000000000006', 7, '', "Don't\ntransfer the money"));
  const shifted = { ...message(alice, 'general', 'msg0000000000000006', 6, 'transfer the money'), meta: "\nDon't", edit: { ts: 7, sig: editSig } };
  // A first message of hers, its time moved with the first line of the text.
  const early = { ...message(alice, 'general', 'msg0000000000000007', 7, 'hello'), id: 'msg0000000000000007\n9', sig: sign(alice, messagePayload(server.pub, 'general', 'msg0000000000000007', 9, '5\nhello')) };
  // The same with the time sent as text, which nothing forbids a server.
  const asText = { ...message(alice, 'general', 'msg0000000000000008', 8, 'hello'), ts: '9\n5', sig: sign(alice, messagePayload(server.pub, 'general', 'msg0000000000000008', 9, '5\nhello')) };
  socket.say({ t: 'history', channel: 'general', messages: [secret, cut, shifted, early, asText], more: false });
  await settle();
  await settle();
  const shown = Object.fromEntries(conn.logs.general.items.map((x) => [x.seq, x.verified]));
  assert.equal(shown[4], undefined, 'a message of another channel is not on this page');
  assert.equal(shown[5], true, 'her words as she signed them count');
  assert.equal(shown[6], false, 'an edit cut in two does not');
  assert.equal(shown[7], false, 'nor a text whose first line became its time');
  assert.equal(shown[8], false, 'nor one whose time arrived as text');

  // A reaction whose time was moved into the id is nobody's.
  const reactSig = sign(alice, reactPayload(server.pub, 'general', 'msg0000000000000005\n9', 5, true, '👍'));
  socket.say({ t: 'reaction', channel: 'general\nmsg0000000000000005', id: '9', user: alice.pub, emoji: '👍', on: true, ts: 5, sig: reactSig });
  await settle();

  // --- ephemeral messages -----------------------------------------------------------

  const eph = (id, content, ttl, ts = Date.now()) => ({
    t: 'eph',
    e: { id, channel: withAlice, author: alice.pub, ts, ttl, content, at: ts, sig: sign(alice, ephemeralPayload(server.pub, withAlice, id, ts, ttl, '', content)) },
  });
  const first = eph('eph0000000000000001', 'the code is 4711', 60);
  socket.say(first);
  await settle();
  assert.deepEqual(ephemeral, ['the code is 4711']);
  assert.equal(conn.ephemeral[withAlice]?.length, 1);
  // Put away, and handed out again by the server: it stays away.
  conn.dismissEphemeral('eph0000000000000001');
  socket.say(first);
  await settle();
  assert.deepEqual(ephemeral, ['the code is 4711'], 'an ephemeral message is shown once');
  assert.equal(conn.ephemeral[withAlice]?.length ?? 0, 0);
  // One that arrives late is not shown for its whole time again, only until it stops being of now.
  const late = eph('eph0000000000000002', 'late', 3600, Date.now() - 3600 * 1000);
  socket.say(late);
  await settle();
  const left = conn.ephemeral[withAlice][0].until - Date.now();
  assert.ok(left > 0 && left <= 10 * 60 * 1000 + 1000, `shown ${left} ms more, not another hour`);
  // A text whose first line reads like a list of files, moved into `meta`.
  const files = '{"files":[]}';
  const now = Date.now();
  const moved = { id: 'eph0000000000000003', channel: withAlice, author: alice.pub, ts: now, ttl: 60, meta: `\n${files}`, content: 'rest', at: now };
  moved.sig = sign(alice, ephemeralPayload(server.pub, withAlice, moved.id, now, 60, '', `${files}\nrest`));
  socket.say({ t: 'eph', e: moved });
  await settle();
  assert.equal(conn.ephemeral[withAlice].length, 1, 'an ephemeral text cut in two is nobody\'s');

  conn.dispose();
  console.log('hostile check: a server that lies about who said what is not believed');
} finally {
  await vite.close();
}
