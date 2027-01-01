// Self-check for src/lib/tones.ts: `node scripts/tones.check.mjs`.
// Every tone is as the native client makes it, and no two are easily taken for each other.
import assert from 'node:assert/strict';
import { RATE, TONES, toneSamples } from '../src/lib/tones.ts';

// Samples, loudness (RMS) and sample 4000: `native/crates/audio/src/tones.rs` has the same numbers.
const MADE = {
  join: [7680, 0.17929, 0.01933],
  leave: [7680, 0.17797, 0.00099],
  stream: [40320, 0.15432, -0.03025],
  poke: [27841, 0.1498, -0.14844],
  mute: [7440, 0.15775, -0.31212],
  unmute: [7440, 0.16527, -0.1817],
  deafen: [17280, 0.1898, 0.29578],
  undeafen: [17280, 0.21827, 0.30717],
};
assert.deepEqual(TONES.toSorted(), Object.keys(MADE).toSorted());
for (const [kind, [count, rms, at4000]] of Object.entries(MADE)) {
  const samples = toneSamples(kind);
  assert.equal(samples.length, count, kind);
  const loud = Math.sqrt(samples.reduce((sum, s) => sum + s * s, 0) / count);
  assert.ok(Math.abs(loud - rms) < 2e-5, `${kind}: ${loud}`);
  assert.ok(Math.abs(samples[4000] - at4000) < 2e-5, `${kind}: ${samples[4000]}`);
  // No louder than full, and no click at either end.
  assert.ok(samples.every((s) => Math.abs(s) <= 1), kind);
  assert.ok(Math.abs(samples[0]) < 0.02 && Math.abs(samples.at(-1)) < 0.02, kind);
}

// How alike two tones are, 0 to 1: how strong each third of an octave is in each fiftieth of a
// second, as one long vector, and the cosine between two of those. The tones until December 2026
// were all one gliding sine and came to 0.92 (mute and unmute) and 0.88 (left and shares a screen).
// Two of them are back because they are liked: who comes and who goes, the same short glide up and
// down, which may be as alike as they are (0.67), and no more.
const LIKED = 0.7;
const BANDS = Array.from({ length: 19 }, (_, i) => 125 * 2 ** (i / 3));
const [HOP, LONG] = [960, 1920];
function picture(samples) {
  const out = [];
  for (let at = 0; at < RATE; at += HOP) {
    for (const hz of BANDS) {
      let [re, im] = [0, 0];
      for (let i = 0; i < LONG; i++) {
        const s = (samples[at + i] ?? 0) * (0.5 - 0.5 * Math.cos((2 * Math.PI * i) / LONG));
        re += s * Math.cos((2 * Math.PI * hz * i) / RATE);
        im += s * Math.sin((2 * Math.PI * hz * i) / RATE);
      }
      out.push(Math.sqrt(Math.hypot(re, im)));
    }
  }
  return out;
}
const dot = (a, b) => a.reduce((sum, v, i) => sum + v * b[i], 0);
const pictures = TONES.map((kind) => picture(toneSamples(kind)));
for (let a = 0; a < TONES.length; a++) {
  for (let b = 0; b < a; b++) {
    const alike = dot(pictures[a], pictures[b]) / Math.sqrt(dot(pictures[a], pictures[a]) * dot(pictures[b], pictures[b]));
    const most = [TONES[a], TONES[b]].toSorted().join() === 'join,leave' ? LIKED : 0.5;
    assert.ok(alike < most, `${TONES[a]} and ${TONES[b]} sound alike: ${alike.toFixed(2)}`);
  }
}

console.log(`tones ok: ${TONES.length} tones, each of its own sound`);
