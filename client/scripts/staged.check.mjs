// Self-check for src/lib/staged.ts: `node scripts/staged.check.mjs`.
import assert from 'node:assert/strict';
import { STAGED_CHANNELS, Staged } from '../src/lib/staged.ts';

const A = 'https://a.example';
const B = 'https://b.example';
const file = () => ({ stop: new AbortController() });
const stopped = (f) => f.stop.signal.aborted;

// Each channel has its own, and nothing is stopped by looking at another.
const s = new Staged();
const one = file();
const two = file();
const other = file();
assert.ok(s.add(A, 'general', one));
assert.ok(s.add(A, 'general', two));
assert.ok(s.add(A, 'random', other));
assert.deepEqual(s.of(A, 'general'), [one, two]);
assert.deepEqual(s.of(A, 'random'), [other]);
assert.deepEqual(s.of(B, 'general'), [], 'the same channel id on another server is another channel');
assert.ok(![one, two, other].some(stopped));

// A list is replaced, not changed: what the page holds stays as it was.
const held = s.of(A, 'general');
s.remove(A, 'general', one);
assert.ok(stopped(one), 'one removed stops uploading');
assert.deepEqual(held, [one, two]);
assert.deepEqual(s.of(A, 'general'), [two]);
// Removing what is not there, or is in another channel, does nothing.
s.remove(A, 'general', other);
assert.ok(!stopped(other));
assert.deepEqual(s.of(A, 'random'), [other]);

// Sent or given up: the channel's list goes, and only that one.
s.clear(A, 'general');
assert.ok(stopped(two));
assert.deepEqual(s.of(A, 'general'), []);
assert.deepEqual(s.of(A, 'random'), [other]);

// An end: files wait in so many channels at most; more go where some wait already.
const full = new Staged();
const kept = [];
for (let i = 0; i < STAGED_CHANNELS; i++) {
  const f = file();
  kept.push(f);
  assert.ok(full.add(i % 2 ? A : B, `c${i}`, f));
}
assert.ok(!full.room(A, 'one more'));
assert.ok(!full.add(A, 'one more', file()), 'no room in another channel');
assert.deepEqual(full.of(A, 'one more'), []);
assert.ok(full.room(B, 'c0'));
assert.ok(full.add(B, 'c0', file()), 'room where files wait already');
assert.equal(full.of(B, 'c0').length, 2);
// An emptied channel gives its place back.
full.remove(B, 'c2', kept[2]);
assert.ok(full.add(A, 'one more', file()));

// A server gone takes its own along, and leaves the others' alone.
const forgetting = new Staged();
const a1 = file();
const a2 = file();
const b1 = file();
const longer = file();
forgetting.add(A, 'x', a1);
forgetting.add(A, 'y', a2);
forgetting.add(B, 'x', b1);
// Not a server whose address only starts the same.
forgetting.add(`${A}:8443`, 'x', longer);
forgetting.forget(A);
assert.ok(stopped(a1) && stopped(a2));
assert.deepEqual(forgetting.of(A, 'x'), []);
assert.deepEqual(forgetting.of(A, 'y'), []);
assert.deepEqual(forgetting.of(B, 'x'), [b1]);
assert.deepEqual(forgetting.of(`${A}:8443`, 'x'), [longer]);
assert.ok(!stopped(b1) && !stopped(longer));

// The map it is given is the one it keeps (the page watches it).
const map = new Map();
const watched = new Staged(map);
watched.add(A, 'x', file());
assert.equal(map.size, 1);
watched.clear(A, 'x');
assert.equal(map.size, 0, 'an empty list is not kept');

console.log('staged: ok');
