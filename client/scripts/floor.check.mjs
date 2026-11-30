// Self-check for how small a share for games may get (src/lib/floor.ts):
// `node scripts/floor.check.mjs`.
import assert from 'node:assert/strict';
import {
  FLOOR_GOOD_MS,
  FLOOR_HOLD_MOST_MS,
  FLOOR_HOLD_MS,
  FLOOR_SCALE,
  floorHold,
  nextFloor,
  noFloor,
} from '../src/lib/floor.ts';

const ceiling = 12_000_000;
const reading = (sent, estimate = 1_000_000, asked = 1080) => ({ asked, sent, estimate, ceiling });

// --- falling below ---------------------------------------------------------------

// Whole, and the browser's first step down (two thirds): not held.
let floor = noFloor();
for (const sent of [1080, 720, 1081, 5000]) assert.equal(nextFloor(floor, reading(sent), 0), floor, `${sent} of 1080`);
// The step after that (a half) and everything below: held.
for (const sent of [540, 360, 270, 180, 1]) {
  const held = nextFloor(floor, reading(sent), 1000);
  assert.deepEqual(held, { held: true, since: 1000, holds: 1, goodSince: null }, `${sent} of 1080`);
}
// It goes by what is captured, whatever size that is.
assert.equal(nextFloor(floor, reading(480, 1e6, 720), 0).held, false);
assert.equal(nextFloor(floor, reading(360, 1e6, 720), 0).held, true);
// What a held share sends is not below the floor: letting go and holding do not chase each other.
assert.equal(nextFloor(floor, reading(Math.floor(1080 / FLOOR_SCALE)), 0).held, false);

// --- being let go ------------------------------------------------------------------

floor = nextFloor(noFloor(), reading(360), 0);
// A connection that carries little keeps it held, however long.
for (const at of [1000, FLOOR_HOLD_MS, FLOOR_HOLD_MS * 100]) assert.equal(nextFloor(floor, reading(720, 2_000_000), at).held, true);
// One that carries enough has to do so for a while, and not before the hold is over.
const good = reading(720, ceiling);
let at = 0;
for (; at < FLOOR_HOLD_MS; at += 2000) {
  floor = nextFloor(floor, good, at);
  assert.equal(floor.held, true, `held at ${at}`);
}
floor = nextFloor(floor, good, at);
assert.equal(floor.held, false, 'let go when the hold is over');
assert.equal(floor.holds, 1, 'how often it was held is kept');

// A dip starts the count again.
floor = nextFloor(noFloor(), reading(360), 0);
floor = nextFloor(floor, good, FLOOR_HOLD_MS);
assert.equal(floor.goodSince, FLOOR_HOLD_MS);
floor = nextFloor(floor, reading(720, 1_000_000), FLOOR_HOLD_MS + 2000);
assert.equal(floor.goodSince, null);
floor = nextFloor(floor, good, FLOOR_HOLD_MS + 4000);
assert.equal(nextFloor(floor, good, FLOOR_HOLD_MS + 4000 + FLOOR_GOOD_MS - 1).held, true);
assert.equal(nextFloor(floor, good, FLOOR_HOLD_MS + 4000 + FLOOR_GOOD_MS).held, false);

// A share that falls again is held twice as long, up to an end.
assert.equal(floorHold(1), FLOOR_HOLD_MS);
assert.equal(floorHold(2), FLOOR_HOLD_MS * 2);
assert.equal(floorHold(3), FLOOR_HOLD_MS * 4);
for (const many of [10, 1000, Infinity, NaN]) assert.equal(floorHold(many), FLOOR_HOLD_MOST_MS, `held ${many} times`);
for (const odd of [0, -4, 0.5]) assert.equal(floorHold(odd), FLOOR_HOLD_MS, `held ${odd} times`);
floor = nextFloor(noFloor(), reading(360), 0);
floor = nextFloor(nextFloor(floor, good, FLOOR_HOLD_MS), good, FLOOR_HOLD_MS + FLOOR_GOOD_MS);
assert.equal(floor.held, false);
const again = FLOOR_HOLD_MS + FLOOR_GOOD_MS + 2000;
floor = nextFloor(floor, reading(360), again);
assert.deepEqual(floor, { held: true, since: again, holds: 2, goodSince: null });
floor = nextFloor(floor, good, again + 2000);
assert.equal(nextFloor(floor, good, again + FLOOR_HOLD_MS * 2 - 1).held, true, 'the second hold is longer');
assert.equal(nextFloor(floor, good, again + FLOOR_HOLD_MS * 2).held, false);

// --- readings that say nothing --------------------------------------------------------

// Not held by them.
for (const odd of [0, -1, NaN, Infinity, undefined, null, '360']) {
  assert.equal(nextFloor(noFloor(), reading(odd), 0).held, false, `sent ${odd}`);
  assert.equal(nextFloor(noFloor(), { asked: odd, sent: 360, estimate: 1e6, ceiling }, 0).held, false, `asked ${odd}`);
}
// Not let go by them: a browser that does not say what the connection carries keeps the share held.
floor = nextFloor(noFloor(), reading(360), 0);
for (const odd of [null, undefined, NaN, Infinity, -1, 0, '12000000']) {
  assert.equal(nextFloor(floor, reading(720, odd), FLOOR_HOLD_MS * 10), floor, `estimate ${odd}`);
}
assert.equal(nextFloor(floor, { asked: 1080, sent: 720, estimate: ceiling, ceiling: NaN }, FLOOR_HOLD_MS * 10), floor);
assert.equal(nextFloor(floor, good, NaN), floor);
assert.equal(nextFloor(noFloor(), reading(360), NaN).held, false);

console.log('floor: ok');
