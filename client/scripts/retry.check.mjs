// Self-check for trying a server again (src/lib/retry.ts) and for how a connection that cannot
// reach its server behaves (src/lib/server.svelte.ts): `node scripts/retry.check.mjs`.
//
// The connection is the real one, loaded through Vite as the page loads it, against a WebSocket
// that never gets through and with clocks that run only when told to.
import assert from 'node:assert/strict';
import { CONNECT_TIMEOUT_MS, RETRY_FIRST_MS, RETRY_LIMIT, RETRY_MOST_MS, RETRY_SLOW_MS, nextRetry, slowRetry } from '../src/lib/retry.ts';

// --- the waits ---------------------------------------------------------------

const mid = () => 0.5;
// They grow, up to a limit, and end.
const waits = [];
for (let n = 1; nextRetry(n, mid) !== null; n++) waits.push(nextRetry(n, mid));
assert.equal(waits.length, RETRY_LIMIT - 1, 'tried again until the limit');
assert.equal(waits[0], RETRY_FIRST_MS);
for (let i = 1; i < waits.length; i++) assert.ok(waits[i] >= waits[i - 1], `wait ${i} does not shrink`);
assert.ok(waits[2] > waits[1] && waits[1] > waits[0], 'the first waits double');
assert.equal(Math.max(...waits), RETRY_MOST_MS);
assert.equal(nextRetry(RETRY_LIMIT, mid), null, 'given up at the limit');
assert.equal(nextRetry(RETRY_LIMIT + 100, mid), null);
// A quarter more or less at random, never outside.
for (let n = 1; n < RETRY_LIMIT; n++) {
  const base = nextRetry(n, mid);
  assert.equal(nextRetry(n, () => 0), Math.round(base * 0.75));
  assert.equal(nextRetry(n, () => 1), Math.round(base * 1.25));
  for (const odd of [-5, 7, NaN]) {
    const d = nextRetry(n, () => odd);
    assert.ok(Number.isFinite(d) && d >= base * 0.75 - 1 && d <= base * 1.25 + 1, `random ${odd}`);
  }
}
// Whatever count it is given, a number or the end; never a wait of nothing or forever.
for (const odd of [0, -3, 0.5, Infinity, NaN]) {
  const d = nextRetry(odd, mid);
  assert.ok(d === null || (d >= RETRY_FIRST_MS * 0.75 && d <= RETRY_MOST_MS * 1.25), `count ${odd}`);
}
assert.equal(nextRetry(Infinity, mid), null);
assert.equal(nextRetry(NaN, mid), null);
// Given up on coming back soon: minutes apart, never at the same moment for everyone.
assert.equal(slowRetry(mid), RETRY_SLOW_MS);
assert.equal(slowRetry(() => 0), RETRY_SLOW_MS * 0.75);
assert.equal(slowRetry(() => 1), RETRY_SLOW_MS * 1.25);
for (const odd of [-5, 7, NaN]) assert.ok(slowRetry(() => odd) >= RETRY_SLOW_MS * 0.75 && slowRetry(() => odd) <= RETRY_SLOW_MS * 1.25);
assert.ok(RETRY_SLOW_MS * 0.75 > RETRY_MOST_MS * 1.25, 'slower than any quick attempt');

// --- a connection to a server out of reach ------------------------------------

// Clocks that move only when told to; put in place once Vite is up, which keeps real ones.
let now = 0;
let timers = [];
const realTimeout = globalThis.setTimeout;
const realClear = globalThis.clearTimeout;
function fakeClocks() {
  globalThis.setTimeout = (fn, ms = 0) => {
    const id = { unref() { return id; }, ref() { return id; }, hasRef: () => false };
    timers.push({ id, at: now + Math.max(0, ms), fn });
    return id;
  };
  globalThis.clearTimeout = (id) => {
    timers = timers.filter((x) => x.id !== id);
  };
}
/** Runs every timer due within `ms`, in order. */
function advance(ms) {
  const end = now + ms;
  for (;;) {
    timers.sort((a, b) => a.at - b.at);
    const due = timers[0];
    if (!due || due.at > end) break;
    timers.shift();
    now = due.at;
    due.fn();
  }
  now = end;
}
/** The time until the next timer, or null if none is left. */
const pending = () => (timers.length ? Math.min(...timers.map((x) => x.at)) - now : null);

// Sockets that never get through: each attempt is either refused (closed) or left hanging.
const sockets = [];
let refuse = true;
class FakeSocket {
  static OPEN = 1;
  readyState = 0;
  constructor(url) {
    this.url = url;
    sockets.push(this);
    if (refuse) Promise.resolve().then(() => this.onclose?.());
  }
  send() {}
  close() {
    this.closed = true;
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
const settle = () => new Promise((r) => queueMicrotask(r)).then(() => new Promise((r) => queueMicrotask(r)));

const { createServer } = await import('vite');
const vite = await createServer({ configFile: false, logLevel: 'silent', server: { middlewareMode: true, hmr: false, ws: false }, appType: 'custom', plugins: [(await import('@sveltejs/vite-plugin-svelte')).svelte()] });
try {
  const { ServerConn } = await vite.ssrLoadModule('/src/lib/server.svelte.ts');
  fakeClocks();
  let disconnected = 0;
  const hooks = new Proxy({}, { get: (_, k) => (k === 'onDisconnected' ? () => disconnected++ : () => undefined) });

  // Refused every time: it waits longer each time, says so, and at the limit that it cannot be reached.
  const conn = new ServerConn('https://wrong.example', hooks);
  conn.connect();
  let gaps = [];
  for (let i = 0; i < RETRY_LIMIT; i++) {
    await settle();
    if (conn.status !== 'offline') break;
    gaps.push(pending());
    advance(pending());
  }
  await settle();
  assert.equal(sockets.length, RETRY_LIMIT, 'one socket per attempt, no more');
  assert.equal(gaps.length, RETRY_LIMIT - 1);
  for (const [i, g] of gaps.entries()) assert.ok(g >= nextRetry(i + 1, () => 0) && g <= nextRetry(i + 1, () => 1), `gap ${i}: ${g}`);
  assert.ok(gaps.at(-1) > gaps[0] * 4, 'it backs off');
  assert.equal(conn.status, 'error');
  assert.equal(conn.errorCode, 'unreachable');
  assert.ok(conn.error, 'a reason for the person');
  assert.equal(disconnected, 1, 'told once that it gave up');

  // From then on it is tried every few minutes, one attempt each time, for as long as it takes.
  for (let i = 1; i <= 3; i++) {
    const slow = pending();
    assert.ok(slow >= slowRetry(() => 0) && slow <= slowRetry(() => 1), `slow gap ${i}: ${slow}`);
    advance(slow - 1);
    await settle();
    assert.equal(sockets.length, RETRY_LIMIT + i - 1, 'not before its time');
    advance(1);
    assert.equal(sockets.length, RETRY_LIMIT + i, 'one more attempt');
    await settle();
    assert.equal(conn.status, 'error');
    assert.equal(conn.errorCode, 'unreachable');
    assert.ok(conn.error);
  }

  // Whoever comes back to the window has it tried at once; not again and again.
  const realNow = Date.now;
  const seen = sockets.length;
  Date.now = () => realNow() + RETRY_MOST_MS - 1000;
  conn.lookAgain();
  assert.equal(sockets.length, seen, 'the last attempt was only just made');
  Date.now = () => realNow() + RETRY_MOST_MS + 1000;
  conn.lookAgain();
  conn.lookAgain();
  assert.equal(sockets.length, seen + 1, 'one attempt for one look');
  await settle();
  conn.lookAgain();
  assert.equal(sockets.length, seen + 1);
  assert.equal(conn.status, 'error');
  Date.now = realNow;
  // A server that refused us is not tried by looking.
  conn.fatal('kicked', 'Be nice next time.');
  assert.equal(pending(), null);
  Date.now = () => realNow() + 60 * 60_000;
  conn.lookAgain();
  Date.now = realNow;
  assert.equal(sockets.length, seen + 1);
  sockets.length = RETRY_LIMIT;

  // Asked to, it tries again from the start.
  conn.reconnect();
  await settle();
  assert.equal(sockets.length, RETRY_LIMIT + 1);
  assert.equal(conn.status, 'offline');
  assert.equal(conn.failures, 1);
  assert.equal(conn.error, null);

  // Removed while it waits for the next attempt: no attempt is made.
  conn.dispose();
  assert.equal(pending(), null, 'removing it ends the wait');
  advance(10 * 60 * 1000);
  await settle();
  assert.equal(sockets.length, RETRY_LIMIT + 1, 'no attempt after it was removed');
  conn.connect();
  assert.equal(sockets.length, RETRY_LIMIT + 1, 'and none when asked');

  // A host that swallows the connection: each attempt ends after a while and counts as failed.
  refuse = false;
  sockets.length = 0;
  const hang = new ServerConn('https://blackhole.example', hooks);
  hang.connect();
  assert.equal(hang.status, 'connecting');
  assert.equal(pending(), CONNECT_TIMEOUT_MS);
  advance(CONNECT_TIMEOUT_MS);
  assert.equal(hang.status, 'offline', 'a hanging attempt ends');
  assert.ok(sockets[0].closed, 'and its socket is closed');
  for (let i = 0; i < 2 * RETRY_LIMIT && hang.status !== 'error'; i++) advance(pending());
  assert.equal(hang.status, 'error');
  assert.equal(hang.errorCode, 'unreachable');
  assert.equal(sockets.length, RETRY_LIMIT);
  assert.ok(pending() >= slowRetry(() => 0), 'and now and then from then on');
  // Its clock of cases would otherwise keep this script from ending.
  hang.dispose();

  // Removed in the middle of an attempt: the socket closes and nothing is tried after.
  sockets.length = 0;
  const mid2 = new ServerConn('https://slow.example', hooks);
  mid2.connect();
  mid2.dispose();
  assert.ok(sockets[0].closed);
  assert.equal(pending(), null, 'no timer left behind');
  assert.equal(mid2.status, 'offline');
  advance(10 * 60 * 1000);
  assert.equal(sockets.length, 1);
} finally {
  globalThis.setTimeout = realTimeout;
  globalThis.clearTimeout = realClear;
  await vite.close();
}
console.log('retry: ok');
