// Self-check for the game host (src/lib/game): `node scripts/game.check.mjs`.
//
// The modules the client ships run here in Node's own engine, as they run
// in a browser's, through the same thread the worker runs. Pool's tables have to
// come out bit for bit as the native client's interpreter (wasmi) computes
// them: the hashes below are what the native host said in its end-to-end
// test after the same two shots.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { ed25519 } from '@noble/curves/ed25519.js';
import { readShapes } from '../src/lib/game/shapes.ts';
import { Checker, hex, seal, sha256 } from '../src/lib/game/seal.ts';
import { GameThread, QUEUE } from '../src/lib/game/thread.ts';
import { INPUT, KEY, RATES } from '../src/lib/game/runtime.ts';
import { GAMES, gameById } from '../src/lib/game/games.ts';
import { invitationIn, invitationMeta, invitationTo, newTableId, playable, readInvitation } from '../src/lib/game/invitation.ts';
import { make, VARIANTS } from '../src/lib/game/sound.ts';

const wasm = new Uint8Array(readFileSync(new URL('../src/lib/game/pool.wasm', import.meta.url)));
const poolHash = await sha256(wasm);

// ---- every game's module is the native client's, byte for byte
const modules = {};
for (const game of GAMES) {
  const bytes = new Uint8Array(readFileSync(new URL(`../src/lib/game/${game.id}.wasm`, import.meta.url)));
  const native = readFileSync(new URL(`../../native/crates/game/modules/${game.id}.wasm`, import.meta.url));
  const named = readFileSync(new URL(`../../native/crates/game/modules/${game.id}.wasm.sha256`, import.meta.url), 'utf8').trim();
  const hash = await sha256(bytes);
  assert.ok(Buffer.from(bytes).equals(native), `run games/${game.id}/build.sh: the web client has another ${game.id}.wasm`);
  assert.equal(hash, named);
  modules[game.id] = { wasm: bytes, hash };
}
assert.equal(modules.pool.hash, poolHash);
const hashes = Object.fromEntries(GAMES.map((g) => [g.id, modules[g.id].hash]));

// ---- shapes are read as hostile
{
  const words = (...w) => new Uint8Array(new Uint32Array(w).buffer);
  const join = (...parts) => {
    const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
    let at = 0;
    for (const p of parts) {
      out.set(p, at);
      at += p.length;
    }
    return out;
  };
  const read = readShapes(join(words(1, 0xff000000, 3, 10, 20, -5 >>> 0, 0xffffffff, 0), words(2, 0x7fffffff, 0x80000000, 5, 5, 1, 0, 0)), 100);
  assert.equal(read.length, 3);
  assert.deepEqual(read[1], { k: 'circle', x: 10, y: 20, r: 0, colour: 0xffffffff, outline: 0 });
  assert.equal(read[2].x, 1 << 14);
  assert.equal(read[2].y, -(1 << 14));
  const text = join(words(6, 1, 2, 12, 7, 2), new TextEncoder().encode('hi\0\0'));
  assert.equal(readShapes(text, 10)[0].text, 'hi');
  for (const [bad, why] of [
    [words(9), /no known kind/],
    [words(3, 1, 2), /cut off/],
    [new Uint8Array([1, 0, 0]), /cut off/],
    [words(5, 0, 65), /points/],
    [words(5, 0, 0xffffffff), /points/],
    [words(6, 0, 0, 0, 0, 513), /characters/],
    [join(words(6, 0, 0, 0, 0, 2), new Uint8Array([0xff, 0xfe, 0, 0])), /UTF-8/],
    [join(words(6, 0, 0, 0, 0, 3), new TextEncoder().encode('abc')), /cut off/],
  ]) {
    assert.throws(() => readShapes(join(words(1, 0), bad), 100), why);
  }
  assert.throws(() => readShapes(words(1, 0, 1, 0, 1, 0), 2), /too many/);
}

// ---- what is sealed opens once, in order, from its seat
const identity = () => {
  const secret = ed25519.utils.randomSecretKey();
  return { secret, pub: hex(ed25519.getPublicKey(secret)) };
};
const signer = (id) => (text) => hex(ed25519.sign(new TextEncoder().encode(text), id.secret));
{
  const context = { server: 'srv', table: 'table000000000001', module: 'ab'.repeat(32) };
  const [a, b, c] = [identity(), identity(), identity()];
  const checker = new Checker(context, [a.pub, b.pub]);
  const m1 = await seal(context, signer(b), 1, new TextEncoder().encode('shot'));
  const m2 = await seal(context, signer(b), 2, new TextEncoder().encode('again'));
  const opened = await checker.open(b.pub, m1);
  assert.equal(opened.seat, 1);
  assert.equal(new TextDecoder().decode(opened.data), 'shot');
  assert.deepEqual(await checker.open(b.pub, m1), { why: 'repeat' });
  assert.equal((await checker.open(b.pub, m2)).seat, 1);
  assert.equal((await checker.open(a.pub, await seal(context, signer(a), 1, new Uint8Array()))).seat, 0);
  // Not from a seat; signed by another; another table; cut short; a gap.
  assert.deepEqual(await checker.open(c.pub, await seal(context, signer(c), 1, new Uint8Array([1]))), { why: 'not-seated' });
  assert.deepEqual(await checker.open(a.pub, await seal(context, signer(b), 2, new Uint8Array([1]))), { why: 'bad-signature' });
  const elsewhere = await seal({ ...context, table: 'table000000000002' }, signer(a), 2, new Uint8Array([1]));
  assert.deepEqual(await checker.open(a.pub, elsewhere), { why: 'bad-signature' });
  assert.deepEqual(await checker.open(a.pub, m1.slice(0, 40)), { why: 'malformed' });
  assert.deepEqual(await checker.open(a.pub, new Uint8Array(5000)), { why: 'malformed' });
  const later = await checker.open(a.pub, await seal(context, signer(a), 9, new Uint8Array([1])));
  assert.equal(later.why, 'gap');
  assert.equal(later.expected, 2n);
}

// ---- invitations hold to what they can be
{
  const id = newTableId();
  const pool = gameById('pool');
  const invitation = invitationTo(pool, 2, id, 'c0ffee', poolHash);
  const meta = invitationMeta(invitation);
  assert.deepEqual(readInvitation(meta), invitation);
  assert.equal(playable(invitation, hashes), pool);
  for (const bad of ['', '{}', '{"game":null}', '{"game":{"v":1}}', '{"reply":"x"}', 'not json']) {
    assert.equal(readInvitation(bad), null, bad);
  }
  const With = (change) => readInvitation(invitationMeta({ ...invitation, ...change }));
  assert.equal(With({ v: 2 }), null);
  assert.equal(With({ name: 'x'.repeat(33) }), null);
  assert.equal(With({ name: 'Po\nol' }), null);
  assert.equal(With({ wasm: 'AB'.repeat(32) }), null);
  assert.equal(With({ table: 'short' }), null);
  assert.equal(With({ channel: '../x' }), null);
  assert.equal(With({ seats: 0 }), null);
  assert.equal(With({ seats: 17 }), null);
  assert.equal(With({ seats: 1.5 }), null);
  // Another version of pool reads, and is not playable here; nor is pool for three, a game
  // this client does not have, or any game before the modules are loaded.
  assert.equal(playable(With({ wasm: '0'.repeat(64) }), hashes), null);
  assert.equal(playable(With({ seats: 3 }), hashes), null);
  assert.equal(playable(With({ name: 'Chess' }), hashes), null);
  assert.equal(playable(invitation, {}), null);
  // Every game is one this client can be invited to, by as many as the game takes and no more.
  for (const game of GAMES) {
    for (const [asked, seats] of [[0, game.seats.min], [game.seats.max, game.seats.max], [99, game.seats.max], [2.9, 2]]) {
      const i = invitationTo(game, asked, id, 'c0ffee', hashes[game.id]);
      assert.equal(i.seats, seats, `${game.id} for ${asked}`);
      assert.equal(playable(readInvitation(invitationMeta(i)), hashes), game);
    }
    // One game's module under another's name is neither.
    const other = GAMES.find((g) => g !== game);
    assert.equal(playable({ ...invitationTo(game, 2, id, 'c0ffee', hashes[other.id]) }, hashes), null);
  }
}

// ---- the sounds are short, quiet enough and not all alike
for (const kind of ['ball', 'cushion', 'pocket', 'cue']) {
  const [a, b] = [make(kind, 0), make(kind, 1)];
  assert.ok(a.length > 0 && a.length <= 48000 * 0.3, kind);
  assert.ok(a.every((s) => Number.isFinite(s) && Math.abs(s) < 0.9), kind);
  assert.ok(Math.abs(a[a.length - 1]) < 0.01, kind);
  assert.notDeepEqual(a, b, kind);
}
assert.equal(VARIANTS, 4);

// ---- games through the thread the worker runs
const fast = { ...RATES, messagesBurst: 1000, messagesPerSecond: 1e6, logsBurst: 1e5, logsPerSecond: 1e6, soundsBurst: 1e5, soundsPerSecond: 1e6 };

/** Clients at one table, the relay played here: what any sends, all get, in one order. */
class Table {
  constructor(seats, clients, module = modules.pool) {
    this.ids = seats;
    this.clock = 0;
    this.wasm = module.wasm;
    this.context = { server: 'srv', table: 'table0000000000000001', module: module.hash };
    this.clients = clients.map((locals) => {
      const client = { locals, events: [], logs: [], finished: null, stopped: null, picture: null, sounds: [] };
      client.thread = new GameThread((m) => client.events.push(m), () => this.clock);
      return client;
    });
  }
  async start() {
    for (const c of this.clients) {
      await c.thread.handle({ t: 'start', wasm: this.wasm, server: 'srv', table: this.context.table, seats: this.ids.map((i) => i.pub), locals: c.locals, rates: fast });
    }
    if (this.wasm === modules.pool.wasm) await this.settle();
  }
  /** So many frames of 16 ms, for a game that is never still. */
  async run(frames) {
    for (let i = 0; i < frames; i++) {
      this.clock += 16;
      for (const c of this.clients) await c.thread.tick();
      await this.pump();
    }
  }
  async input(k, kind, key = 0, x = 0, y = 0) {
    await this.clients[k].thread.handle({ t: 'input', kind, x, y, key });
    await this.pump();
  }
  /** Takes what the threads said; seals and relays what they sent. */
  async pump() {
    let more = true;
    while (more) {
      more = false;
      for (const c of this.clients) {
        const events = c.events.splice(0);
        for (const e of events) {
          if (e.t === 'seal') {
            more = true;
            const sealed = await seal(this.context, signer(this.ids[e.seat]), e.n, e.data);
            for (const to of this.clients) await to.thread.handle({ t: 'arrived', from: this.ids[e.seat].pub, sealed });
          } else if (e.t === 'log') c.logs.push(e.text);
          else if (e.t === 'finished') c.finished = e.text;
          else if (e.t === 'stopped') c.stopped = e.why;
          else if (e.t === 'picture') c.picture = e;
          else if (e.t === 'sound') c.sounds.push(e.sound.kind);
          else if (e.t === 'refused') assert.fail(e.why);
        }
      }
    }
  }
  /** Frames until every table is still and nothing is in flight. */
  async settle() {
    for (let i = 0; i < 100_000; i++) {
      this.clock += 1000;
      for (const c of this.clients) await c.thread.tick();
      await this.pump();
      if (this.clients.every((c) => !c.thread.busy)) return;
    }
    assert.fail('a table that never stands still');
  }
  /** Whose picture says it is their shot. */
  turn() {
    return this.clients.findIndex((c) => c.picture?.yourTurn);
  }
  async shoot(k, keys) {
    for (const key of keys) await this.clients[k].thread.handle({ t: 'input', kind: INPUT.KEY, x: 0, y: 0, key });
    await this.pump();
    await this.settle();
  }
}

const settled = (logs) => logs.filter((l) => l.startsWith('settled '));
const fullPower = [...Array(8).fill(KEY.UP), KEY.SPACE];

// Two at one window, three shots at full power: the native host's tables.
{
  const [a, b] = [identity(), identity()];
  const table = new Table([a, b], [[0, 1]]);
  await table.start();
  assert.equal(table.turn(), 0);
  await table.shoot(0, fullPower);
  await table.shoot(0, fullPower);
  await table.shoot(0, fullPower);
  const logs = settled(table.clients[0].logs);
  assert.deepEqual(logs, [
    'settled 1 eb29050018770c65',
    'settled 1 eb29050018770c65',
    'settled 2 a9f101fb4efe3099',
    'settled 2 a9f101fb4efe3099',
    'settled 3 0483e29aac370c93',
    'settled 3 0483e29aac370c93',
  ]);
  // Heard once: the first game's sounds. The break potted a ball; the same
  // seat's second shot and the other's third went into the corner, the
  // third straight from the head spot.
  const sounds = table.clients[0].sounds;
  assert.equal(sounds.filter((s) => s === 'cue').length, 3);
  assert.deepEqual(sounds.slice(-2), ['cue', 'pocket']);
}

// Two clients at a table play whole games, and agree on every table and the end.
const lengths = [];
for (const first of [11, 3, 7, 21, 42, 5]) {
  const [a, b] = [identity(), identity()];
  const table = new Table([a, b], [[0], [1]]);
  await table.start();
  let seed = first;
  const rng = () => ((seed = (seed * 1103515245 + 12345) >>> 0) >>> 16);
  let shots = 0;
  while (!table.clients.every((c) => c.finished)) {
    const k = table.turn();
    assert.ok(k >= 0, 'nobody to shoot and no end');
    const x = 3 * (40 + (rng() % 1120));
    const y = 3 * (40 + (rng() % 560));
    await table.clients[k].thread.handle({ t: 'input', kind: INPUT.MOVE, x, y, key: 0 });
    await table.shoot(k, [...Array(rng() % 9).fill(KEY.UP), KEY.SPACE]);
    shots += 1;
    assert.ok(shots < 300, 'a game that does not end');
  }
  const [x, y] = table.clients;
  assert.deepEqual(settled(x.logs), settled(y.logs));
  assert.equal(settled(x.logs).length, shots);
  assert.equal(x.finished, y.finished);
  assert.match(x.finished, /wins|draw/);
  assert.equal(x.stopped, null);
  lengths.push(shots);
}
console.log(`game: shots per game ${lengths.join(', ')}`);
assert.ok(Math.max(...lengths) >= 10, 'every game ended at once');

// The page asks for a frame each time the screen is drawn: the table then
// goes by the page's clock, a millisecond of table for one of the screen, a
// picture for every frame, and the thread does not tick on its own meanwhile.
{
  const [a, b] = [identity(), identity()];
  const table = new Table([a, b], [[0, 1]]);
  await table.start();
  const client = table.clients[0];
  for (const key of fullPower) await client.thread.handle({ t: 'input', kind: INPUT.KEY, x: 0, y: 0, key });
  await table.pump();
  let [frames, pictures, atRest] = [0, 0, 0];
  // A screen of 60 frames a second, its clock not the thread's.
  for (; frames < 600 && !atRest; frames++) {
    table.clock += 1000 / 60;
    await client.thread.handle({ t: 'frame', now: 123456 + (frames * 1000) / 60 });
    pictures += client.events.filter((e) => e.t === 'picture').length;
    await client.thread.tick();
    assert.equal(client.events.filter((e) => e.t === 'picture').length <= 1, true, 'the thread ticked while the page asked');
    await table.pump();
    if (settled(client.logs).length === 2) atRest = frames;
  }
  // The full break takes 5.74 s of table: as many frames of the screen, and a picture for each.
  assert.ok(Math.abs((atRest * 1000) / 60 - 5744) < 40, `the break took ${atRest} frames`);
  assert.ok(pictures >= atRest - 1, `${pictures} pictures in ${atRest} frames`);
  // Once the page stops asking (it is hidden), the thread's own ticks go on.
  await table.shoot(0, fullPower);
  assert.equal(settled(client.logs).length, 4);
}

// A message that skips a number stops the game, and says why.
{
  const [a, b] = [identity(), identity()];
  const table = new Table([a, b], [[0]]);
  await table.start();
  const later = await seal(table.context, signer(b), 5, new Uint8Array([2]));
  await table.clients[0].thread.handle({ t: 'arrived', from: b.pub, sealed: later });
  await table.pump();
  assert.match(table.clients[0].stopped, /lost \(1 expected, 5 came\)/);
}

// fix-10 (R14-3): what waits for the thread has an end, as at the native host: a server that sends
// table data as fast as the socket goes does not grow the worker's queue without one.
{
  const [a, b] = [identity(), identity()];
  const table = new Table([a, b], [[0]]);
  await table.start();
  const thread = table.clients[0].thread;
  const junk = await seal(table.context, signer(b), 1, new Uint8Array([2]));
  const flood = [];
  for (let i = 0; i < 5000; i++) flood.push(thread.handle({ t: 'arrived', from: b.pub, sealed: junk }));
  assert.ok(thread.queued <= QUEUE, `${thread.queued} waiting`);
  assert.ok(thread.queued > 0);
  await Promise.all(flood);
  assert.equal(thread.queued, 0, 'and all of it was taken or dropped');
}

// ---- Schrottdrift: for as many as sit down, and whoever watches computes the same arena
{
  const ids = [identity(), identity(), identity()];
  const table = new Table(ids, [[0], [1], [2], []], modules.schrottdrift);
  await table.start();
  await table.run(2);
  assert.deepEqual(table.clients[0].picture.view, [3840, 2160]);
  // The lobby waits for every seat; nobody who watches is waited for.
  assert.deepEqual(table.clients.map((c) => c.picture.yourTurn), [true, true, true, false]);
  // A language the game has is taken; one it has not, and a kind of input it does not know, change nothing.
  for (const [kind, key] of [[INPUT.LANGUAGE, 1], [INPUT.LANGUAGE, 99], [9, 3], [INPUT.KEY_UP, 97]]) await table.input(0, kind, key);
  for (const k of [0, 1, 2]) await table.input(k, INPUT.KEY, KEY.SPACE);
  await table.run(4);
  // The match: one of the three is to move. They walk, end their turns, and all four agree.
  for (let turn = 1; turn <= 4; turn++) {
    const waited = table.clients.map((c) => c.picture.yourTurn);
    assert.equal(waited.filter(Boolean).length, 1, `turn ${turn}: ${waited}`);
    const k = waited.indexOf(true);
    await table.input(k, INPUT.KEY, 100);
    await table.run(30);
    await table.input(k, INPUT.KEY_UP, 100);
    await table.run(40);
    await table.input(k, INPUT.KEY, 112);
    await table.run(40);
    const said = table.clients.map((c) => settled(c.logs).at(-1));
    assert.match(said[0], new RegExp(`^settled ${turn} [0-9a-f]{16}$`));
    assert.equal(new Set(said).size, 1, `turn ${turn}: ${said}`);
  }
  // A first shot: it flies, bursts, and the arena comes to rest alike everywhere.
  const k = table.clients.findIndex((c) => c.picture.yourTurn);
  await table.input(k, INPUT.DOWN, 0, 1900, 400);
  await table.input(k, INPUT.UP, 0, 1900, 400);
  await table.input(k, INPUT.KEY, KEY.SPACE);
  await table.run(700);
  const said = table.clients.map((c) => settled(c.logs).at(-1));
  assert.match(said[0], /^settled 5 /);
  assert.equal(new Set(said).size, 1);
  assert.ok(table.clients[0].sounds.includes('cue') && table.clients[0].sounds.includes('cushion'), 'a shot that is not heard');
  assert.ok(table.clients.every((c) => c.stopped === null && c.finished === null));
}

// Four at one window: each seat's lobby in turn, then the match.
{
  const ids = [identity(), identity(), identity(), identity()];
  const table = new Table(ids, [[0, 1, 2, 3]], modules.schrottdrift);
  await table.start();
  const client = table.clients[0];
  for (let seat = 0; seat < 4; seat++) {
    await table.run(2);
    assert.deepEqual([client.picture.seat, client.picture.yourTurn], [seat, true]);
    await table.input(0, INPUT.KEY, KEY.SPACE);
  }
  await table.run(4);
  assert.equal(client.picture.yourTurn, true);
  const first = client.picture.seat;
  await table.input(0, INPUT.KEY, 112);
  await table.run(40);
  assert.equal(settled(client.logs).length, 4, 'every seat said the turn');
  assert.equal(new Set(settled(client.logs)).size, 1);
  assert.notEqual(client.picture.seat, first);
  // Sixteen seats is more than the game takes: it says so and ends, and nothing else does.
  const many = Array.from({ length: 16 }, identity);
  const crowd = new Table(many, [[0]], modules.schrottdrift);
  await crowd.start();
  await crowd.run(3);
  assert.match(crowd.clients[0].finished, /two to eight/);
}

// fix-12: games. An invitation is offered only in the channel it is for (R14-6).
{
  const invitation = invitationTo(gameById('pool'), 2, newTableId(), 'c0ffee', poolHash);
  const meta = invitationMeta(invitation);
  assert.deepEqual(invitationIn(meta, 'c0ffee'), invitation);
  assert.equal(invitationIn(meta, 'beef'), null);
  assert.equal(invitationIn(meta, ''), null);
  assert.equal(invitationIn(undefined, 'c0ffee'), null);
}

// fix-12: games. What the imports do is counted in the native host's fuel
// (R14-2), and memory is held to 256 pages before a module runs, so that
// `memory.grow` answers here what it answers there (R14-4).
{
  const { ENDS, GameInstance, compile } = await import('../src/lib/game/runtime.ts');
  const uleb = (n) => {
    const out = [];
    do {
      let b = n % 128;
      n = Math.floor(n / 128);
      if (n > 0) b |= 0x80;
      out.push(b);
    } while (n > 0);
    return out;
  };
  const sleb = (n) => {
    const out = [];
    for (;;) {
      const b = n & 0x7f;
      n >>= 7;
      if ((n === 0 && (b & 0x40) === 0) || (n === -1 && (b & 0x40) !== 0)) return [...out, b];
      out.push(b | 0x80);
    }
  };
  const vec = (items) => [...uleb(items.length), ...items.flat()];
  const name = (s) => vec([...new TextEncoder().encode(s)].map((b) => [b]));
  const section = (id, body) => [id, ...uleb(body.length), ...body];
  const I32 = 0x7f;
  const body = (code, locals = []) => {
    const b = [...vec(locals), ...code, 0x0b];
    return [...uleb(b.length), ...b];
  };
  /** A game in bytes: imports log, random, send; `memory` is its limits; `frame` the body of game_frame. */
  const game = ({ memory = [0x00, 2], frame = [0x41, 0x00], locals = [] }) =>
    new Uint8Array([
      ...[0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00],
      ...section(1, vec([
        [0x60, 0, 1, I32],
        [0x60, 2, I32, I32, 0],
        [0x60, 4, I32, I32, I32, I32, 0],
        [0x60, 1, 0x7e, 1, I32],
        [0x60, 2, I32, I32, 1, I32],
      ])),
      ...section(2, vec([
        [...name('schatter'), ...name('log'), 0, 1],
        [...name('schatter'), ...name('random'), 0, 1],
        [...name('schatter'), ...name('send'), 0, 4],
      ])),
      ...section(3, vec([[0], [0], [1], [0], [1], [2], [3]])),
      ...section(5, vec([memory])),
      ...section(7, vec([
        [...name('memory'), 2, 0],
        ...['game_abi', 'game_view', 'game_start', 'game_inbox', 'game_message', 'game_input', 'game_frame'].map((n, i) => [...name(n), 0, 3 + i]),
      ])),
      ...section(10, vec([
        body([0x41, 0x01]),
        body([0x41, ...sleb((256 << 16) | 256)]),
        body([]),
        body([0x41, 0x00]),
        body([]),
        body([]),
        body(frame, locals),
      ])),
    ]);
  const start = async (wasm) => GameInstance.start(await compile(wasm), 2, 0);
  assert.ok(!(await start(game({}))).dead, 'the test module runs');

  // An import called again and again: stopped once its work is more than a call's fuel.
  const calls = 100_000;
  const looping = (call) =>
    game({
      locals: [[1, I32]],
      frame: [0x03, 0x40, ...call, 0x20, 0x01, 0x41, 0x01, 0x6a, 0x22, 0x01, 0x41, ...sleb(calls), 0x49, 0x0d, 0x00, 0x0b, 0x41, 0x00],
    });
  for (const [what, call] of [
    ['random', [0x41, 0x00, 0x41, ...sleb(256), 0x10, 0x01]],
    ['log', [0x41, 0x00, 0x41, ...sleb(256), 0x10, 0x00]],
    ['send', [0x41, 0x00, 0x41, ...sleb(4096), 0x10, 0x02, 0x1a]],
  ]) {
    const g = await start(looping(call));
    g.frame(0);
    assert.match(g.dead ?? `${what}: not stopped after ${calls} calls`, /worked too long/, what);
  }
  // And stopped inside the call, at the import that goes past: the system is asked no more.
  const asked = crypto.getRandomValues;
  let times = 0;
  crypto.getRandomValues = (a) => {
    times++;
    return asked.call(crypto, a);
  };
  try {
    const g = await start(looping([0x41, 0x00, 0x41, ...sleb(256), 0x10, 0x01]));
    g.frame(0);
  } finally {
    crypto.getRandomValues = asked;
  }
  assert.equal(times, Math.floor(ENDS.FUEL / (ENDS.RANDOM_CALL + ENDS.IMPORT + 256 * ENDS.IMPORT_BYTE)));
  // A few are nothing: what pool and Schrottdrift do is far below it (they play above).
  assert.ok(ENDS.RANDOM_CALL + ENDS.IMPORT + 256 * ENDS.IMPORT_BYTE < ENDS.FUEL / 1000);

  // Memory: what the native host's limits answer.
  const grow = (pages) => [0x41, ...sleb(pages), 0x40, 0x00];
  for (const memory of [
    [0x00, 2],
    [0x01, 2, ...uleb(2048)],
    [0x01, 2, ...uleb(256)],
  ]) {
    // Up to 256 pages it grows; one more is refused, and the game goes on.
    const g = await start(game({ memory, frame: [...grow(254), 0x1a, ...grow(1)] }));
    const out = g.frame(0);
    assert.equal(g.dead, null, String(memory));
    assert.equal(out.flags, -1, String(memory));
    const all = await start(game({ memory, frame: grow(4000) }));
    assert.equal(all.frame(0).flags, -1);
    assert.equal(all.dead, null);
    assert.ok(all.view);
  }
  // A smaller maximum is the module's own, and kept.
  const small = await start(game({ memory: [0x01, 2, 3], frame: grow(2) }));
  assert.equal(small.frame(0).flags, -1);
  // Too much to start with, or memory of another kind, is not run at all.
  for (const [memory, why] of [
    [[0x00, ...uleb(257)], /more memory/],
    [[0x01, ...uleb(257), ...uleb(300)], /more memory/],
    [[0x03, 1, 2], /cannot be run/],
  ]) {
    await assert.rejects(compile(game({ memory })), why);
  }
}

console.log('game: ok');
