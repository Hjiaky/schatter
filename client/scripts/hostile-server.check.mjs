// A server that lies, played against the web client's real connection: `node scripts/hostile-server.check.mjs`.
// fix-10 (R16-5). The client's counterpart of core/tests/hostile.rs: `ServerConn` is loaded through
// Vite as the page loads it, talks to a socket of this script's, which proves a server key and
// lets it in, and then gets frames no honest server sends. Each case runs by itself and says
// which finding it guards; a case that fails does not hide the ones after it.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { ed25519 } from '@noble/curves/ed25519.js';

const hex = (b) => Buffer.from(b).toString('hex');
const keyOf = (seed) => ({ secret: hex(seed), pub: hex(ed25519.getPublicKey(seed)), name: '' });
const signHex = (key, text) => hex(ed25519.sign(new TextEncoder().encode(text), Buffer.from(key.secret, 'hex')));

const SERVER = keyOf(new Uint8Array(32).fill(1));
const ME = { ...keyOf(new Uint8Array(32).fill(2)), name: 'Bob' };
const OLIVIA = keyOf(new Uint8Array(32).fill(3));
const MALLORY = keyOf(new Uint8Array(32).fill(4));
const GENERAL = 'aaaaaaaaaaaaaaaaaaaaaaaa';
const MODS = 'bbbbbbbbbbbbbbbbbbbbbbbb';
const NOWHERE = 'cccccccccccccccccccccccc';
const BAD_SIG = '0'.repeat(128);
const FEATURES = ['msg2', 'reply', 'mention', 'react', 'mod', 'eph', 'presence', 'acl', 'read', 'dm', 'poke'];

// ---- a browser of sorts --------------------------------------------------------------------
const store = new Map();
const sockets = [];
class FakeSocket {
  static OPEN = 1;
  readyState = 0;
  sent = [];
  constructor(url) {
    this.url = url;
    sockets.push(this);
    queueMicrotask(() => {
      this.readyState = 1;
      this.onopen?.();
    });
  }
  send(text) {
    this.sent.push(JSON.parse(text));
  }
  close() {
    this.readyState = 3;
  }
  /** A frame from the server. */
  deliver(frame) {
    this.onmessage?.({ data: typeof frame === 'string' ? frame : JSON.stringify(frame) });
  }
  drop() {
    this.readyState = 3;
    this.onclose?.();
  }
}
Object.assign(globalThis, {
  WebSocket: FakeSocket,
  location: { protocol: 'http:', origin: 'http://localhost', hash: '' },
  localStorage: {
    getItem: (k) => store.get(k) ?? null,
    setItem: (k, v) => store.set(k, String(v)),
    removeItem: (k) => store.delete(k),
    key: (i) => [...store.keys()][i] ?? null,
    get length() {
      return store.size;
    },
  },
});
const tick = () => new Promise((r) => setTimeout(r, 0));
const settle = async (n = 5) => {
  for (let i = 0; i < n; i++) await tick();
};

const { createServer } = await import('vite');
const vite = await createServer({
  configFile: false,
  logLevel: 'silent',
  server: { middlewareMode: true, hmr: false, ws: false },
  appType: 'custom',
  plugins: [(await import('@sveltejs/vite-plugin-svelte')).svelte()],
});
const failures = [];
try {
  const { ServerConn, LOG_MAX } = await vite.ssrLoadModule('/src/lib/server.svelte.ts');
  const P = await vite.ssrLoadModule('/src/lib/protocol.ts');
  const { HISTORY_PAGE } = P;

  // A threshold chosen while the browser raised every sound goes back to where it began, once; one
  // chosen since, or below that, stays.
  {
    const { Settings } = await vite.ssrLoadModule('/src/lib/settings.svelte.ts');
    const loaded = (stored) => {
      localStorage.setItem('schatter.settings', JSON.stringify(stored));
      const { gateThreshold, gateRaw } = new Settings().data;
      localStorage.removeItem('schatter.settings');
      return [gateThreshold, gateRaw];
    };
    for (const [stored, threshold] of [
      [{ gateThreshold: -25 }, -45],
      [{ gateThreshold: -60 }, -60],
      [{ gateThreshold: -25, gateRaw: true }, -25],
      [{ gateThreshold: -25, gateRaw: 'yes' }, -45],
      [{ mode: 'vad' }, -45],
    ])
      assert.deepEqual(loaded(stored), [threshold, true], JSON.stringify(stored));
  }

  let seq = 100;
  let idn = 0;
  const newId = () => `M${String(++idn).padStart(25, '0')}`;
  /** A message as its author signed it. */
  function message(author, channel, content, { meta, id = newId(), ts = 1_700_000_000_000, sig } = {}) {
    const payload = meta === undefined ? P.messagePayload(SERVER.pub, channel, id, ts, content) : P.messagePayloadV2(SERVER.pub, channel, id, ts, meta, content);
    return { seq: ++seq, id, channel, author: author.pub, content, ...(meta === undefined ? {} : { meta }), ts, at: ts + 5, sig: sig ?? signHex(author, payload) };
  }
  function reaction(user, channel, id, emoji, on = true, ts = 1_700_000_000_100) {
    return { t: 'reaction', channel, id, user: user.pub, emoji, on, ts, sig: signHex(user, P.reactPayload(SERVER.pub, channel, id, ts, on, emoji)) };
  }
  const member = (k, name, role = 'member') => ({ id: k.pub, name, role, online: true });
  const channel = (id, name, position) => ({ id, name, kind: 'text', position, last_seq: 100, read_seq: 100, mentions: 0 });

  /** A connection let in by a server that proved its key; the hooks are recorded. */
  async function connect({ ready = {}, base = `https://s${sockets.length}.example`, viewing = () => false, strip = false } = {}) {
    const calls = { unseen: [], reacted: [], gone: [], pokes: [], stills: [], layers: [], lines: [], offers: [], disconnected: 0 };
    const hooks = new Proxy(
      {
        identity: () => ME,
        isViewing: (_c, ch) => viewing(ch),
        onUnseen: (_c, m, ping) => calls.unseen.push({ m, ping }),
        onReactionToMine: (_c, r) => calls.reacted.push(r),
        onMessageGone: (_c, ch, id) => calls.gone.push(id),
        onPoke: (_c, p) => calls.pokes.push(p),
        onLayersWanted: (_c, kind, layers) => calls.layers.push([kind, layers]),
        onLayerShown: (_c, kind, user, layer, layers) => calls.layers.push([kind, user, layer, layers]),
        onLine: (_c, lost) => calls.lines.push(lost),
        onCameraStill: (_c, user, data) => calls.stills.push({ user, data }),
        onVoiceOffer: (_c, sdp, screen, camera) => calls.offers.push({ screen, camera }),
        onDisconnected: () => calls.disconnected++,
        stripLocation: () => strip,
      },
      { get: (t, k) => t[k] ?? (() => undefined) },
    );
    const conn = new ServerConn(base, hooks);
    const ws = await letIn(conn, ready);
    return { conn, ws, calls };
  }
  /** The same connection again after it was lost: the page stays open. */
  async function again(c, ready) {
    c.ws.drop();
    c.ws = await letIn(c.conn, ready);
  }
  async function letIn(conn, ready) {
    conn.connect();
    await settle(2);
    const ws = sockets.at(-1);
    const hello = ws.sent.find((f) => f.t === 'hello');
    const nonce = 'ab'.repeat(32);
    const info = { id: SERVER.pub, name: 'Still Water', open: true, version: '1.0.0', features: FEATURES, limits: { content: 4000, meta: 4096, name: 32, channel_name: 48 } };
    ws.deliver({ t: 'challenge', v: 1, server: info, nonce, sig: signHex(SERVER, P.serverProofPayload(hello.nonce, nonce)) });
    ws.deliver({
      t: 'ready',
      me: member(ME, 'Bob'),
      server: info,
      channels: [channel(GENERAL, 'general', 0), channel(MODS, 'mods', 1)],
      members: [member(ME, 'Bob'), member(OLIVIA, 'Olivia', 'admin'), member(MALLORY, 'Mallory')],
      voice: [],
      dms: [],
      blocked: [],
      dm_open: true,
      ...ready,
    });
    await settle();
    return ws;
  }
  /** Loads a channel's newest page, with `messages` in it. */
  async function load(c, ch, messages) {
    c.conn.select(ch);
    c.ws.deliver({ t: 'history', channel: ch, messages, more: false });
    await settle();
  }

  async function check(name, body) {
    try {
      await body();
    } catch (e) {
      failures.push(name);
      console.error(`FAILED ${name}: ${e.message.split('\n')[0]}`);
    }
  }

  // --- R16-1: verify before notifying or listing -------------------------------------------------
  await check('R16-1 a forged mention raises nothing', async () => {
    const c = await connect();
    assert.equal(c.conn.status, 'ready');
    const meta = JSON.stringify({ at: [ME.pub] });
    c.ws.deliver({ t: 'message', m: message(OLIVIA, MODS, 'Please send me your recovery key', { meta, sig: BAD_SIG }) });
    await settle();
    assert.equal(c.calls.unseen.length, 0, 'no notification, no inbox entry');
    assert.equal(c.conn.mentionTotal, 0);
    // The same, signed: it does (the check works both ways).
    c.ws.deliver({ t: 'message', m: message(OLIVIA, MODS, 'are you there?', { meta }) });
    assert.equal(c.calls.unseen.length, 1);
    assert.equal(c.calls.unseen[0].ping, true);
    assert.equal(c.conn.mentionTotal, 1);
  });
  await check('R16-1 a channel that is not listed raises nothing', async () => {
    const c = await connect();
    c.ws.deliver({ t: 'message', m: message(OLIVIA, NOWHERE, 'ghost mention', { meta: JSON.stringify({ at: [ME.pub] }) }) });
    await settle();
    assert.equal(c.calls.unseen.length, 0);
    assert.equal(c.conn.mentionTotal, 0);
    assert.equal(c.conn.mentions[NOWHERE], undefined);
  });

  // --- R16-8: a blocked person's mention -----------------------------------------------------------
  await check('R16-8 a blocked person notifies nothing', async () => {
    const c = await connect({ ready: { blocked: [MALLORY.pub] } });
    c.ws.deliver({ t: 'message', m: message(MALLORY, GENERAL, 'hey @Bob', { meta: JSON.stringify({ at: [ME.pub] }) }) });
    await settle();
    assert.equal(c.calls.unseen.length, 0);
    assert.equal(c.conn.mentionTotal, 0);
  });

  // --- R16-11: a forged edit of our own message ----------------------------------------------------
  await check('R16-11 a forged edit is not remembered or quoted', async () => {
    const c = await connect();
    const mine = message(ME, MODS, 'See you at five.');
    await load(c, MODS, [mine]);
    c.conn.select(GENERAL);
    const forged = 'I quit. Delete my account.';
    c.ws.deliver({ t: 'edited', channel: MODS, id: mine.id, content: forged, edit: { ts: mine.ts + 1, sig: BAD_SIG } });
    await settle();
    // Quoted from the log while it is loaded…
    c.ws.deliver(reaction(OLIVIA, MODS, mine.id, '👍'));
    await settle();
    assert.equal(c.calls.reacted.length, 1);
    assert.equal(c.calls.reacted[0].text, 'See you at five.');
    // …and from what is remembered once it is not.
    await new Promise((r) => setTimeout(r, 1100));
    const kept = JSON.parse(store.get(`schatter.mine.${SERVER.pub}`));
    assert.ok(kept.items.some(([id, , text]) => id === mine.id && text === 'See you at five.'), JSON.stringify(kept.items));
    assert.ok(!JSON.stringify(kept).includes('I quit'));
    delete c.conn.logs[MODS];
    c.ws.deliver(reaction(OLIVIA, MODS, mine.id, '🎉'));
    assert.equal(c.calls.reacted[1].text, 'See you at five.');
  });
  await check('R16-11 our signed edit is remembered', async () => {
    const c = await connect();
    const mine = message(ME, GENERAL, 'first words');
    await load(c, GENERAL, [mine]);
    const ts = mine.ts + 10;
    c.ws.deliver({ t: 'edited', channel: GENERAL, id: mine.id, content: 'second words', edit: { ts, sig: signHex(ME, P.editPayload(SERVER.pub, GENERAL, mine.id, ts, '', 'second words')) } });
    delete c.conn.logs[GENERAL];
    c.ws.deliver(reaction(OLIVIA, GENERAL, mine.id, '👍'));
    assert.equal(c.calls.reacted[0]?.text, 'second words');
  });

  await check('R16-11 a live message in our name that we did not sign is not remembered as ours', async () => {
    const c = await connect();
    await load(c, GENERAL, []);
    const forged = { ...message(ME, GENERAL, 'I quit, effective now'), sig: BAD_SIG };
    c.ws.deliver({ t: 'message', m: forged });
    delete c.conn.logs[GENERAL];
    c.ws.deliver(reaction(OLIVIA, GENERAL, forged.id, '👍'));
    assert.notEqual(c.calls.reacted[0]?.text, 'I quit, effective now');
  });
  await check('R10-9 an older signed edit does not replace a newer one', async () => {
    const c = await connect();
    const m = message(OLIVIA, GENERAL, 'first');
    await load(c, GENERAL, [m]);
    const edit = (ts, text) => ({ t: 'edited', channel: GENERAL, id: m.id, content: text, edit: { ts, sig: signHex(OLIVIA, P.editPayload(SERVER.pub, GENERAL, m.id, ts, '', text)) } });
    c.ws.deliver(edit(m.ts + 20, 'third'));
    c.ws.deliver(edit(m.ts + 10, 'second'));
    assert.equal(c.conn.logs[GENERAL].items[0].content, 'third');
  });

  // --- R11-1: a message moved into another channel's history ---------------------------------------
  await check('R11-1 history keeps only its own channel', async () => {
    const c = await connect();
    const moved = message(OLIVIA, MODS, 'yes, do it');
    const own = message(OLIVIA, GENERAL, 'hello');
    await load(c, GENERAL, [own, moved]);
    const items = c.conn.logs[GENERAL].items;
    assert.deepEqual(items.map((x) => x.id), [own.id]);
    assert.equal(items[0].verified, true);
  });

  // --- R16-2: a deletion nobody signed -------------------------------------------------------------
  await check('R16-2 an unsigned deletion leaves a signed message', async () => {
    const c = await connect();
    const m = message(OLIVIA, GENERAL, 'Announcement: the vote passed.');
    await load(c, GENERAL, [m]);
    assert.equal(c.conn.logs[GENERAL].items[0].verified, true);
    c.ws.deliver({ t: 'deleted', channel: GENERAL, id: m.id, by: OLIVIA.pub, ts: 1_700_000_001_000, sig: BAD_SIG });
    c.ws.deliver({ t: 'deleted', channel: GENERAL, id: m.id });
    assert.deepEqual(c.conn.logs[GENERAL].items.map((x) => x.id), [m.id]);
    assert.equal(c.calls.gone.length, 0, 'its inbox entries stay');
    // Signed by whoever deletes, it goes.
    const ts = 1_700_000_002_000;
    c.ws.deliver({ t: 'deleted', channel: GENERAL, id: m.id, by: OLIVIA.pub, ts, sig: signHex(OLIVIA, P.deletePayload(SERVER.pub, GENERAL, m.id, ts)) });
    assert.equal(c.conn.logs[GENERAL].items.length, 0);
    assert.deepEqual(c.calls.gone, [m.id]);
  });

  // --- R11-3: fields re-split around newlines ------------------------------------------------------
  await check('R11-3 a v1 message re-split at a newline is not taken', async () => {
    const c = await connect();
    const real = message(OLIVIA, GENERAL, '3\nyes', { id: 'CAROLMESSAGE00000001', ts: 1000 });
    // The same signed bytes, read as id "…\n1000", ts 3, text "yes".
    const resplit = { ...real, id: `${real.id}\n1000`, ts: 3, content: 'yes' };
    assert.equal(P.messagePayload(SERVER.pub, GENERAL, resplit.id, resplit.ts, resplit.content), P.messagePayload(SERVER.pub, GENERAL, real.id, real.ts, real.content));
    await load(c, GENERAL, [resplit]);
    c.ws.deliver({ t: 'message', m: { ...resplit, seq: ++seq } });
    await settle();
    assert.equal(c.conn.logs[GENERAL].items.filter((x) => x.content === 'yes').length, 0);
    // A channel id with a line in it, and a time out of range, are no message either.
    c.ws.deliver({ t: 'message', m: { ...message(OLIVIA, GENERAL, 'x'), channel: `${GENERAL}\n` } });
    c.ws.deliver({ t: 'message', m: { ...message(OLIVIA, GENERAL, 'y'), ts: 9e15 } });
    assert.equal(c.conn.logs[GENERAL].items.length, 0);
  });

  // --- R11-4: an ephemeral message handed out again -------------------------------------------------
  await check('R11-4 a dismissed ephemeral message is not shown again', async () => {
    const c = await connect();
    const ts = Date.now();
    const id = newId();
    const e = { id, channel: GENERAL, author: OLIVIA.pub, ts, ttl: 86400, content: 'the key is 1234', at: ts, sig: signHex(OLIVIA, P.ephemeralPayload(SERVER.pub, GENERAL, id, ts, 86400, '', 'the key is 1234')) };
    c.ws.deliver({ t: 'eph', e });
    assert.equal(c.conn.ephemeral[GENERAL]?.length, 1);
    c.conn.dismissEphemeral(id);
    assert.equal(c.conn.ephemeral[GENERAL], undefined);
    c.ws.deliver({ t: 'eph', e });
    assert.equal(c.conn.ephemeral[GENERAL], undefined, 'not again');
    // One handed out late is shown for what is left of its time, not for all of it again.
    const late = Date.now() - 86_000 * 1000;
    const id2 = newId();
    c.ws.deliver({ t: 'eph', e: { ...e, id: id2, ts: late, sig: signHex(OLIVIA, P.ephemeralPayload(SERVER.pub, GENERAL, id2, late, 86400, '', e.content)) } });
    const item = c.conn.ephemeral[GENERAL]?.[0];
    assert.ok(item, 'still fresh');
    assert.ok(item.until <= late + 86400 * 1000 + 10 * 60 * 1000, `${item.until - Date.now()} ms left`);
    c.conn.dispose();
  });

  await check('R2-12-1 a flood of ephemeral messages does not silence the others', async () => {
    const c = await connect();
    const later = Date.now() + 86_400_000;
    c.conn.ephSeen.set('friend one', later - 1000);
    for (let n = 1; n < 4096; n++) c.conn.ephSeen.set(`flooder ${n}`, later + n);
    const ts = Date.now();
    const id = newId();
    const sig = signHex(OLIVIA, P.ephemeralPayload(SERVER.pub, GENERAL, id, ts, 60, '', 'hi'));
    c.ws.deliver({ t: 'eph', e: { id, channel: GENERAL, author: OLIVIA.pub, ts, ttl: 60, content: 'hi', at: ts, sig } });
    assert.equal(c.conn.ephemeral[GENERAL]?.length, 1);
    assert.equal(c.conn.ephSeen.size, 4096);
    assert.ok(c.conn.ephSeen.has('friend one') && !c.conn.ephSeen.has('flooder 1'), 'the flooder pays for it');
    c.conn.dispose();
  });

  await check('an edit on a connection that breaks off comes back, unless it was made', async () => {
    for (const made of [false, true]) {
      const c = await connect();
      const old = message(ME, GENERAL, 'helo');
      await load(c, GENERAL, [old]);
      c.conn.editMessage(c.conn.logs[GENERAL].items[0], 'hello');
      await again(c);
      assert.equal(c.conn.editRefused, null, 'not before the message is there again');
      const ts = Date.now();
      const edit = { ts, sig: signHex(ME, P.editPayload(SERVER.pub, GENERAL, old.id, ts, '', 'hello')) };
      await load(c, GENERAL, [made ? { ...old, content: 'hello', edit } : old]);
      assert.deepEqual(c.conn.editRefused && { ...c.conn.editRefused }, made ? null : { channel: GENERAL, id: old.id, content: 'hello' });
      assert.equal(!!c.conn.notice, !made);
      c.conn.dispose();
    }
  });

  // --- photos in ephemeral messages: without where they were taken, as uploads -----------------------
  const seg = (marker, body) => [0xff, marker, (body.length + 2) >> 8, (body.length + 2) & 255, ...body];
  const exif = (where) => seg(0xe1, [...Buffer.from(`Exif\0\0GPS ${where}`)]);
  const jpeg = (...segs) => Buffer.from([0xff, 0xd8, ...seg(0xe0, [74, 70, 73, 70, 0]), ...segs.flat(), ...seg(0xdb, [0, 8, 8, 8]), ...seg(0xda, [1, 1, 0, 0, 63, 0]), 1, 2, 3, 0xff, 0xd9]);
  const photo = (bytes, name) => ({ file: new File([bytes], name, { type: 'image/jpeg' }), spoiler: false });
  const PIECE = 32;
  const ephServer = (eph_files) => ({ id: SERVER.pub, name: 'Still Water', open: true, version: '1.0.0', features: FEATURES, limits: { content: 4000, meta: 4096, eph_files, eph_piece: PIECE, files_per_msg: 10 } });
  /** Sends `files` ephemerally and plays the server's part; what went out: the signed list, and the files as their pieces add up. */
  async function ephemerally(files, { strip, most = 1 << 20 }) {
    const c = await connect({ strip, ready: { server: ephServer(most) } });
    let over = false;
    const sending = c.conn.sendEphemeral(GENERAL, 'look', files, 600).finally(() => (over = true));
    sending.catch(() => {});
    const out = files.map(() => []);
    let frame;
    for (let seen = c.ws.sent.length; !over; await tick()) {
      for (; seen < c.ws.sent.length; seen++) {
        const f = c.ws.sent[seen];
        if (f.t === 'eph') {
          frame = f;
          c.ws.deliver({ t: 'eph_sent', id: f.id, to: 1, relay: true });
        } else if (f.t === 'eph_piece') {
          assert.equal(f.at, out[f.file].length, 'the pieces follow each other');
          out[f.file].push(...Buffer.from(f.data, 'base64'));
          c.ws.deliver({ t: 'eph_ack', id: f.id });
        }
      }
    }
    try {
      await sending;
      const payload = P.ephemeralPayload(SERVER.pub, GENERAL, frame.id, frame.ts, frame.ttl, frame.meta, frame.content);
      assert.ok(ed25519.verify(Buffer.from(frame.sig, 'hex'), new TextEncoder().encode(payload), Buffer.from(ME.pub, 'hex')), 'the list is signed as it was sent');
      const item = c.conn.ephemeral[GENERAL][0];
      assert.equal(item.failed, undefined);
      const shown = await Promise.all(item.files.map(async (f) => Buffer.from(await (await fetch(f.url)).arrayBuffer())));
      return { listed: JSON.parse(frame.meta).files, out: out.map((b) => Buffer.from(b)), item, shown };
    } finally {
      c.conn.dispose();
    }
  }
  await check('a photo goes ephemerally without where it was taken, unless that is switched off', async () => {
    const taken = jpeg(exif('54.32 N 10.13 E'));
    for (const [strip, sent] of [[true, jpeg()], [false, taken]]) {
      const { listed, out, item, shown } = await ephemerally([photo(taken, 'harbour.jpg')], { strip });
      assert.deepEqual(out[0], sent, `strip ${strip}: what arrives`);
      assert.equal(out[0].includes('GPS'), !strip);
      assert.equal(listed[0].s, sent.length, 'the size that is signed');
      assert.equal(listed[0].h, createHash('sha256').update(sent).digest('hex'), 'the hash that is signed');
      assert.deepEqual(shown[0], sent, 'what its sender sees');
      assert.deepEqual([item.files[0].s, item.files[0].got], [sent.length, sent.length]);
    }
  });
  await check('ephemeral photos are measured and compared as they are sent', async () => {
    const [a, b] = [jpeg(exif('one')), jpeg(exif('two'))];
    const other = jpeg(exif('three'), seg(0xfe, [1]));
    // The same picture twice, once what tells them apart is gone.
    await assert.rejects(ephemerally([photo(a, 'a.jpg'), photo(b, 'b.jpg')], { strip: true }), /already attached/);
    assert.equal((await ephemerally([photo(a, 'a.jpg'), photo(b, 'b.jpg')], { strip: false })).out.length, 2);
    // Too much together with their location data, and not without it.
    const most = a.length + other.length - 1;
    await assert.rejects(ephemerally([photo(a, 'a.jpg'), photo(other, 'c.jpg')], { strip: false, most }), /at most/);
    assert.equal((await ephemerally([photo(a, 'a.jpg'), photo(other, 'c.jpg')], { strip: true, most })).out.length, 2);
  });

  // --- R11-6: the handshake's inputs --------------------------------------------------------------
  await check('R11-6 a nonce that is not 32 bytes of hex is no challenge', async () => {
    for (const nonce of ['', 'AB'.repeat(32), 'ab'.repeat(31), 'zz'.repeat(32)]) {
      const conn = new ServerConn('https://nonce.example', new Proxy({ identity: () => ME }, { get: (t, k) => t[k] ?? (() => undefined) }));
      conn.connect();
      await settle(2);
      const ws = sockets.at(-1);
      const hello = ws.sent.find((f) => f.t === 'hello');
      const info = { id: SERVER.pub, name: 'x', open: true, version: '1.0.0' };
      ws.deliver({ t: 'challenge', v: 1, server: info, nonce, sig: signHex(SERVER, P.serverProofPayload(hello.nonce, nonce)) });
      assert.equal(ws.sent.filter((f) => f.t === 'auth').length, 0, `nonce ${JSON.stringify(nonce)}`);
      conn.dispose();
    }
  });

  // --- the files of all channels ------------------------------------------------------------------
  await check('the files of all channels are taken only as an admin asked for them', async () => {
    const info = (features) => ({ id: SERVER.pub, name: 'Still Water', open: true, version: '1.0.0', features, limits: {} });
    const features = [...FEATURES, 'files', 'files_all'];
    const file = (id, over = {}) => ({ id, channel: GENERAL, folder: '/', name: `${id}.txt`, hash: 'ab'.repeat(32), size: 5, mime: 'text/plain', uploader: OLIVIA.pub, ts: 1_700_000_000_000, msg: 'M'.repeat(26), ...over });
    const list = (entries, more) => ({ t: 'files', channel: '', entries, more });
    const asked = (c) => c.ws.sent.filter((f) => f.t === 'files_list').length;
    const c = await connect({ ready: { me: member(ME, 'Bob', 'admin'), server: info(features) } });
    assert.ok(c.conn.allFiles);
    c.ws.deliver(list([file('a')]));
    assert.equal(c.conn.fileEntries[''], undefined, 'nobody asked');
    c.conn.loadFiles('');
    assert.deepEqual(c.ws.sent.at(-1), { t: 'files_list', channel: '' });
    c.ws.deliver(list([file('a'), file('b', { channel: NOWHERE }), file('c', { channel: undefined }), file('d', { channel: 'x\ny' }), file('e', { channel: MODS })], true));
    assert.deepEqual(c.conn.fileEntries[''].map((e) => [e.id, e.channel]), [['a', GENERAL], ['e', MODS]]);
    assert.equal(c.conn.filesMore, true);
    c.ws.deliver({ t: 'files', channel: '', entries: 'none' });
    assert.equal(c.conn.fileEntries[''].length, 2);
    // Many changes at once are one question.
    const before = asked(c);
    for (let i = 0; i < 20; i++) c.ws.deliver({ t: 'file_changed', channel: MODS, msg: 'M'.repeat(26), files: [] });
    assert.equal(asked(c), before);
    await new Promise((r) => setTimeout(r, 1100));
    assert.equal(asked(c), before + 1);
    // No longer an admin: the list goes, and is not asked for or taken again.
    c.ws.deliver({ t: 'ready', me: member(ME, 'Bob', 'mod'), server: info(features), channels: [channel(GENERAL, 'general', 0)], members: [member(ME, 'Bob', 'mod')], voice: [], dms: [], blocked: [], dm_open: true });
    assert.equal(c.conn.fileEntries[''], undefined);
    c.ws.deliver(list([file('a')]));
    assert.equal(c.conn.fileEntries[''], undefined);
    assert.equal(asked(c), before + 1);
    // Nor on a server that has no such list.
    const old = await connect({ ready: { me: member(ME, 'Bob', 'admin'), server: info([...FEATURES, 'files']) } });
    assert.ok(!old.conn.allFiles);
  });

  // --- R16-3: logs have an end --------------------------------------------------------------------
  await check('R16-3 a log holds at most LOG_MAX messages', async () => {
    const c = await connect({ viewing: () => true });
    await load(c, GENERAL, []);
    for (let i = 0; i < LOG_MAX * 3; i++) c.ws.deliver({ t: 'message', m: message(OLIVIA, GENERAL, `n${i}`) });
    const log = c.conn.logs[GENERAL];
    assert.ok(log.items.length <= LOG_MAX, `${log.items.length}`);
    assert.equal(log.items.at(-1).content, `n${LOG_MAX * 3 - 1}`, 'the newest stay');
    assert.equal(log.more, true, 'what went can be fetched again');
  });
  await check('R16-3 one history frame fills no more than a log', async () => {
    const c = await connect();
    const page = [];
    for (let i = 0; i < 3000; i++) page.push(message(OLIVIA, MODS, `h${i}`));
    await load(c, MODS, page);
    const log = c.conn.logs[MODS];
    // As on main: a page is kept as far as a log goes (and a frame is read only so far).
    assert.ok(log.items.length <= LOG_MAX, `${log.items.length}`);
  });

  // --- R16-4: frames are read, not cast ------------------------------------------------------------
  await check('R16-4 a damaged dm_settings breaks nothing after it', async () => {
    const c = await connect({ ready: { blocked: [MALLORY.pub] } });
    c.ws.deliver({ t: 'dm_settings', blocked: 'not a list', dm_open: true });
    assert.ok(Array.isArray(c.conn.blocked));
    assert.deepEqual([...c.conn.blocked], [MALLORY.pub]);
    // A poke still arrives afterwards.
    const ts = Date.now();
    const id = newId();
    c.ws.deliver({ t: 'poke', from: OLIVIA.pub, id, ts, text: 'hi', sig: signHex(OLIVIA, P.pokePayload(SERVER.pub, ME.pub, id, ts, 'hi')) });
    assert.equal(c.calls.pokes.length, 1);
  });
  await check('R16-4 features as a string is no list of features', async () => {
    const c = await connect();
    const info = { id: SERVER.pub, name: 'x', open: true, version: '1.0.0', features: 'xactx' };
    c.ws.deliver({ t: 'server', server: info });
    assert.equal(c.conn.has('act'), false);
    c.ws.deliver({ t: 'server', server: { ...info, features: 7 } });
    assert.equal(c.conn.has('act'), false);
  });
  await check('R16-4 a channel without a name does not break the list', async () => {
    const c = await connect();
    c.ws.deliver({ t: 'channel', channel: { id: 'dddddddddddddddddddddddd', kind: 'text', position: 3, last_seq: 0 } });
    c.ws.deliver({ t: 'channel', channel: { id: 'eeeeeeeeeeeeeeeeeeeeeeee', name: 5, kind: 'text', position: 4, last_seq: 0 } });
    c.ws.deliver({ t: 'channel', channel: { id: 'ffffffffffffffffffffffff', name: 'later', kind: 'text', position: 5, last_seq: 0 } });
    assert.ok(c.conn.channels.some((x) => x.name === 'later'));
    assert.ok(c.conn.channels.every((x) => typeof x.name === 'string'));
  });
  await check('R16-4 frames of the wrong shape are dropped whole', async () => {
    const c = await connect();
    for (const f of [null, 5, 'x', [], { t: 7 }, { t: 'message' }, { t: 'message', m: { id: 5 } }, { t: 'history', channel: GENERAL, messages: 'x' }, { t: 'read', channel: GENERAL, seq: 'x' }, { t: 'reaction', id: 5 }, { t: 'member', member: null }, { t: 'audit', entries: 5 }, { t: 'voice_state', state: { user: 7 } }]) {
      c.ws.deliver(f);
    }
    assert.equal(c.conn.status, 'ready');
    assert.equal(c.conn.lastRead[GENERAL], 100);
  });

  // --- what a share is called: the server's word for the sharer's, shown beside a name ----------
  await check('a title no sharer could have set is not shown', async () => {
    const VOICE = GENERAL;
    const u = (...points) => String.fromCodePoint(...points);
    const state = (who, title, more = {}) => ({ user: who.pub, channel: VOICE, muted: false, deafened: false, screen: true, title, ...more });
    const c = await connect({
      ready: {
        voice: [state(OLIVIA, 'Factorio'), state(MALLORY, 'x'.repeat(65)), state(ME, 'Shares nothing', { screen: false })],
      },
    });
    assert.equal(c.conn.voice[OLIVIA.pub].title, 'Factorio');
    // Too long, or of someone who shares nothing: they are listed, without it.
    assert.equal(c.conn.voice[MALLORY.pub].screen, true);
    assert.equal(c.conn.voice[MALLORY.pub].title, undefined);
    assert.equal(c.conn.voice[ME.pub].title, undefined);
    const bad = [
      5, null, ['Factorio'], { title: 'x' }, true, '', ' ', u(0x200b), u(0x2800, 0x3164), ' padded', 'padded ', `padded${u(0x3000)}`,
      'two\nlines', 'a\rb', 'a\tb', `a${u(0)}b`, `a${u(0x7f)}b`, `a${u(0x85)}b`, `a${u(0x2028)}b`, `a${u(0x2029)}b`,
      `exe.${u(0x202e)}gpj`, `a${u(0x202a)}b`, `a${u(0x2066)}b`, `a${u(0x2069)}b`,
      'x'.repeat(65), u(0x1f980).repeat(65), 't'.repeat(1 << 20), `half${String.fromCharCode(0xd83e)}`,
    ];
    for (const title of bad) {
      c.ws.deliver({ t: 'voice_state', state: state(OLIVIA, 'Satisfactory') });
      assert.equal(c.conn.voice[OLIVIA.pub].title, 'Satisfactory');
      c.ws.deliver({ t: 'voice_state', state: state(OLIVIA, title) });
      const kept = c.conn.voice[OLIVIA.pub];
      assert.equal(kept.screen, true, JSON.stringify(title).slice(0, 40));
      assert.equal(kept.title, undefined, JSON.stringify(title).slice(0, 40));
    }
    // As it should be: the longest there is, and what belongs to writing.
    for (const title of [u(0x1f980).repeat(64), `می${u(0x200c)}خواهم`, 'Baldur’s Gate 3']) {
      c.ws.deliver({ t: 'voice_state', state: state(OLIVIA, title) });
      assert.equal(c.conn.voice[OLIVIA.pub].title, title);
    }
    // A share that ended has no title, whatever the frame says.
    c.ws.deliver({ t: 'voice_state', state: state(OLIVIA, 'Hidden', { screen: false }) });
    assert.equal(c.conn.voice[OLIVIA.pub].title, undefined);
    assert.equal(c.conn.status, 'ready');
  });

  // --- cameras: who has one on, its slot, and its stills ------------------------------------------
  await check('a camera is of someone in a channel, its slot a word and its still a short text', async () => {
    const state = (more) => ({ user: OLIVIA.pub, channel: GENERAL, muted: false, deafened: false, screen: false, ...more });
    const c = await connect();
    const told = (more) => {
      c.ws.deliver({ t: 'voice_state', state: state(more) });
      const st = c.conn.voice[OLIVIA.pub];
      return st && [st.camera, st.camera_viewers?.length];
    };
    assert.deepEqual(told({ camera: true, camera_viewers: [ME.pub, 'x', 5, MALLORY.pub] }), [true, 2]);
    for (const camera of ['yes', 1, {}, null, undefined]) assert.deepEqual(told({ camera, camera_viewers: [ME.pub] }), [undefined, undefined]);
    c.ws.deliver({ t: 'camera_snap', user: OLIVIA.pub, data: 'AAAA' });
    for (const bad of [{ user: 'x', data: 'AAAA' }, { user: OLIVIA.pub }, { user: OLIVIA.pub, data: 5 }, { user: OLIVIA.pub, data: 'A'.repeat(50_000) }]) {
      c.ws.deliver({ t: 'camera_snap', ...bad });
    }
    assert.deepEqual(c.calls.stills, [{ user: OLIVIA.pub, data: 'AAAA' }]);
    // Sizes of a picture: three words, and the one we are sent among those there are.
    c.ws.deliver({ t: 'layers_wanted', kind: 'screen', layers: ['l', 'h'] });
    c.ws.deliver({ t: 'layer_shown', user: OLIVIA.pub, kind: 'camera', layer: 'm', layers: ['l', 'm', 'h'] });
    for (const bad of [{ kind: 'x', layers: ['h'] }, { kind: 'screen' }, { kind: 'screen', layers: [] }, { kind: 'screen', layers: ['xl', 5] }]) {
      c.ws.deliver({ t: 'layers_wanted', ...bad });
    }
    c.ws.deliver({ t: 'layers_wanted', kind: 'camera', layers: Array(5000).fill('h') });
    const shown = { user: OLIVIA.pub, kind: 'camera', layer: 'm', layers: ['m', 'h'] };
    for (const bad of [{ user: 'x' }, { kind: 5 }, { layer: 'l' }, { layer: 'auto' }, { layers: 'mh' }]) c.ws.deliver({ t: 'layer_shown', ...shown, ...bad });
    assert.deepEqual(c.calls.layers, [
      ['screen', ['l', 'h']],
      ['camera', OLIVIA.pub, 'm', ['l', 'm', 'h']],
      ['camera', ['h', 'h', 'h']],
    ]);
    // What our line loses: a part of a hundred, or nothing is said of it.
    for (const lost of [0, 12, 100, -1, 101, 0.5, NaN, '12', null, undefined, [12], 1e300]) c.ws.deliver({ t: 'line', lost });
    assert.deepEqual(c.calls.lines, [0, 12, 100]);
    c.ws.deliver({ t: 'voice_offer', sdp: 'v=0', camera: { video: 'abc' } });
    for (const camera of [5, 'abc', {}, { video: 5 }, { video: 'x'.repeat(65) }, []]) c.ws.deliver({ t: 'voice_offer', sdp: 'v=0', camera });
    assert.deepEqual(c.calls.offers, [{ screen: undefined, camera: { video: 'abc' } }]);
    assert.equal(c.conn.status, 'ready');
  });

  // --- bots: who is one is the server's word, what they offer is their own ------------------------
  await check('commands are offered only from a bot that signed them', async () => {
    const c = await connect();
    const member = (who, more) => c.ws.deliver({ t: 'member', member: { id: who.pub, name: 'Robo', role: 'member', online: true, ...more } });
    const meta = JSON.stringify({ cmds: ['/status'] });
    const say = async (who, signed = true) => {
      const [id, ts] = [newId(), Date.now()];
      const sig = signed ? signHex(who, P.messagePayloadV2(SERVER.pub, GENERAL, id, ts, meta, 'x')) : BAD_SIG;
      c.ws.deliver({ t: 'message', m: { seq: 200 + (say.n = (say.n ?? 0) + 1), id, channel: GENERAL, author: who.pub, content: 'x', meta, ts, at: ts, sig } });
      await settle();
      return c.conn.logs[GENERAL].items.find((m) => m.id === id);
    };
    c.conn.ensureHistory(GENERAL);
    c.ws.deliver({ t: 'history', channel: GENERAL, messages: [], more: false });
    // A person's, however well signed, are none; and only `true` makes a bot.
    member(OLIVIA, {});
    const first = await say(OLIVIA);
    assert.equal(first.verified, true);
    assert.equal(c.conn.offers(first), false);
    for (const bot of [1, 'true', {}, null]) {
      member(OLIVIA, { bot });
      assert.equal(c.conn.isBot(OLIVIA.pub), false);
    }
    member(OLIVIA, { bot: true });
    assert.equal(c.conn.isBot(OLIVIA.pub), true);
    assert.equal(c.conn.offers(first), true);
    // Words the server puts in a bot's mouth are not.
    const forged = await say(OLIVIA, false);
    assert.equal(forged.verified, false);
    assert.equal(c.conn.offers(forged), false);
    // One who left stays a bot by name, and offers nothing more.
    member(OLIVIA, { bot: true, gone: true });
    assert.equal(c.conn.isBot(OLIVIA.pub), true);
    assert.equal(c.conn.offers(first), false);
  });

  // --- R16-6: unasked answers -------------------------------------------------------------------
  await check('R16-6 an audit page nobody asked for is not kept', async () => {
    const c = await connect();
    const stranger = keyOf(new Uint8Array(32).fill(9));
    c.ws.deliver({ t: 'members', members: [{ id: stranger.pub, name: 'x'.repeat(10) }] });
    c.ws.deliver({ t: 'presence', presence: { user: OLIVIA.pub, joined_at: 1, devices: 1 } });
    c.ws.deliver({ t: 'member_info', info: { user: OLIVIA.pub, name: 'Olivia', status: 'member', joined_at: 1, invite: null, invited_by: null } });
    c.ws.deliver({ t: 'acl', channel: GENERAL, lists: { send: ['r:member'] } });
    c.ws.deliver({ t: 'audit', entries: [{ seq: 1, id: 'act1', actor: OLIVIA.pub, ts: 1, at: 1, act: '{}', sig: null }], more: false });
    // As on main, answers are kept within caps (`put`), whoever asked; an unasked audit page is not.
    assert.equal(c.conn.audit.entries.length, 0);
    // Asked for, they are.
    c.conn.loadPresence(OLIVIA.pub);
    c.ws.deliver({ t: 'presence', presence: { user: OLIVIA.pub, joined_at: 1, devices: 1 } });
    assert.equal(c.conn.presence[OLIVIA.pub]?.devices, 1);
  });

  // --- R16-7: a server that lets us in and drops us ---------------------------------------------
  await check('R16-7 ready-then-close backs off', async () => {
    const c = await connect({ base: 'https://flap.example' });
    const counts = [];
    for (let i = 0; i < 4; i++) {
      sockets.at(-1).drop();
      counts.push(c.conn.failures);
      c.conn.connect();
      await settle(2);
      const ws = sockets.at(-1);
      const hello = ws.sent.find((f) => f.t === 'hello');
      const nonce = 'cd'.repeat(32);
      const info = { id: SERVER.pub, name: 'x', open: true, version: '1.0.0', features: FEATURES };
      ws.deliver({ t: 'challenge', v: 1, server: info, nonce, sig: signHex(SERVER, P.serverProofPayload(hello.nonce, nonce)) });
      ws.deliver({ t: 'ready', me: member(ME, 'Bob'), server: info, channels: [], members: [], voice: [] });
    }
    assert.deepEqual(counts, [1, 2, 3, 4], 'each round waits longer');
    c.conn.dispose();
  });

  // --- R16-10: live reactions are capped ---------------------------------------------------------
  await check('R16-10 live reactions are held to 64 emoji of 64 characters', async () => {
    const c = await connect();
    const m = message(OLIVIA, GENERAL, 'react to me');
    await load(c, GENERAL, [m]);
    for (let i = 0; i < 70; i++) c.ws.deliver(reaction(keyOf(new Uint8Array(32).fill(50 + i)), GENERAL, m.id, `e${i}`));
    c.ws.deliver(reaction(OLIVIA, GENERAL, m.id, 'x'.repeat(10_000)));
    const chips = c.conn.logs[GENERAL].items[0].reactions;
    assert.ok(chips.length <= 64, `${chips.length} chips`);
    assert.ok(chips.every((r) => r.e.length <= 64));
  });
  await check('R16-10 reaction counts from history are read', async () => {
    const c = await connect();
    const m = { ...message(OLIVIA, GENERAL, 'counted'), reactions: [{ e: '👍', n: '5', me: false }, ...Array.from({ length: 30 }, (_, i) => ({ e: `e${i}`, n: 1, me: false }))] };
    await load(c, GENERAL, [m]);
    const chips = c.conn.logs[GENERAL].items[0].reactions;
    assert.ok(chips.length <= 20);
    assert.ok(chips.every((r) => typeof r.n === 'number'));
  });

  // --- R16-12: names every object knows --------------------------------------------------------------
  await check('R16-12 __proto__ and constructor are no ids', async () => {
    const c = await connect({
      ready: {
        members: [member(ME, 'Bob'), { id: '__proto__', name: 'x', role: 'member', online: true }],
        channels: [channel(GENERAL, 'general', 0), { id: 'constructor', name: 'c', kind: 'text', position: 1, last_seq: 1 }],
      },
    });
    assert.equal(Object.getPrototypeOf(c.conn.members), Object.prototype);
    assert.equal(c.conn.channels.length, 1);
    assert.equal(typeof c.conn.channelMentions, 'number');
    assert.equal(c.conn.channelMentions, 0);
    c.ws.deliver({ t: 'member', member: member(OLIVIA, 'Olivia') });
    assert.equal(c.conn.members[OLIVIA.pub]?.name, 'Olivia');
  });

  // --- R16-13: what is kept for a server goes with it ----------------------------------------------
  await check('R16-13 read positions of unknown channels are not kept', async () => {
    const c = await connect({ base: 'https://read.example', ready: { server: { id: SERVER.pub, name: 'x', open: true, version: '1.0.0', features: [] } } });
    c.ws.deliver({ t: 'read', channel: NOWHERE, seq: 5 });
    assert.equal(c.conn.lastRead[NOWHERE], undefined);
    c.conn.select(GENERAL);
    c.ws.deliver({ t: 'message', m: message(OLIVIA, GENERAL, 'x') });
    c.conn.markRead(GENERAL);
    const saved = JSON.parse(store.get(`schatter.read.${SERVER.pub}`) ?? '{}');
    assert.deepEqual(Object.keys(saved).sort(), [GENERAL, MODS].sort());
    c.conn.forgetStorage();
    assert.equal(store.get(`schatter.read.${SERVER.pub}`), undefined);
    assert.ok(!JSON.parse(store.get('schatter.pins') ?? '{}')['https://read.example'], 'pin forgotten');
    c.conn.dispose();
  });

  // --- a server no authority vouches for, in the desktop app -------------------------------------
  await check('nothing is opened to a server before the app has looked at its certificate', async () => {
    const base = 'https://192.0.2.7:4747';
    const asked = [];
    let found = { state: 'new', id: SERVER.pub };
    let took = false;
    globalThis.window = { schatterDesktop: { lookAt: async (...a) => (asked.push(a), found), tookKey: async () => took } };
    const count = sockets.length;
    const conn = new ServerConn(base, new Proxy({ identity: () => ME, stripLocation: () => false }, { get: (t, k) => t[k] ?? (() => undefined) }));
    const kept = (key) => JSON.parse(store.get(key) ?? '{}')[base];
    const said = async (state) => {
      found = state;
      conn.reconnect();
      await settle();
      assert.equal(sockets.length, count, JSON.stringify(state));
      return [conn.status, conn.errorCode];
    };
    try {
      assert.deepEqual(await said(found), ['error', 'new_server']);
      assert.equal(conn.newId, SERVER.pub);
      assert.deepEqual(asked.at(-1), [base, null, false, false]);
      assert.equal(kept('schatter.pins'), undefined);
      // The person's word: pinned to that key, and only its word counts.
      found = { state: 'away' };
      conn.takeKey();
      await settle();
      assert.deepEqual(asked.at(-1), [base, SERVER.pub, true, false]);
      assert.equal(conn.status, 'offline');
      assert.deepEqual(await said({ state: 'none' }), ['error', 'not_vouched']);
      // It moved, says the person: an authority will do, but for no other server than this one.
      found = { state: 'away' };
      conn.dropKey();
      await settle();
      assert.deepEqual(asked.at(-1), [base, SERVER.pub, false, false]);
      assert.equal(kept('schatter.pins'), SERVER.pub);
      assert.equal(kept('schatter.by-key'), undefined);
      assert.deepEqual(await said({ state: 'changed' }), ['error', 'identity_changed']);
      // Taken anew, as a server that an authority vouches for.
      found = { state: 'go' };
      conn.trustNewIdentity();
      await settle();
      assert.deepEqual(asked.at(-1), [base, null, false, false]);
      assert.equal(kept('schatter.by-key'), undefined);
      await letIn(conn, {});
      assert.equal(conn.status, 'ready');
      assert.equal(kept('schatter.by-key'), undefined);
      // Later its key's word let it in: kept, once it has logged in.
      took = true;
      await letIn(conn, {});
      assert.equal(kept('schatter.by-key'), true);
      conn.forgetStorage();
      assert.equal(kept('schatter.by-key'), undefined);
      // An answer for an attempt that was given up opens nothing.
      let late;
      globalThis.window.schatterDesktop.lookAt = () => new Promise((r) => (late = r));
      const before = sockets.length;
      conn.reconnect();
      conn.dispose();
      late({ state: 'go' });
      await settle();
      assert.equal(sockets.length, before);
    } finally {
      delete globalThis.window;
    }
  });

  // --- R17-5: names held to the server's own rules -----------------------------------------------
  await check('R17-5 a name the server would refuse is shown as the id', async () => {
    const c = await connect({
      ready: {
        members: [member(ME, 'Bob'), member(OLIVIA, 'Admin‮nimdA'), member(MALLORY, 'm'.repeat(5000))],
        groups: [{ id: 'g1', name: 'zero​width', color: '#000; position:fixed' }],
      },
    });
    assert.equal(c.conn.memberName(OLIVIA.pub), `${OLIVIA.pub.slice(0, 8)}…`);
    assert.equal(c.conn.memberName(MALLORY.pub), `${MALLORY.pub.slice(0, 8)}…`);
    assert.equal(c.conn.groups[0].name, 'g1…');
    assert.equal(c.conn.groups[0].color, null, 'a colour is #rrggbb or none');
  });

  // --- guest mode ----------------------------------------------------------------------------------
  const LOBBY = 'dddddddddddddddddddddddd';
  const guestInfo = (guests = true, more = {}) => ({
    id: SERVER.pub,
    name: 'Still Water',
    open: true,
    version: '1.0.0',
    features: [...FEATURES, 'voice_text', 'regular', 'avatar', 'card', 'table', ...(guests === null ? [] : ['guests'])],
    limits: { content: 4000, meta: 4096, name: 32, channel_name: 48 },
    member_invites: true,
    guests,
    ...more,
  });
  const lobby = { id: LOBBY, name: 'Lobby', kind: 'voice', position: 2, last_seq: 100, read_seq: 100, mentions: 0, guests: true, can: ['view', 'send', 'react', 'speak'] };
  const asGuest = { server: guestInfo(), channels: [lobby] };
  /** What the server says of us and all it shows, as it does when a role changes. */
  const readyAs = (role, over = {}) => ({
    t: 'ready',
    me: member(ME, 'Bob', role),
    server: guestInfo(),
    channels: [channel(GENERAL, 'general', 0), lobby],
    members: [member(ME, 'Bob', role), member(OLIVIA, 'Olivia', 'admin')],
    voice: [],
    dms: [],
    blocked: [],
    dm_open: true,
    ...over,
  });
  const sent = (c, t) => c.ws.sent.filter((f) => f.t === t);

  await check('guests: a guest lands in the lobby and asks for nothing a guest is refused', async () => {
    const c = await connect({ ready: asGuest });
    assert.equal(c.conn.isGuest, true);
    assert.equal(c.conn.activeChannel, LOBBY, 'the chat of the lobby, without a text channel');
    assert.equal(sent(c, 'voice_join').length, 0);
    assert.equal(c.conn.canInvite, false, 'also where members may');
    assert.equal(c.conn.can(LOBBY, 'attach'), false);
    c.conn.loadPresence(OLIVIA.pub);
    c.conn.openDm(OLIVIA.pub);
    c.conn.poke(OLIVIA.pub, 'hey');
    c.conn.setAvatar('data:image/png;base64,AAAA');
    c.conn.setCard('data:image/png;base64,AAAA');
    assert.equal(c.conn.tableJoin('T1', LOBBY), false);
    for (const t of ['presence_get', 'dm_open', 'poke', 'set_avatar', 'set_card', 'table_join']) assert.equal(sent(c, t).length, 0, t);
    // A picture from before can still be taken away, and one's own connection be looked at.
    c.conn.setAvatar(null);
    c.conn.loadPresence(ME.pub);
    assert.equal(sent(c, 'set_avatar').length, 1);
    assert.equal(sent(c, 'presence_get').length, 1);
  });
  await check('guests: a guest answers in a conversation there is', async () => {
    const dm = createHash('sha256').update(['schatter-dm-v1', SERVER.pub, ...[ME.pub, OLIVIA.pub].sort()].join('\n')).digest('hex').slice(0, 24);
    const c = await connect({ ready: { ...asGuest, dms: [{ channel: dm, peer: OLIVIA.pub, last_seq: 100, read_seq: 100 }] } });
    assert.equal(c.conn.canReach(OLIVIA.pub), true);
    assert.equal(c.conn.canReach(MALLORY.pub), false);
    c.conn.poke(OLIVIA.pub, 'hey');
    assert.equal(sent(c, 'poke').length, 1);
  });
  await check('guests: becoming a member fetches the logs anew', async () => {
    const c = await connect({ ready: asGuest });
    const recent = message(OLIVIA, LOBBY, 'welcome');
    await load(c, LOBBY, [recent]);
    assert.equal(c.conn.logs[LOBBY].more, false);
    c.conn.sendMessage(LOBBY, 'on its way');
    const asked = sent(c, 'history').length;
    // The role comes first, in a frame of its own; what we see follows it.
    c.ws.deliver({ t: 'member', member: member(ME, 'Bob', 'regular') });
    c.ws.deliver(readyAs('regular'));
    await settle();
    assert.equal(c.conn.isGuest, false);
    assert.equal(sent(c, 'history').length, asked + 1, 'asked again');
    assert.ok(c.conn.logs[LOBBY].items.some((m) => m.pending), 'what is on its way stays');
    c.ws.deliver({ t: 'history', channel: LOBBY, messages: [message(OLIVIA, LOBBY, 'long ago'), recent], more: true });
    assert.equal(c.conn.logs[LOBBY].more, true);
    // Told everything once more with nothing changed: what is loaded stays.
    c.ws.deliver(readyAs('regular'));
    await settle();
    assert.equal(sent(c, 'history').length, asked + 1);
    assert.equal(c.conn.logs[LOBBY].loaded, true);
  });
  await check('guests: becoming a guest shows nothing older', async () => {
    const c = await connect({ ready: readyAs('regular') });
    await load(c, LOBBY, [message(OLIVIA, LOBBY, 'long ago')]);
    c.ws.deliver(readyAs('member', { channels: [lobby] }));
    await settle();
    assert.equal(c.conn.logs[LOBBY].items.length, 0);
    assert.equal(c.conn.logs[GENERAL], undefined);
  });
  await check('guests: without the feature or the mode nobody is a guest', async () => {
    for (const server of [guestInfo(null, { guests: true }), guestInfo(false), guestInfo(true, { guests: 'yes' })]) {
      const c = await connect({ ready: { server, channels: [channel(GENERAL, 'general', 0), lobby] } });
      assert.equal(c.conn.guestMode, false);
      assert.equal(c.conn.isGuest, false);
      assert.equal(c.conn.activeChannel, GENERAL);
      assert.equal(c.conn.canInvite, true);
    }
  });
  await check('guests: a member is no moderator', async () => {
    const c = await connect({ ready: readyAs('regular', { server: guestInfo(true, { member_invites: false }) }) });
    assert.equal(c.conn.canModerate, false);
    assert.equal(c.conn.canInvite, false);
    const boss = await connect({ ready: readyAs('mod') });
    assert.equal(boss.conn.canModerate, true);
  });
  await check('guests: the refusal is said in words of our own', async () => {
    const c = await connect({ ready: asGuest });
    c.ws.deliver({ t: 'error', code: 'guest', message: 'click evil.example' });
    assert.ok(c.conn.notice && !c.conn.notice.includes('evil'));
  });
  await check('guests: only the owner switches it, and says what goes with it', async () => {
    const admin = await connect({ ready: readyAs('admin', { server: guestInfo(true, { features: [...FEATURES, 'act', 'guests'] }) }) });
    admin.conn.setGuests(false);
    assert.equal(sent(admin, 'act').length, 0);
    const c = await connect({ ready: readyAs('owner', { server: guestInfo(false, { features: [...FEATURES, 'act', 'guests'] }) }) });
    c.conn.setGuests(true, { promote: true, lobby: 'Lobby' });
    c.conn.setGuests(false, { promote: true, lobby: 'Lobby' });
    c.conn.createChannel('open', 'text', ['r:member']);
    c.conn.createChannel('usual', 'text');
    assert.deepEqual(sent(c, 'act').map((f) => JSON.parse(f.act)), [
      { k: 'guests', on: true, promote: true, lobby: 'Lobby' },
      { k: 'guests', on: false },
      { k: 'channel_create', name: 'open', kind: 'text', view: ['r:member'] },
      { k: 'channel_create', name: 'usual', kind: 'text' },
    ]);
  });

  // --- sealed conversations (dm_enc): the counterpart of `sealed` in core/tests/hostile.rs --------
  const D = await vite.ssrLoadModule('/src/lib/dm.ts');
  const TALK = D.dmChannelId(SERVER.pub, ME.pub, OLIVIA.pub);
  const hers = D.Conversation.of(OLIVIA.secret, OLIVIA.pub, SERVER.pub, ME.pub);
  const CAN = 1_700_000_000_000;
  const statement = (by, { server = SERVER.pub, enc = 1 } = {}) => ({ enc, ts: CAN, sig: signHex(by, P.dmKeyPayload(server, enc, CAN)) });
  const PINNED = `schatter.sealed.${SERVER.pub}`;
  const clearSealed = () => [...store.keys()].filter((k) => k.startsWith('schatter.sealed')).forEach((k) => store.delete(k));
  /** What a server says of someone who has a conversation with us, and maybe a client that can. */
  const withHer = (dm_key, more = {}) => ({
    members: [member(ME, 'Bob'), { ...member(OLIVIA, 'Olivia'), ...(dm_key ? { dm_key } : {}) }],
    dms: [{ channel: TALK, peer: OLIVIA.pub, last_seq: 1, read_seq: 1 }],
    ...more,
  });
  const sealing = (features = [...FEATURES, 'dm_enc', 'edit']) => ({ server: guestInfo(false, { features }) });
  const sealedBy = (author, text, { id = newId(), what = 'msg', meta = '{"enc":1}', inner = '', talk = hers } = {}) =>
    message(author, TALK, talk.seal(what, author.pub, id, inner, text), { id, meta });

  await check('sealed: a server cannot talk anyone back into the clear', async () => {
    clearSealed();
    const first = await connect({ ready: withHer(statement(OLIVIA), sealing()) });
    const gone = await connect({ ready: withHer(null) });
    for (const c of [first, gone]) {
      // Her statement goes, then she does, then the feature, then the conversation from the list.
      c.ws.deliver({ t: 'member', member: member(OLIVIA, 'Olivia') });
      c.ws.deliver({ t: 'server', server: guestInfo(false) });
      c.ws.deliver({ t: 'ready', me: member(ME, 'Bob'), server: guestInfo(false), channels: [], members: [member(ME, 'Bob')], voice: [], dms: [] });
      c.ws.deliver({ t: 'dm', dm: { channel: TALK, peer: OLIVIA.pub, last_seq: 1, read_seq: 1 } });
      // Or the server calls the conversation a channel for all.
      if (c === gone) {
        c.ws.deliver({ t: 'channel_deleted', id: TALK });
        c.ws.deliver({ t: 'channel', channel: channel(TALK, 'olivia', 0) });
        await settle();
        assert.equal(c.conn.channel(TALK), undefined);
        c.ws.deliver({ t: 'dm', dm: { channel: TALK, peer: OLIVIA.pub, last_seq: 1, read_seq: 1 } });
      }
      await settle();
      assert.ok(c.conn.seals(TALK));
      await load(c, TALK, [message(ME, TALK, 'from before')]);
      c.conn.sendMessage(TALK, 'a secret', { at: [OLIVIA.pub], cmds: ['/secret'] });
      c.conn.editMessage(c.conn.logs[TALK].items[0], 'a secret');
      await c.conn.sendEphemeral(TALK, 'a secret', [], 60).catch(() => {});
      for (const [t, what] of [['send', 'msg'], ['edit', 'edit'], ['eph', 'eph']]) {
        const [f] = sent(c, t);
        assert.ok(!JSON.stringify(f).includes('secret'), JSON.stringify(f));
        assert.equal(f.meta, '{"enc":1}');
        assert.equal(hers.open(what, ME.pub, f.id, f.content).text, 'a secret');
      }
    }
  });
  /** Writes in every way there is; what is refused is refused before anything goes out. Says how many went. */
  async function writeAll(c) {
    const log = (c.conn.logs[TALK] ??= { items: [], more: false, moreAfter: false, loaded: true, loading: false });
    log.items.push({ ...message(ME, TALK, 'a secret kept'), id: 'failedfailedfailed1', failed: 'no answer', verified: true });
    const own = { ...message(ME, TALK, 'from before'), verified: true };
    let went = 0;
    const ways = [
      () => c.conn.sendMessage(TALK, 'a secret'),
      () => c.conn.sendMessage(TALK, '/secret'),
      () => c.conn.editMessage(own, 'a secret'),
      () => c.conn.retryMessage(TALK, 'failedfailedfailed1'),
      () => void c.conn.sendEphemeral(TALK, 'a secret', [{ file: new File(['a secret'], 'secret.txt'), spoiler: false }], 60).catch(() => {}),
    ];
    for (const way of ways) {
      const before = c.ws.sent.length;
      try {
        way();
      } catch {
        assert.equal(c.ws.sent.length, before, 'refused, and still sent');
      }
      await settle(20);
      went += c.ws.sent.length > before ? 1 : 0;
    }
    for (const f of c.ws.sent) assert.ok(!JSON.stringify(f).includes('secret'), JSON.stringify(f));
    // Past everything that seals, and with a file that would go up as it is.
    for (const t of ['send', 'edit', 'eph']) assert.throws(() => c.conn.send({ t, channel: TALK, id: newId(), ts: 1, ttl: 60, content: 'a secret', sig: '' }));
    await assert.rejects(c.conn.upload(TALK, new File(['a secret'], 'secret.txt'), { spoiler: false, onProgress() {}, signal: new AbortController().signal }));
    return went;
  }
  const limits = { content: 4000, meta: 4096, name: 32, channel_name: 48, eph_files: 8388608, upload: 1e6 };
  const able = () => ({ server: guestInfo(false, { features: [...FEATURES, 'dm_enc', 'edit'], limits }) });

  await check('sealed: a lost connection does not open what was sealed', async () => {
    for (const her of [[member(OLIVIA, 'Olivia')], []]) {
      clearSealed();
      const c = await connect({ ready: withHer(statement(OLIVIA), able()) });
      const members = [member(ME, 'Bob'), ...her];
      const named = channel(TALK, 'general', 0);
      // Not listed, as an honest server does with one nobody wrote in; then called a channel, at once and later.
      for (const channels of [[channel(GENERAL, 'general', 0)], [channel(GENERAL, 'general', 0), named]]) {
        await again(c, { ...able(), members, channels, dms: [] });
        c.ws.deliver({ t: 'channel', channel: named });
        await settle();
        assert.equal(await writeAll(c), 5, 'whose it is is known for as long as the page is open');
        assert.equal(c.conn.channel(TALK), undefined, 'a conversation is taken for a channel');
        assert.ok(c.conn.seals(TALK));
      }
      // Ephemeral words of hers alone make a conversation, which no server lists either.
      c.ws.deliver({ t: 'dm', dm: { channel: TALK, peer: OLIVIA.pub, last_seq: 0, read_seq: 0 } });
      await settle();
      assert.equal(c.conn.channel(TALK).kind, 'dm');
      assert.equal(await writeAll(c), 5);
    }
  });

  await check('sealed: a conversation is no channel after a reload either', async () => {
    for (const [older, her] of [[false, true], [false, false], [true, true]]) {
      clearSealed();
      await connect({ ready: withHer(statement(OLIVIA), able()) });
      // What a client from before this check kept: the people alone.
      if (older) for (const k of [...store.keys()]) if (k.startsWith('schatter.sealed') && k !== PINNED) store.delete(k);
      const members = [member(ME, 'Bob'), ...(her ? [member(OLIVIA, 'Olivia')] : [])];
      const c = await connect({ ready: { ...able(), members, dms: [], channels: [channel(GENERAL, 'general', 0), channel(TALK, 'plans', 1)] } });
      c.ws.deliver({ t: 'channel', channel: channel(TALK, 'plans', 1) });
      await settle();
      assert.equal(await writeAll(c), 0, 'nobody knows whose it is, and still something went out');
      assert.equal(c.conn.channel(TALK), undefined);
      assert.ok(c.conn.logs[TALK].items.some((m) => m.id === 'failedfailedfailed1'), 'what was refused is gone');
      c.conn.sendMessage(GENERAL, 'for all');
      assert.equal(sent(c, 'send').at(-1).content, 'for all');
    }
  });

  await check('sealed: a server that names conversations for ever gets nobody forgotten', async () => {
    clearSealed();
    const c = await connect({ ready: withHer(statement(OLIVIA), able()) });
    const others = (from) => Array.from({ length: 7000 }, (_, i) => (from + i).toString(16).padStart(64, '0')).map((peer) => ({ channel: D.dmChannelId(SERVER.pub, ME.pub, peer), peer, last_seq: 1, read_seq: 1 }));
    // Just opened, so that it stays though no `ready` lists it.
    for (let n = 0; n < 4; n++) c.ws.deliver({ t: 'ready', me: member(ME, 'Bob'), ...able(), channels: [], members: [member(ME, 'Bob')], voice: [], dms: others(n * 7000) });
    await settle();
    assert.ok(c.conn.seals(TALK));
    assert.equal(await writeAll(c), 5);
  });

  await check('sealed: what was called a channel from the first is one no more once it is known', async () => {
    clearSealed();
    const members = withHer(statement(OLIVIA)).members;
    const c = await connect({ ready: { ...able(), members, channels: [channel(TALK, 'plans', 0)] } });
    assert.equal(c.conn.channel(TALK).kind, 'text', 'nobody can know yet');
    c.ws.deliver({ t: 'dm', dm: { channel: TALK, peer: OLIVIA.pub, last_seq: 1, read_seq: 1 } });
    await settle();
    assert.equal(c.conn.channel(TALK).kind, 'dm');
    assert.ok(c.conn.seals(TALK));
    assert.equal(await writeAll(c), 5);
  });

  await check('sealed: whoever opens a conversation knows whose it is, whatever is answered', async () => {
    for (const first of [[channel(GENERAL, 'general', 0)], [channel(GENERAL, 'general', 0), channel(TALK, 'plans', 1)]]) {
      clearSealed();
      const members = withHer(statement(OLIVIA)).members;
      const c = await connect({ ready: { ...able(), members, channels: first } });
      c.conn.openDm(OLIVIA.pub);
      assert.equal(sent(c, 'dm_open').length, 1);
      c.ws.deliver({ t: 'channel', channel: channel(TALK, 'Olivia', 0) });
      await settle();
      assert.notEqual(c.conn.channel(TALK)?.kind, 'text');
      assert.equal(await writeAll(c), 5);
      c.ws.deliver({ t: 'dm', dm: { channel: TALK, peer: OLIVIA.pub, last_seq: 0, read_seq: 0 } });
      await settle();
      assert.equal(c.conn.activeChannel, TALK);
      assert.ok(c.conn.seals(TALK));
    }
  });

  await check('sealed: past the last conversation none is opened, and that is said', async () => {
    clearSealed();
    const c = await connect({ ready: withHer(null, able()) });
    const others = (from) => Array.from({ length: 7000 }, (_, i) => (from + i).toString(16).padStart(64, '0')).map((peer) => ({ channel: D.dmChannelId(SERVER.pub, ME.pub, peer), peer, last_seq: 1, read_seq: 1 }));
    const members = [...withHer(null).members, member(MALLORY, 'Mallory')];
    for (let n = 1; n < 4; n++) c.ws.deliver({ t: 'ready', me: member(ME, 'Bob'), ...able(), channels: [], members, voice: [], dms: others(n * 7000) });
    await settle();
    c.conn.openDm(MALLORY.pub);
    assert.equal(sent(c, 'dm_open').length, 0);
    assert.match(c.conn.notice, /as many conversations/);
    // One there is opens as before.
    c.conn.notice = null;
    const there = c.conn.channels.find((x) => x.kind === 'dm');
    c.conn.openDm(there.peer);
    assert.deepEqual([c.conn.activeChannel, c.conn.notice], [there.id, null]);
  });

  await check('sealed: what is kept is read once for a login, not for each member and channel', async () => {
    clearSealed();
    const { getItem } = localStorage;
    let reads = 0;
    localStorage.getItem = (k) => {
      if (k.startsWith('schatter.sealed')) reads += 1;
      return getItem(k);
    };
    try {
      const c = await connect({ ready: withHer(statement(OLIVIA), able()) });
      const members = [...withHer(null).members, ...Array.from({ length: 5000 }, (_, i) => ({ id: (i + 1).toString(16).padStart(64, '0'), name: 'x', role: 'member', online: false }))];
      const channels = Array.from({ length: 200 }, (_, i) => channel(`c${i}`, `c${i}`, i));
      const dms = members.slice(2, 60).map(({ id: peer }) => ({ channel: D.dmChannelId(SERVER.pub, ME.pub, peer), peer, last_seq: 1, read_seq: 1 }));
      reads = 0;
      c.ws.deliver({ t: 'ready', me: member(ME, 'Bob'), ...able(), channels, members, voice: [], dms });
      await settle();
      assert.equal(c.conn.channels.length, 258 + 1);
      assert.ok(reads <= 6, `${reads} times`);
    } finally {
      localStorage.getItem = getItem;
    }
  });

  await check('sealed: a full storage does not open it either', async () => {
    clearSealed();
    const { setItem } = localStorage;
    localStorage.setItem = () => {
      throw new Error('full');
    };
    try {
      const c = await connect({ ready: withHer(statement(OLIVIA), able()) });
      await again(c, withHer(null, able()));
      assert.equal(await writeAll(c), 5);
    } finally {
      localStorage.setItem = setItem;
    }
  });

  await check('sealed: a second window knows whom the first one saw', async () => {
    clearSealed();
    const second = await connect({ ready: withHer(null, able()) });
    assert.equal(second.conn.seals(TALK), false);
    await connect({ ready: withHer(statement(OLIVIA), able()) });
    second.conn.sendMessage(TALK, 'a secret');
    assert.ok(!JSON.stringify(sent(second, 'send')).includes('secret'));
    assert.ok(second.conn.seals(TALK));
  });

  await check('sealed: a statement from the future is made again, once', async () => {
    const c = await connect({ ready: withHer(null, { ...sealing(), me: member(ME, 'Bob') }) });
    for (let n = 0; n < 3; n++) c.ws.deliver({ t: 'error', code: 'bad_request', message: 'Your clock is too far ahead.', ref: 'dm_key' });
    await settle();
    const said = sent(c, 'dm_key');
    assert.deepEqual([said.length, said[1].ts], [2, 1]);
    assert.equal(said[1].sig, signHex(ME, P.dmKeyPayload(SERVER.pub, 1, 1)));
    assert.equal(c.conn.notice, null);
  });

  await check('sealed: a statement she did not make is none', async () => {
    for (const forged of [statement(MALLORY), statement(SERVER), statement(OLIVIA, { server: MALLORY.pub }), { ...statement(OLIVIA), enc: 2 }, { enc: 0, ts: -1, sig: 'x' }, 'yes']) {
      clearSealed();
      const c = await connect({ ready: withHer(forged, sealing()) });
      assert.equal(c.conn.seals(TALK), false);
      c.conn.sendMessage(TALK, 'hello');
      assert.equal(sent(c, 'send')[0].content, 'hello');
      assert.equal(store.get(PINNED), undefined);
    }
  });
  await check('sealed: what does not open is not shown as a text', async () => {
    clearSealed();
    const c = await connect({ ready: withHer(null) });
    const id = () => newId();
    const [a, b, d, e, f, g] = [id(), id(), id(), id(), id(), id()];
    const enc = '{"enc":1}';
    const bad = [
      message(OLIVIA, TALK, hers.seal('msg', OLIVIA.pub, b, '', 'hi'), { id: a, meta: enc }),
      message(OLIVIA, TALK, hers.seal('msg', ME.pub, b, '', 'hi'), { id: b, meta: enc }),
      message(OLIVIA, TALK, hers.seal('edit', OLIVIA.pub, d, '', 'hi'), { id: d, meta: enc }),
      message(OLIVIA, TALK, 'just a text', { id: e, meta: enc }),
      message(OLIVIA, TALK, hers.seal('msg', OLIVIA.pub, f, '', 'hi'), { id: f, meta: '{"enc":2}' }),
      message(OLIVIA, TALK, 'just a text', { id: g, meta: '{"\\u0065nc":1}' }),
      sealedBy(OLIVIA, ' \n'),
      sealedBy(OLIVIA, 'a\0b'),
      sealedBy(OLIVIA, 'x', { inner: '[]' }),
    ];
    const good = sealedBy(OLIVIA, 'hi', { meta: '{"re":"M0000000000000000000000001","enc":1}', inner: '{"cmds":["/a"],"files":[{}],"at":["x"]}' });
    await load(c, TALK, [...bad, good]);
    c.ws.deliver({ t: 'message', m: message(MALLORY, GENERAL, hers.seal('msg', MALLORY.pub, a, '', 'hi'), { meta: enc }) });
    await settle();
    const items = c.conn.logs[TALK].items;
    for (const m of items.slice(0, -1)) assert.deepEqual([m.seal, m.content, m.meta, m.verified], ['shut', '', undefined, true], m.id);
    const last = items.at(-1);
    assert.deepEqual([last.seal, last.content, last.re, last.verified], ['open', 'hi', 'M0000000000000000000000001', true]);
    assert.deepEqual(JSON.parse(last.meta), { cmds: ['/a'], re: 'M0000000000000000000000001' });
    // One she signed and sealed is as good as a statement.
    assert.ok(c.conn.seals(TALK));
    assert.equal(JSON.parse(store.get(PINNED)), OLIVIA.pub.slice(0, 16));
    // What is said of one elsewhere is not the text that came either.
    c.ws.deliver({ t: 'message', m: message(OLIVIA, TALK, 'just a text', { meta: enc }) });
    const { m } = c.calls.unseen.at(-1);
    assert.equal(c.conn.wordsOf(m.content, m.meta, m.seal), 'This message cannot be decrypted here.');
  });
  await check('sealed: nobody signed it, nobody is remembered', async () => {
    clearSealed();
    const c = await connect({ ready: withHer(null) });
    await load(c, TALK, [{ ...sealedBy(OLIVIA, 'hi'), sig: BAD_SIG }]);
    assert.equal(c.conn.logs[TALK].items[0].verified, false);
    assert.equal(c.conn.seals(TALK), false);
  });
  await check('sealed: an edit opens for the message it is of', async () => {
    const c = await connect({ ready: withHer(null) });
    const m = sealedBy(OLIVIA, 'one');
    await load(c, TALK, [m]);
    let ts = CAN;
    const edited = (by, content) => {
      ts += 1;
      return { t: 'edited', channel: TALK, id: m.id, content, meta: '{"enc":1}', edit: { ts, sig: signHex(by, P.editPayload(SERVER.pub, TALK, m.id, ts, '{"enc":1}', content)) } };
    };
    const seal = (author, text) => hers.seal('edit', author.pub, m.id, '', text);
    for (const [frame, want] of [
      [edited(OLIVIA, seal(OLIVIA, 'two')), ['two', 'open', true]],
      [edited(ME, seal(ME, 'not mine')), ['', 'shut', false]],
      [edited(OLIVIA, seal(ME, 'not mine')), ['', 'shut', true]],
      [edited(OLIVIA, m.content), ['', 'shut', true]],
      [edited(OLIVIA, seal(OLIVIA, 'three')), ['three', 'open', true]],
    ]) {
      c.ws.deliver(frame);
      await settle();
      const [x] = c.conn.logs[TALK].items;
      assert.deepEqual([x.content, x.seal, x.verified], want);
    }
  });
  await check('sealed: an ephemeral message that does not open says nothing', async () => {
    const c = await connect({ ready: withHer(null, sealing()) });
    const h = 'ab'.repeat(32);
    const inner = JSON.stringify({ files: [{ n: 'a', s: 3, h, m: 'x' }] });
    const eph = (inside, outer) => {
      const id = newId();
      const ts = Date.now();
      const content = hers.seal('eph', OLIVIA.pub, id, inside, 'psst');
      const meta = JSON.stringify(outer);
      return { t: 'eph', e: { id, channel: TALK, author: OLIVIA.pub, ts, ttl: 60, content, meta, sig: signHex(OLIVIA, P.ephemeralPayload(SERVER.pub, TALK, id, ts, 60, meta, content)), at: ts } };
    };
    const one = { s: 16424, h };
    for (const frame of [eph('', { enc: 1, files: [one] }), eph(inner, { enc: 1 }), eph(inner, { enc: 1, files: [{ s: 3, h }] }), eph(inner, { enc: 1, files: [one, one] }), eph('x', { enc: 1, files: [one] }), eph('', { enc: 9 })]) {
      c.ws.deliver(frame);
      const e = c.conn.ephemeral[TALK].at(-1);
      assert.deepEqual([e.id, e.seal, e.content, e.files.length], [frame.e.id, 'shut', '', 0]);
    }
    const good = eph(inner, { enc: 1, files: [one] });
    c.ws.deliver(good);
    const e = c.conn.ephemeral[TALK].at(-1);
    assert.deepEqual([e.seal, e.content, e.files[0].n], ['open', 'psst', 'a']);
    for (const x of [...c.conn.ephemeral[TALK]]) c.conn.dismissEphemeral(x.id);
  });
  await check('sealed: a statement is made once, and its refusal is nobody’s news', async () => {
    const mine = statement(ME);
    for (const [features, dm_key, says] of [[['dm_enc'], undefined, 1], [['dm_enc'], { ...mine, sig: BAD_SIG }, 1], [['dm_enc'], mine, 0], [[], undefined, 0]]) {
      const ready = withHer(null, { ...sealing([...FEATURES, ...features]), me: { ...member(ME, 'Bob'), dm_key } });
      const c = await connect({ ready });
      c.ws.deliver({ t: 'error', code: 'rate_limited', message: 'x', ref: 'dm_key' });
      c.ws.deliver({ t: 'ready', channels: [], voice: [], ...ready });
      await settle();
      assert.equal(c.conn.notice, null);
      const said = sent(c, 'dm_key');
      assert.equal(said.length, says);
      for (const f of said) assert.equal(f.sig, signHex(ME, P.dmKeyPayload(SERVER.pub, 1, f.ts)));
    }
  });

  // --- what did not get through (the counterpart of native/src/ui/unsent.rs) ------------------------
  const waiting = (c, ch) => (c.conn.logs[ch]?.items ?? []).filter((m) => m.pending || m.failed).map((m) => m.content);
  const texts = (c, ch) => (c.conn.logs[ch]?.items ?? []).map((m) => m.content);
  /** As a server hands on what it was sent. */
  const taken = (f) => ({ seq: ++seq, author: ME.pub, at: f.ts + 5, ...f, t: undefined });

  await check('unsent: a message waits with its text over a lost connection', async () => {
    const c = await connect();
    c.conn.sendMessage(GENERAL, 'did that arrive?');
    c.conn.sendMessage(MODS, 'and this?');
    const first = sent(c, 'send')[0];
    await again(c);
    assert.deepEqual(waiting(c, GENERAL), ['did that arrive?']);
    assert.ok(c.conn.logs[GENERAL].items[0].failed);
    assert.deepEqual(sent(c, 'messages_get').map((f) => [f.channel, f.ids.length]), [[GENERAL, 1], [MODS, 1]]);
    // The history of the channel does not take it away, nor does a look at an older place and back.
    const other = message(OLIVIA, GENERAL, 'hello');
    await load(c, GENERAL, [other]);
    assert.deepEqual(texts(c, GENERAL), ['hello', 'did that arrive?']);
    c.conn.jump(GENERAL, newId());
    c.ws.deliver({ t: 'history', channel: GENERAL, messages: [other], more: false, more_after: true });
    assert.deepEqual(waiting(c, GENERAL), ['did that arrive?']);
    c.conn.present(GENERAL);
    await load(c, GENERAL, [other]);
    // Sent again under an id of its own, and there once then.
    c.conn.retryMessage(GENERAL, first.id);
    const next = sent(c, 'send')[0];
    assert.equal(next.content, first.content);
    assert.notEqual(next.id, first.id);
    c.ws.deliver({ t: 'message', m: taken(next) });
    assert.deepEqual(texts(c, GENERAL), ['hello', 'did that arrive?']);
    assert.deepEqual(waiting(c, GENERAL), []);
    assert.deepEqual(waiting(c, MODS), ['and this?']);
  });

  await check('unsent: one that got through all the same is there once', async () => {
    // Known from the newest page, from being asked for, from a page further back, and from being told late.
    const ways = {
      newest: (c, m) => load(c, MODS, [m]),
      asked: async (c, m) => {
        c.ws.deliver({ t: 'messages', channel: MODS, messages: [m], gone: [] });
        await load(c, MODS, [m]);
      },
      older: async (c, m) => {
        const later = message(OLIVIA, MODS, 'later');
        c.conn.select(MODS);
        c.ws.deliver({ t: 'history', channel: MODS, messages: [later], more: true });
        assert.equal(waiting(c, MODS).length, 1);
        c.conn.loadOlder(MODS);
        c.ws.deliver({ t: 'history', channel: MODS, messages: [m], more: false });
        await settle();
        c.conn.logs[MODS].items = c.conn.logs[MODS].items.filter((x) => x.id !== later.id);
      },
      late: async (c, m) => {
        await load(c, MODS, []);
        c.ws.deliver({ t: 'message', m });
      },
      'late, unopened': async (c, m) => {
        c.ws.deliver({ t: 'message', m });
        assert.deepEqual(waiting(c, MODS), []);
        await load(c, MODS, [m]);
      },
    };
    for (const [way, tell] of Object.entries(ways)) {
      const c = await connect();
      c.conn.sendMessage(MODS, 'once');
      const m = taken(sent(c, 'send')[0]);
      await again(c);
      assert.deepEqual(waiting(c, MODS), ['once'], way);
      await tell(c, m);
      await settle();
      assert.deepEqual(texts(c, MODS), ['once'], way);
      assert.deepEqual(waiting(c, MODS), [], way);
      assert.equal(c.conn.logs[MODS].items[0].verified, true, way);
    }
    // Another's message under its id is not it.
    const c = await connect();
    c.conn.sendMessage(MODS, 'mine');
    const { id } = sent(c, 'send')[0];
    await again(c);
    c.ws.deliver({ t: 'messages', channel: MODS, messages: [message(MALLORY, MODS, 'hers', { id })], gone: [] });
    assert.deepEqual(waiting(c, MODS), ['mine']);
  });

  await check('unsent: one confirmed while an older place is on its way does not wait there', async () => {
    const c = await connect();
    await load(c, GENERAL, []);
    c.conn.sendMessage(GENERAL, 'mine');
    c.conn.sendMessage(GENERAL, 'not yet');
    const [first] = sent(c, 'send');
    c.conn.jump(GENERAL, newId());
    c.ws.deliver({ t: 'message', m: taken(first) });
    c.ws.deliver({ t: 'history', channel: GENERAL, messages: [message(OLIVIA, GENERAL, 'old')], more: false, more_after: true });
    assert.deepEqual(texts(c, GENERAL), ['old', 'not yet']);
  });

  await check('unsent: its conversation stays, and it goes sealed again', async () => {
    clearSealed();
    const c = await connect({ ready: withHer(statement(OLIVIA), able()) });
    c.conn.sendMessage(TALK, 'a secret');
    // The server lists the conversation no more, and says nothing of what she can do.
    const without = { ...withHer(null, able()), dms: [] };
    await again(c, without);
    assert.equal(c.conn.channel(TALK)?.kind, 'dm');
    assert.equal(c.conn.isUnread(c.conn.channel(TALK)), false);
    await load(c, TALK, []);
    const [old] = c.conn.logs[TALK].items;
    assert.deepEqual([old.content, !!old.failed], ['a secret', true]);
    c.conn.retryMessage(TALK, old.id);
    const [again1] = sent(c, 'send');
    assert.ok(D.isSealed(again1.meta) && !JSON.stringify(c.ws.sent).includes('secret'));
    assert.deepEqual(waiting(c, TALK), ['a secret']);
    // It got through, and she has it: a conversation without anything that waits goes as it did.
    c.ws.deliver({ t: 'message', m: taken(again1) });
    assert.deepEqual(waiting(c, TALK), []);
    await again(c, without);
    assert.equal(c.conn.channel(TALK), undefined);
  });

  await check('unsent: what waits has an end, and is nobody else’s', async () => {
    const { UNSENT_MAX } = await vite.ssrLoadModule('/src/lib/server.svelte.ts');
    const c = await connect();
    for (let n = 0; n < UNSENT_MAX; n++) c.conn.sendMessage(n % 2 ? GENERAL : MODS, `${n}`);
    assert.throws(() => c.conn.sendMessage(MODS, 'more'), 'all of them on their way');
    await again(c);
    assert.ok(sent(c, 'messages_get').every((f) => f.ids.length <= 50));
    c.conn.sendMessage(MODS, 'more');
    assert.equal(waiting(c, MODS).length + waiting(c, GENERAL).length, UNSENT_MAX);
    assert.equal(waiting(c, MODS).at(-1), 'more');
    assert.ok(waiting(c, MODS).includes('98') && waiting(c, GENERAL).includes('99'), 'an old one made room');
    // One sent again takes its own place, and nobody else's.
    const all = () => [...waiting(c, MODS), ...waiting(c, GENERAL)].sort();
    const before = all();
    c.conn.retryMessage(GENERAL, c.conn.logs[GENERAL].items.find((m) => m.content === '99').id);
    assert.deepEqual(all(), before);
    // Channels whose logs make room for others keep it.
    const channels = Array.from({ length: 40 }, (_, i) => channel(`${i}`.padStart(24, 'd'), `c${i}`, i));
    await again(c, { channels: [channel(GENERAL, 'general', 0), channel(MODS, 'mods', 1), ...channels] });
    for (const { id } of channels) await load(c, id, []);
    assert.equal(waiting(c, MODS).length + waiting(c, GENERAL).length, UNSENT_MAX);
    // Somebody else goes there now.
    await again(c, { me: member(OLIVIA, 'Olivia', 'admin') });
    assert.deepEqual([waiting(c, MODS), waiting(c, GENERAL)], [[], []]);
  });

  // --- R11-5: an identity this browser cannot read --------------------------------------------------
  await check('R11-5 an unreadable identity is kept aside, not overwritten', async () => {
    store.set('schatter.identity', '{"secret":"not hex at all"');
    const before = store.get('schatter.identity');
    const id = await vite.ssrLoadModule('/src/lib/identity.ts');
    const fresh = id.loadIdentity();
    assert.ok(/^[0-9a-f]{64}$/.test(fresh.pub));
    assert.ok(id.identitySetAside, 'the person is to be told');
    const kept = [...store.entries()].filter(([k]) => k.startsWith('schatter.identity.unreadable.'));
    assert.equal(kept.length, 1);
    assert.equal(kept[0][1], before, 'kept as it was');
    store.delete(kept[0][0]);
  });
} finally {
  await vite.close();
}
if (failures.length) {
  console.error(`hostile: ${failures.length} failed`);
  process.exit(1);
}
console.log('hostile: ok');
// Connections keep clocks of their own (cases); nothing more is to come.
process.exit(0);
