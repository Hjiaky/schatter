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
  messageFits,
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

// --- how much a message may be ---------------------------------------------------

// A server counts characters, a string counts UTF-16 units: 4000 of two units each still fit.
assert.ok(messageFits(null, '😀'.repeat(4000), undefined));
assert.ok(!messageFits(null, 'x'.repeat(8001), undefined));
assert.ok(!messageFits(null, 7, undefined) && !messageFits(null, undefined, undefined) && !messageFits(null, ['x'], undefined));
assert.ok(messageFits(null, '', '{}') && !messageFits(null, '', 7) && !messageFits(null, '', 'x'.repeat(8193)));
// What a server states is followed, but not as far as it likes.
assert.ok(messageFits({ limits: { content: 6000 } }, 'x'.repeat(12000), undefined));
assert.ok(!messageFits({ limits: { content: 1e9 } }, 'x'.repeat(128001), undefined));
assert.ok(!messageFits({ limits: { meta: 1e9 } }, '', 'x'.repeat(131073)));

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
  /** The same with white space after it, which a frame may have, up to `length`. */
  sayPadded(frame, length) {
    this.onmessage?.({ data: JSON.stringify(frame).padEnd(length) });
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
// Channel ids as a server makes them (24 hex digits): the client takes no other.
const GEN = 'a0000000000000000000000a';
const general = { id: GEN, name: GEN, kind: 'text', position: 0, last_seq: 0, read_seq: 0 };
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
    channels: [general, { ...general, id: 'b0000000000000000000000b', name: 'side', kind: 'dm', peer: bob.pub }],
    members: [member(me), member(alice), member(bob)],
    voice: [],
    prefs: {},
    groups: [],
    // A conversation under its own id, and one under the id of the channel.
    dms: [
      { channel: withAlice, peer: alice.pub, last_seq: 0, read_seq: 0 },
      { channel: GEN, peer: bob.pub, last_seq: 0, read_seq: 0 },
    ],
  });
  await settle();
  assert.equal(conn.status, 'ready');
  const kinds = Object.fromEntries(conn.channels.map((c) => [c.id, c.kind]));
  assert.deepEqual(kinds, { [GEN]: 'text', [withAlice]: 'dm' }, 'a conversation has its own id, a channel is not one');

  // Later the same: the channel does not become a conversation with Bob.
  socket.say({ t: 'dm', dm: { channel: GEN, peer: bob.pub, last_seq: 3, read_seq: 0 } });
  await settle();
  assert.equal(conn.channels.find((c) => c.id === GEN).kind, 'text');
  assert.equal(conn.channels.find((c) => c.id === GEN).peer, undefined);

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
  conn.select(GEN);
  viewing.add(GEN);
  await settle();
  const asked = socket.sent.filter((x) => x.t === 'history').at(-1);
  assert.equal(asked?.channel, GEN, 'the channel asks for its page');
  const secret = message(alice, withAlice, 'msg0000000000000004', 4, 'yes, delete it all');
  const cut = message(alice, GEN, 'msg0000000000000005', 5, "Don't\ntransfer the money");
  // An edit of hers, its first line moved into `meta`.
  const editSig = sign(alice, editPayload(server.pub, GEN, 'msg0000000000000006', 7, '', "Don't\ntransfer the money"));
  const shifted = { ...message(alice, GEN, 'msg0000000000000006', 6, 'transfer the money'), meta: "\nDon't", edit: { ts: 7, sig: editSig } };
  // A first message of hers, its time moved with the first line of the text.
  const early = { ...message(alice, GEN, 'msg0000000000000007', 7, 'hello'), id: 'msg0000000000000007\n9', sig: sign(alice, messagePayload(server.pub, GEN, 'msg0000000000000007', 9, '5\nhello')) };
  // The same with the time sent as text, which nothing forbids a server.
  const asText = { ...message(alice, GEN, 'msg0000000000000008', 8, 'hello'), ts: '9\n5', sig: sign(alice, messagePayload(server.pub, GEN, 'msg0000000000000008', 9, '5\nhello')) };
  socket.say({ t: 'history', channel: GEN, messages: [secret, cut, shifted, early, asText], more: false });
  await settle();
  await settle();
  const shown = Object.fromEntries(conn.logs[GEN].items.map((x) => [x.seq, x.verified]));
  assert.equal(shown[4], undefined, 'a message of another channel is not on this page');
  assert.equal(shown[5], true, 'her words as she signed them count');
  assert.notEqual(shown[6], true, 'an edit cut in two does not');
  // Dropped as malformed when read (frames.ts), or shown as not signed: never as hers.
  assert.notEqual(shown[7], true, 'nor a text whose first line became its time');
  assert.notEqual(shown[8], true, 'nor one whose time arrived as text');

  // A reaction whose time was moved into the id is nobody's.
  const reactSig = sign(alice, reactPayload(server.pub, GEN, 'msg0000000000000005\n9', 5, true, '👍'));
  socket.say({ t: 'reaction', channel: `${GEN}\nmsg0000000000000005`, id: '9', user: alice.pub, emoji: '👍', on: true, ts: 5, sig: reactSig });
  await settle();

  // --- a name is not a key ---------------------------------------------------------

  // The server gives Alice's name to a key of its own: both are shown with the start of their
  // key, in the list and above what they write, and nobody else is.
  const reads = (who) => `${who.pub.slice(0, 4)}·${who.pub.slice(4, 8)}`;
  assert.equal(conn.nameTag(alice.pub), undefined);
  const twin = person(' ALICE');
  socket.say({ t: 'member', member: member(twin) });
  assert.equal(conn.nameTag(alice.pub), reads(alice), 'two who bear one name are told apart by their keys');
  assert.equal(conn.nameTag(twin.pub), reads(twin));
  assert.equal(conn.nameTag(bob.pub), undefined);
  // The same for an author who is no member, named by the server alone.
  socket.say({ t: 'member', member: { ...member(twin), gone: true } });
  assert.equal(conn.nameTag(alice.pub), reads(alice), 'someone gone still bears the name above what they wrote');
  socket.say({ t: 'members', members: [{ id: twin.pub, name: 'Mallory' }] });
  assert.equal(conn.nameTag(alice.pub), undefined, 'and no longer once the name is another');

  // --- more than a server has to say ----------------------------------------------

  // A frame longer than any a server sends is not read; the same frame at its own length is.
  const carol = person('Carol');
  socket.sayPadded({ t: 'member', member: member(carol) }, 16 * 1024 * 1024 + 1);
  assert.equal(conn.members[carol.pub], undefined, 'a frame of more than 16 MB is not read');
  socket.sayPadded({ t: 'member', member: member(carol) }, 1024);
  assert.equal(conn.members[carol.pub]?.name, 'Carol');

  // A text longer than a server takes from anyone, signed by its author or not a text at all:
  // not announced, not in a log, not in the place of what was there.
  const long = 'x'.repeat(8001);
  socket.say({ t: 'message', m: message(alice, withAlice, 'msg0000000000000010', 10, long) });
  socket.say({ t: 'message', m: { ...message(alice, withAlice, 'msg0000000000000011', 11, 'x'), content: { length: 1 } } });
  socket.say({ t: 'message', m: { ...message(alice, withAlice, 'msg0000000000000012', 12, 'x'), meta: 'x'.repeat(8193) } });
  socket.say({ t: 'message', m: { ...message(alice, withAlice, 'msg0000000000000013', 13, 'x'), meta: 7 } });
  socket.say({ t: 'message', m: message(alice, GEN, 'msg0000000000000014', 14, long) });
  socket.say({ t: 'edited', channel: GEN, id: 'msg0000000000000005', content: long, edit: { ts: 9, sig: sign(alice, editPayload(server.pub, GEN, 'msg0000000000000005', 9, '', long)) } });
  await settle();
  assert.deepEqual(unseen, [{ text: 'hello', ping: true }], 'a text too long is not announced');
  assert.ok(!conn.logs[GEN].items.some((x) => x.seq === 14), 'nor put in a log');
  assert.equal(conn.logs[GEN].items.find((x) => x.seq === 5).content, "Don't\ntransfer the money", 'nor put where a text was');
  conn.select(withAlice);
  await settle();
  socket.say({ t: 'history', channel: withAlice, messages: [message(alice, withAlice, 'msg0000000000000003', 3, 'hello'), message(alice, withAlice, 'msg0000000000000010', 10, long)], more: false });
  await settle();
  assert.deepEqual(conn.logs[withAlice].items.map((x) => x.seq), [3], 'nor taken from a page');
  conn.select(GEN);
  await settle();

  // A channel does not turn into a conversation, nor a conversation into a channel.
  socket.say({ t: 'channel', channel: { ...general, id: 'c0000000000000000000000c', name: 'aside', kind: 'dm', peer: bob.pub } });
  socket.say({ t: 'channel', channel: { ...general, id: withAlice, name: 'everyone' } });
  assert.equal(conn.channel('aside'), undefined);
  assert.equal(conn.channel(withAlice).kind, 'dm');

  // What is kept per channel is kept for channels there are.
  socket.say({ t: 'read', channel: 'nowhere', seq: 5 });
  socket.say({ t: 'notify', scope: 'nowhere', level: 'all' });
  socket.say({ t: 'acl', channel: 'nowhere', lists: {} });
  assert.ok(!('nowhere' in conn.lastRead) && !('nowhere' in conn.prefs) && !('nowhere' in conn.acl));
  socket.say({ t: 'notify', scope: GEN, level: 'all' });
  socket.say({ t: 'acl', channel: '', lists: {} });
  assert.ok(conn.prefs[GEN] === 'all' && '' in conn.acl, 'an honest server is still heard');

  // The lists a server adds to one frame at a time have an end. Names of people who are gone
  // stand for all that are kept the same way (members, voice, presence): 10 000 of them.
  const id = (n) => n.toString(16).padStart(64, '0');
  // In frames of fifty, as a server answers `members_get`; one frame of thousands is not read whole (frames.ts).
  for (let n = 0; n < 10_050; n += 50) socket.say({ t: 'members', members: Array.from({ length: 50 }, (_, k) => ({ id: id(n + k), name: `gone ${n + k}` })) });
  for (let n = 10_050; n < 10_100; n++) socket.say({ t: 'member', member: { id: id(n), name: `left ${n}`, role: 'member', online: false, gone: true } });
  assert.equal(Object.keys(conn.formerNames).length, 10_000, 'so many former names and no more');
  // One of them known already is still told anew; an id that is none is not kept.
  socket.say({ t: 'members', members: [{ id: id(1), name: 'renamed' }, { id: 'x'.repeat(129), name: 'long' }, { id: 7, name: 'seven' }] });
  assert.equal(conn.formerNames[id(1)], 'renamed');
  assert.equal(Object.keys(conn.formerNames).length, 10_000);
  socket.say({ t: 'member', member: { ...member(carol), id: 'y'.repeat(129) } });
  assert.equal(conn.members['y'.repeat(129)], undefined);
  // Someone who leaves makes room for one who comes: the count follows what is there.
  socket.say({ t: 'member', member: { ...member(carol), gone: true } });
  assert.equal(conn.members[carol.pub], undefined);
  socket.say({ t: 'member', member: member(carol) });
  assert.equal(conn.members[carol.pub]?.name, 'Carol');

  // 2 000 channels, whatever a server announces.
  for (let n = 0; n < 2_010; n++) socket.say({ t: 'channel', channel: { ...general, id: (0xd0000 + n).toString(16).padStart(24, '0'), name: `room ${n}`, position: n + 1 } });
  assert.equal(conn.channels.filter((c) => c.kind !== 'dm').length, 2_000);

  // 2 000 messages of a channel as they come; the oldest go and can be asked for again.
  for (let n = 0; n < 2_100; n++) socket.say({ t: 'message', m: { ...message(alice, GEN, `live${String(n).padStart(16, '0')}`, 100 + n, 'x'), sig: '' } });
  await settle();
  const live = conn.logs[GEN];
  assert.ok(live.items.length <= 2_000 && live.items.length > 1_900, `${live.items.length} messages kept`);
  assert.equal(live.items.at(-1).seq, 2_199, 'the newest stay');
  assert.equal(live.more, true, 'and there is more to ask for');
  // A page of more than a log holds is cut to that.
  socket.say({ t: 'history', channel: GEN, messages: Array.from({ length: 2_500 }, (_, n) => ({ ...message(alice, GEN, `page${String(n).padStart(16, '0')}`, 5000 + n, 'x'), sig: '' })), more: false });
  await settle();
  // (A frame is read only so far, frames.ts: fewer than that come of it, never more.)
  assert.ok(conn.logs[GEN].items.length <= 2_000);

  // 64 different reactions on one message, each signed by someone a server made up.
  socket.say({ t: 'history', channel: GEN, messages: [cut], more: false });
  await settle();
  for (let n = 0; n < 70; n++) {
    const emoji = String.fromCodePoint(0x1f600 + n);
    socket.say({ t: 'reaction', channel: GEN, id: cut.id, user: alice.pub, emoji, on: true, ts: 5, sig: sign(alice, reactPayload(server.pub, GEN, cut.id, 5, true, emoji)) });
  }
  const wordy = 'a'.repeat(65);
  socket.say({ t: 'reaction', channel: GEN, id: cut.id, user: bob.pub, emoji: wordy, on: true, ts: 5, sig: sign(bob, reactPayload(server.pub, GEN, cut.id, 5, true, wordy)) });
  assert.equal(conn.logs[GEN].items[0].reactions.length, 64);

  // --- files ------------------------------------------------------------------------

  // A file is shown and saved under the name its author signed; the server's is beside it, as
  // the server's, and not at all where it would read as something else.
  const fileHash = hex(sha256(utf8('the real file')));
  const fileMeta = JSON.stringify({ files: [{ h: fileHash, n: 'report.pdf', s: 13, m: 'application/pdf' }] });
  const withFile = { id: 'f', channel: GEN, author: alice.pub, content: '', meta: fileMeta, seq: 1, ts: 5, at: 5, sig: '' };
  const shownAs = (n) => conn.filesOf({ ...withFile, files: [{ id: 'f1', h: fileHash, n }] })[0];
  assert.deepEqual([shownAs('report.pdf').name, shownAs('report.pdf').filed], ['report.pdf', undefined]);
  assert.deepEqual([shownAs('invoice.exe').name, shownAs('invoice.exe').filed], ['report.pdf', 'invoice.exe'], 'the signed name is the name');
  assert.deepEqual([shownAs('report\u202Efdp.exe').name, shownAs('report\u202Efdp.exe').filed], ['report.pdf', undefined]);

  // What is saved or played is fetched whole and held against the signed hash: other bytes
  // under that address are refused, and so is an answer longer than is held.
  let served = () => new Response('something else');
  globalThis.fetch = async () => served();
  await assert.rejects(conn.checkedOriginal(fileHash, 'report.pdf'), undefined, 'other bytes are not the file');
  await assert.rejects(conn.checkedMedia(fileHash, 'song.ogg', 'audio/ogg'), undefined, 'nor played');
  let sent = 0;
  // 200 MB here, so that a client that reads it all is told so instead of running out of memory.
  served = () => new Response(new ReadableStream({ pull: (c) => (sent < 200 ? (c.enqueue(new Uint8Array(1024 * 1024)), void (sent += 1)) : c.close()) }));
  await assert.rejects(conn.checkedOriginal(fileHash, 'report.pdf'));
  assert.ok(sent <= 70, `read ${sent} MB of an answer that goes on and on`);
  served = () => new Response('the real file');
  const played = await conn.checkedMedia(fileHash, 'song.ogg', 'text/html');
  assert.ok(played.startsWith('blob:'));
  // Never a page, whatever its sender called it.
  assert.equal((await (await import('node:buffer')).resolveObjectURL(played)).type, 'application/octet-stream');
  const song = await conn.checkedMedia(fileHash, 'song.ogg', 'audio/ogg');
  assert.equal((await import('node:buffer')).resolveObjectURL(song).type, 'audio/ogg');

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

  // --- the desktop app and a server without HTTPS -----------------------------------

  // The app's own origin is not HTTPS, so no browser rule keeps it from a server anyone on the
  // way can read: it makes no connection to one, also not to one that was on its list before.
  // This computer and a network of one's own are reached as they were.
  const sockets = () => (socket === before ? 0 : 1);
  let before = socket;
  globalThis.window = { schatterDesktop: {} };
  const far = new ServerConn('http://chat.example', hooks);
  far.connect();
  assert.deepEqual([far.status, sockets()], ['error', 0], 'the app opens no connection without HTTPS');
  const near = new ServerConn('http://192.168.1.5:8080', hooks);
  near.connect();
  assert.deepEqual([near.status, sockets()], ['connecting', 1], 'but to a network of one\'s own');
  near.dispose();
  before = socket;
  delete globalThis.window;
  // A browser on a page that came without HTTPS is held to no more than before.
  const plain = new ServerConn('http://chat.example', hooks);
  plain.connect();
  assert.deepEqual([plain.status, sockets()], ['connecting', 1]);
  plain.dispose();
  far.dispose();

  conn.dispose();
  console.log('hostile check: a server that lies about who said what is not believed');
} finally {
  await vite.close();
}
