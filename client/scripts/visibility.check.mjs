// Self-check for who sees a channel as one choice (src/lib/visibility.ts): `node scripts/visibility.check.mjs`.
import assert from 'node:assert/strict';
import { subjectsFor, visibleOf } from '../src/lib/visibility.ts';

const PERSON = `u:${'a'.repeat(64)}`;

// No list: everyone, or in guest mode members and up; the server's own list for all channels before either.
assert.equal(visibleOf(undefined, undefined, false), 'all');
assert.equal(visibleOf([], [], true), 'regular');
assert.equal(visibleOf([], ['r:member'], true), 'default');
assert.equal(visibleOf(undefined, ['r:mod'], false), 'default');
// A list of its own is the same in either mode.
for (const mode of [true, false]) {
  assert.equal(visibleOf(['r:member'], ['r:mod'], mode), 'all');
  assert.equal(visibleOf(['r:regular'], undefined, mode), 'regular');
  assert.equal(visibleOf(['r:mod'], undefined, mode), 'mod');
  assert.equal(visibleOf(['r:admin'], undefined, mode), 'custom');
  assert.equal(visibleOf([PERSON], undefined, mode), 'custom');
  // More than one entry is not one choice, and must not look like a narrower or wider one…
  assert.equal(visibleOf(['r:mod', PERSON], undefined, mode), 'custom');
  // …but one that lets everyone in does, whoever else it names.
  assert.equal(visibleOf([PERSON, 'r:member'], undefined, mode), 'all');
}
// What is chosen is what is then shown.
for (const v of ['all', 'regular', 'mod']) assert.equal(visibleOf(subjectsFor(v, [PERSON]), undefined, true), v);
assert.equal(subjectsFor('default', [PERSON]), null);
assert.deepEqual(subjectsFor('custom', [PERSON]), [PERSON]);
assert.equal(subjectsFor('custom', []), null);
console.log('visibility: ok');
