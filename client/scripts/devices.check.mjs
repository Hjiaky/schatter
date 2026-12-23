// Self-check for the chosen microphone and speakers (src/lib/devices.ts): `node scripts/devices.check.mjs`.
import assert from 'node:assert/strict';
import { cameBack, canChooseOutput, choosable, listed, playOn } from '../src/lib/devices.ts';

const mic = (deviceId, label = '') => ({ kind: 'audioinput', deviceId, label });
const out = (deviceId, label = '') => ({ kind: 'audiooutput', deviceId, label });

// --- what can be chosen ----------------------------------------------------------

const all = [mic('default', 'Default'), mic('a', 'Headset'), out('default'), out('x', 'Speakers'), out('y'), mic('')];
assert.deepEqual(choosable(all, 'audioinput'), [mic('a', 'Headset')]);
assert.deepEqual(choosable(all, 'audiooutput'), [out('x', 'Speakers'), out('y')]);
// Before the microphone is allowed a browser names no device: there is only the default.
assert.deepEqual(choosable([mic(''), out('')], 'audiooutput'), []);

// The default is always there; a device only where it is listed, as its own kind.
assert.equal(listed('', [], 'audioinput'), true);
assert.equal(listed('a', all, 'audioinput'), true);
assert.equal(listed('x', all, 'audioinput'), false, 'a speaker of that id is no microphone');
assert.equal(listed('gone', all, 'audiooutput'), false);

// --- plugged in again ----------------------------------------------------------------

const without = [mic('default'), out('default')];
const withA = [...without, mic('a')];
// Unplugged, then plugged in again while the default runs: back to it.
assert.equal(cameBack('a', 'default', without, withA, 'audioinput'), true);
// Already what runs (it was never gone, or it was taken up meanwhile): nothing to do.
assert.equal(cameBack('a', 'a', without, withA, 'audioinput'), false);
// Listed before as well: another device came or went. A device that is listed and does not open
// is not tried again at every change of the list.
assert.equal(cameBack('a', 'default', withA, [...withA, out('z')], 'audioinput'), false);
// Still gone, or gone just now.
assert.equal(cameBack('a', 'default', without, without, 'audioinput'), false);
assert.equal(cameBack('a', 'default', withA, without, 'audioinput'), false);
// The default was chosen: it never goes, so it never comes back.
assert.equal(cameBack('', 'default', without, withA, 'audioinput'), false);
// Speakers the same way, and a microphone of the same id is not them.
assert.equal(cameBack('x', '', without, [...without, out('x')], 'audiooutput'), true);
assert.equal(cameBack('x', '', without, [...without, mic('x')], 'audiooutput'), false);

// --- where it plays ------------------------------------------------------------------

// Node has no media elements: nothing to choose.
assert.equal(canChooseOutput(), false);

/** An element (or audio context) that knows `devices`, and counts what it was asked. */
function sink(devices, sinkId = '', refuse = false) {
  return {
    sinkId,
    asked: [],
    async setSinkId(id) {
      this.asked.push(id);
      if (refuse && id) throw Object.assign(new Error('not allowed'), { name: 'NotAllowedError' });
      if (id && !devices.includes(id)) throw Object.assign(new Error('gone'), { name: 'NotFoundError' });
      this.sinkId = id;
    },
  };
}

// Chosen and there: it plays there; asked again, nothing is done.
let s = sink(['x']);
await playOn(s, 'x');
assert.equal(s.sinkId, 'x');
await playOn(s, 'x');
assert.deepEqual(s.asked, ['x']);
// Gone: it plays on the default, once, and asks nothing more.
s = sink([], 'x');
await playOn(s, 'y');
assert.equal(s.sinkId, '');
assert.deepEqual(s.asked, ['y', '']);
// Not allowed: the default too.
s = sink(['x'], '', true);
await playOn(s, 'x');
assert.equal(s.sinkId, '');
assert.deepEqual(s.asked, ['x'], 'already on the default: not asked for it');
// Back to the default.
s = sink(['x'], 'x');
await playOn(s, '');
assert.equal(s.sinkId, '');
// Plugged in again: asked anew even where it is set to it already.
s = sink(['x'], 'x');
await playOn(s, 'x', true);
assert.equal(s.sinkId, 'x');
assert.deepEqual(s.asked, ['', 'x']);
// Something that cannot be told where to play is left alone; one that throws ends nothing.
await playOn({}, 'x');
await playOn(
  {
    sinkId: 'x',
    setSinkId: async () => {
      throw new Error('no');
    },
  },
  'y',
);

console.log('devices: ok');
