// Self-check for src/lib/attention.ts: `node scripts/attention.check.mjs`.
import assert from 'node:assert/strict';
import { ATTENTION_DEFAULTS, ATTENTION_TRIGGERS, attentionPrefs, shouldBlink, tabTitle } from '../src/lib/attention.ts';

// The defaults of the issue: joins, direct messages and pokes on; streams and leaving off.
assert.deepEqual(ATTENTION_DEFAULTS, { join: true, dm: true, poke: true, stream: false, leave: false });
assert.deepEqual([...ATTENTION_TRIGGERS].sort(), Object.keys(ATTENTION_DEFAULTS).sort());

// Nothing stored, or something that is no set of switches: the defaults.
for (const odd of [undefined, null, 'on', 3, true, [], [true]]) assert.deepEqual(attentionPrefs(odd), ATTENTION_DEFAULTS, String(odd));
// What was chosen is kept; a switch that is no boolean, or one this version does not know, is not.
assert.deepEqual(attentionPrefs({ join: false, leave: true, stream: 'yes', dm: 0, nope: true }), {
  join: false,
  dm: true,
  poke: true,
  stream: false,
  leave: true,
});
assert.ok(!('nope' in attentionPrefs({ nope: true })));
// Only own fields count: what an object inherits is not a choice.
assert.deepEqual(attentionPrefs(Object.create({ stream: true })), ATTENTION_DEFAULTS);
// A fresh object every time: changing one leaves the defaults alone.
attentionPrefs({}).join = false;
assert.equal(ATTENTION_DEFAULTS.join, true);

const all = attentionPrefs({ stream: true, leave: true });
const none = attentionPrefs({ join: false, dm: false, poke: false });
for (const k of ATTENTION_TRIGGERS) {
  // In front: never.
  assert.equal(shouldBlink(k, all, true), false, `${k} focused`);
  // Behind, switched on: yes, unless muted.
  assert.equal(shouldBlink(k, all, false), true, `${k} on`);
  assert.equal(shouldBlink(k, all, false, true), false, `${k} muted`);
  // Switched off: no.
  assert.equal(shouldBlink(k, none, false), false, `${k} off`);
}
// With the defaults: the first three blink, a stream and someone leaving do not.
const d = attentionPrefs(undefined);
assert.deepEqual(
  ATTENTION_TRIGGERS.filter((k) => shouldBlink(k, d, false)),
  ['join', 'dm', 'poke'],
);
// A name that is no trigger, or only inherited, never blinks.
assert.equal(shouldBlink('toString', all, false), false);
assert.equal(shouldBlink('nope', all, false), false);

assert.equal(tabTitle(0, false, 'New activity'), 'Schatter');
assert.equal(tabTitle(3, false, 'New activity'), '(3) Schatter');
assert.equal(tabTitle(3, true, 'New activity'), '● New activity');

console.log('attention: ok');
