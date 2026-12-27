// Self-check for when a call is joined again by itself (src/lib/lifeline.ts):
// `node scripts/lifeline.check.mjs`. The core's test of the same says the same.
import assert from 'node:assert/strict';
import { AWAY_MS, LIFE_EVERY_MS, Lifeline, OwnCalls } from '../src/lib/lifeline.ts';

const SECOND = 1000;
const DAY = 24 * 60 * 60 * SECOND;
assert.equal(AWAY_MS, 120 * SECOND);
assert.ok(LIFE_EVERY_MS <= 10 * SECOND);

// A short break is come back from, a long one is not.
let life = new Lifeline(DAY);
for (let s = 0; s < 3600; s++) life.tick(DAY + s * SECOND, true);
const lost = DAY + 3599 * SECOND;
life.tick(lost + SECOND, false);
assert.equal(life.gone(lost + 120 * SECOND), false);
assert.equal(life.gone(lost + 121 * SECOND), true);

// A machine that slept is not fooled by a connection that has not noticed.
life = new Lifeline(DAY);
life.tick(DAY + SECOND, true);
const woke = 2 * DAY;
assert.equal(life.gone(woke), true);
for (let s = 0; s < 90; s++) life.tick(woke + s * SECOND, true);
life.tick(woke + 90 * SECOND, false);
assert.equal(life.gone(woke + 91 * SECOND), true);

// A nap is a short break; after one nearly as long as a call may be away, what looks up does not
// begin the two minutes anew.
life = new Lifeline(DAY);
life.tick(DAY + 70 * SECOND, true);
life.tick(DAY + 71 * SECOND, false);
assert.equal(life.gone(DAY + 190 * SECOND), false);
assert.equal(life.gone(DAY + 191 * SECOND), true);
life = new Lifeline(DAY);
life.tick(DAY + 110 * SECOND, true);
assert.equal(life.gone(DAY + 120 * SECOND), false);
assert.equal(life.gone(DAY + 121 * SECOND), true);

// A clock that is set does not end a call that goes on.
life = new Lifeline(DAY);
for (let s = 0; s <= 122; s++) life.tick(2 * DAY + s * SECOND, true);
assert.equal(life.gone(2 * DAY + 123 * SECOND), false);
life.tick(DAY, true);
assert.equal(life.gone(DAY + SECOND), false);
life.tick(DAY + SECOND, false);
assert.equal(life.gone(DAY + 122 * SECOND), true);

// Whose call it is that the server still holds.
const held = (call, channel = null, named = true) => ({ named, call, channel });
let own = new OwnCalls();
for (const [name, channel] of [['a', 'w'], ['b', 'u']]) {
  own.byHand();
  own.sent(name, channel);
  own.taken();
}
own.byHand();
// Asked for by hand, and nothing sent yet: taken over from anywhere.
for (const there of [held('phone', 'u'), held(null, 'w'), held(null, 'w', false)]) assert.equal(own.elsewhere(there), false);
own.sent('c', 'v');
const cases = [
  [held(null), false],
  // Its own, also from before the last join by hand: the server need not have heard of the leaving.
  [held('c', 'v'), false],
  [held('b', 'u'), false],
  [held('a', 'w'), false],
  [held('phone', 'v'), true],
  // In a channel we no longer see; named as we never would; not named at all.
  [held('phone'), true],
  [held('', 'v'), true],
  [held(null, 'v'), true],
  // Without names the channels tell: this one, and the one left for it, but not those before.
  [held(null, null, false), false],
  [held(null, 'v', false), false],
  [held(null, 'u', false), false],
  [held(null, 'w', false), true],
];
for (const [there, elsewhere] of cases) assert.equal(own.elsewhere(there), elsewhere, JSON.stringify(there));
own.taken();
assert.equal(own.elsewhere(held(null, 'u', false)), true, 'the server took the new call: the old one is not there');
// Of this stay is what was joined since the last press, made anew or not.
own.sent('d', 'v');
assert.deepEqual(['a', 'b', 'c', 'd', ''].map((n) => own.ofThisStay(n)), [false, false, true, true, false]);
own.byHand();
assert.equal(own.ofThisStay('d'), false);
for (let n = 0; n < 100; n++) own.sent(`${n}`, 'v');
assert.equal(own.ofThisStay('0') || own.elsewhere(held('99')), false);
assert.equal(own.elsewhere(held('0')), true, 'without end');

console.log('lifeline: ok');
