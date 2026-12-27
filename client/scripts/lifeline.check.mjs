// Self-check for when a call is joined again by itself (src/lib/lifeline.ts):
// `node scripts/lifeline.check.mjs`. The core's test of the same says the same.
import assert from 'node:assert/strict';
import { AWAY_MS, LIFE_EVERY_MS, Lifeline } from '../src/lib/lifeline.ts';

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

console.log('lifeline: ok');
