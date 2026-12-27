// Self-check for which size of a picture is asked for and which are sent (src/lib/layers.ts):
// `node scripts/layers.check.mjs`. The first half is what core/src/layers.rs checks as well.
import assert from 'node:assert/strict';
import { encodingOf, layerFor, layersOf, layerToAsk, newLine, readLine, sentLayers, needed, newRoom, nextRoom } from '../src/lib/layers.ts';

// --- what a place has use for --------------------------------------------------------------------
for (const [height, now, want] of [
  [82, undefined, 'l'],
  [213, undefined, 'm'],
  [432, undefined, 'h'],
  // A little over the edge leaves it as it is, either way.
  [210, 'l', 'l'],
  [230, 'l', 'm'],
  [210, 'm', 'm'],
  [420, 'm', 'm'],
  [420, 'h', 'h'],
  [900, 'l', 'h'],
  [NaN, undefined, 'l'],
]) assert.equal(layerFor('camera', height, now), want, `${height} ${now}`);
// A screen that is looked at is the whole one.
assert.equal(layerFor('screen', 432), 'h');
assert.equal(layerFor('screen', 180, 'h'), 'l');
assert.equal(layerFor('screen', 380, 'l'), 'l');

assert.equal(layerToAsk('camera', 'auto', 'h', 'm'), 'm');
assert.equal(layerToAsk('camera', 'auto', 'l', 'h'), 'l');
assert.equal(layerToAsk('screen', 'auto', 'h', 'm'), 'l', 'a screen has none between');
assert.equal(layerToAsk('screen', 'auto', 'h', 'h'), 'h');
assert.equal(layerToAsk('screen', 'large', 'l', 'l'), 'h');
assert.equal(layerToAsk('camera', 'small', 'h', 'h'), 'l');

// --- what the line carries -----------------------------------------------------------------------
/** Each second from `from` to `to` measured the same: when it changed, and to what. */
const over = (state, from, to, lost, rtt) => {
  const changes = [];
  for (let s = from; s < to; s++) {
    const before = state.line.most;
    state.line = readLine(state.line, s * 1000, lost, rtt);
    if (state.line.most !== before) changes.push([s, state.line.most]);
  }
  return changes;
};
let state = { line: newLine() };
assert.deepEqual(over(state, 0, 10, 0, 30), []);
assert.deepEqual(over(state, 10, 11, 0.3, 30), [], 'one bad second is no line that is short');
assert.deepEqual(over(state, 11, 12, 0, 30), []);
assert.deepEqual(over(state, 12, 25, 0.12, 30), [[14, 'm'], [18, 'l']]);
assert.deepEqual(over(state, 25, 60, 0.05, 30), [], 'neither good nor bad changes nothing');
assert.deepEqual(over(state, 60, 90, 0, 30), [[70, 'm'], [80, 'h']]);

// A queue on the way is a short line too; one that is far away is not.
state = { line: newLine() };
assert.deepEqual(over(state, 0, 5, 0, 40), []);
assert.deepEqual(over(state, 5, 8, 0, 700), [[7, 'm']]);
state = { line: newLine() };
assert.deepEqual(over(state, 0, 40, 0, 700), []);

// More too early is waited for longer each time.
state = { line: newLine() };
const ups = [];
for (let s = 0; s < 1200; s++) {
  const before = state.line.most;
  state.line = readLine(state.line, s * 1000, before === 'h' ? 0.2 : 0, null);
  if (before !== 'h' && state.line.most === 'h') ups.push(s);
}
const waits = ups.slice(1).map((at, i) => at - ups[i]);
assert.ok(ups.length <= 9, `${ups}`);
assert.ok(waits.every((w, i) => !i || w >= waits[i - 1]), `${waits}`);
assert.ok(waits.at(-1) >= 240, `${waits}`);

// Nothing measured is nothing wrong, nor is a number that is none.
state = { line: newLine() };
assert.deepEqual(over(state, 0, 50, null, null), []);
assert.deepEqual(over(state, 50, 100, NaN, Infinity), []);
assert.equal(readLine(state.line, NaN, 1, 1), state.line);

// --- what we send --------------------------------------------------------------------------------
assert.deepEqual(layersOf('camera', 720), ['l', 'm', 'h']);
assert.deepEqual(layersOf('camera', 360), ['l', 'h']);
assert.deepEqual(layersOf('camera', 180), []);
assert.deepEqual(layersOf('screen', 1080), ['l', 'h']);
assert.deepEqual(layersOf('screen', 300), [], 'half of a small window is nothing to look at');

// Only what is looked at; what we have not is made up for by the next larger, and never nothing.
assert.deepEqual(sentLayers(['l', 'm', 'h'], ['h']), ['h']);
assert.deepEqual(sentLayers(['l', 'm', 'h'], ['l', 'h']), ['l', 'h']);
assert.deepEqual(sentLayers(['l', 'h'], ['m']), ['h']);
assert.deepEqual(sentLayers(['l', 'h'], []), ['h']);

const camera = { side: 720, most: 1_500_000, fps: 30, room: 2_250_000 };
const sizes = ['l', 'm', 'h'];
assert.deepEqual(encodingOf('camera', 'l', sizes, sizes, camera), { active: true, maxBitrate: 150_000, maxFramerate: 30, scaleResolutionDownBy: 4 });
assert.deepEqual(encodingOf('camera', 'm', sizes, ['l'], camera), { active: false, maxBitrate: 400_000, maxFramerate: 30, scaleResolutionDownBy: 2 });
assert.deepEqual(encodingOf('camera', 'h', sizes, sizes, camera), { active: true, maxBitrate: 1_500_000, maxFramerate: 30, scaleResolutionDownBy: 1 });
// All of them stay within what the server passes on of one picture.
const full = { side: 1080, most: 2_250_000, fps: 30, room: 2_250_000 };
const sum = sizes.map((l) => encodingOf('camera', l, sizes, sizes, full).maxBitrate).reduce((a, b) => a + b);
assert.equal(sum, full.room);
assert.equal(encodingOf('camera', 'h', sizes, ['h'], full).maxBitrate, 2_250_000, 'alone it has all of it');
// The small one of a game that is held at its floor stays as it is.
const screen = { side: 1080, most: 8_000_000, fps: 60, room: 18_000_000, scale: 1.5 };
assert.deepEqual(encodingOf('screen', 'l', ['l', 'h'], ['l', 'h'], screen), { active: true, maxBitrate: 500_000, maxFramerate: 15, scaleResolutionDownBy: 2 });
assert.equal(encodingOf('screen', 'h', ['l', 'h'], ['l', 'h'], screen).scaleResolutionDownBy, 1.5);

// On a line too short for both, the small one makes way: a thumbnail somewhere is not to take the
// sharp picture from everyone else.
const text = { side: 1080, most: 4_000_000 };
const need = needed('screen', ['l', 'h'], text);
assert.equal(need, 1_460_000);
assert.equal(needed('camera', ['l', 'm', 'h'], { side: 720, most: 1_500_000 }), 1_270_000);
let room = newRoom();
const look = (s, estimate, starved = false) => (room = nextRoom(room, s * 1000, { need, estimate, starved })).small;
assert.equal(look(0, 3_000_000), true);
assert.equal(look(2, null), true, 'a browser that says nothing of the line');
assert.equal(look(4, 1_300_000), false);
assert.equal(look(6, 9_000_000), false, 'not back at once');
assert.equal(look(8, 1_500_000), false, 'nor without room to spare');
assert.equal(look(18, 2_000_000), true);
// The large one is not made although the line is said to carry it: each time that comes again it waits longer.
const waited = [];
for (let s = 20, off = null; s < 1500; s += 2) {
  const before = room.small;
  look(s, 9_000_000, before);
  if (before && !room.small) off = s;
  if (!before && room.small) waited.push(s - off);
}
assert.ok(waited.every((w, i) => !i || w >= waited[i - 1]), `${waited}`);
assert.equal(waited.at(-1), 240, `${waited}`);

console.log('layers: sizes asked for and sent as they should be');
