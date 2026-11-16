// Checks the voice gate with made-up sound: `node client/scripts/gate.check.mjs`.
import assert from 'node:assert/strict';
import { Gate } from '../public/gate-worklet.js';

const RATE = 48000;
const BLOCK = 128;

/** A 440 Hz tone at `db` dBFS (RMS) for `seconds`, or silence when `db` is null. */
function tone(db, seconds) {
  const out = new Float32Array(Math.round(seconds * RATE));
  if (db === null) return out;
  const peak = Math.SQRT2 * 10 ** (db / 20);
  for (let i = 0; i < out.length; i++) out[i] = peak * Math.sin((2 * Math.PI * 440 * i) / RATE);
  return out;
}

/** Runs `parts` through a gate; returns the output and the gate. */
function run(parts, setup = () => {}) {
  const input = Float32Array.from(parts.flatMap((p) => [...p]));
  const output = new Float32Array(input.length);
  const gate = new Gate(RATE);
  setup(gate);
  for (let at = 0; at + BLOCK <= input.length; at += BLOCK) {
    gate.process(input.subarray(at, at + BLOCK), output.subarray(at, at + BLOCK));
  }
  return { input, output, gate };
}

const rms = (a, from, to) => {
  let sum = 0;
  for (let i = Math.round(from * RATE); i < Math.round(to * RATE); i++) sum += a[i] * a[i];
  return Math.sqrt(sum / Math.round((to - from) * RATE));
};

// Noise under the threshold never gets through.
{
  const { output, gate } = run([tone(-60, 1)]);
  assert.equal(rms(output, 0, 1), 0);
  assert.equal(gate.open, false);
}

// Speech gets through in full, including its very first samples (delayed by the look-ahead).
{
  const { input, output } = run([tone(null, 0.5), tone(-30, 0.5)]);
  assert.equal(rms(output, 0, 0.5), 0);
  const delay = 0.01;
  const sent = rms(output, 0.5 + delay, 0.6 + delay);
  const spoken = rms(input, 0.5, 0.6);
  assert.ok(Math.abs(sent - spoken) / spoken < 0.02, `onset lost: ${sent} of ${spoken}`);
}

// After speech the gate stays open for the hold time, then closes.
{
  const { output, gate } = run([tone(-30, 0.3), tone(-60, 1)]);
  assert.ok(rms(output, 0.35, 0.55) > 0, 'closed during the hold time');
  assert.equal(rms(output, 0.8, 1.3), 0);
  assert.equal(gate.open, false);
}

// A level just under the threshold keeps an open gate open, and does not open a closed one.
{
  const { output, gate } = run([tone(-30, 0.2), tone(-48, 1)]);
  assert.equal(gate.open, true);
  assert.ok(rms(output, 0.9, 1.1) > 0);
  assert.equal(run([tone(-48, 1)]).gate.open, false);
}

// The threshold and the hold time are settings.
{
  assert.equal(run([tone(-48, 0.5)], (g) => (g.threshold = -55)).gate.open, true);
  const long = run([tone(-30, 0.3), tone(null, 0.6)], (g) => (g.hold = 1));
  assert.equal(long.gate.open, true);
}

// "Always" passes everything and still reports whether someone speaks.
{
  const { output, gate } = run([tone(-60, 1)], (g) => (g.mode = 'open'));
  assert.ok(rms(output, 0.5, 1) > 0);
  assert.equal(gate.open, false);
}

// "Closed" passes nothing, however loud, and still reports speech.
{
  const { output, gate } = run([tone(-10, 1)], (g) => (g.mode = 'closed'));
  assert.equal(rms(output, 0, 1), 0);
  assert.equal(gate.open, true);
}

// A missing input (no microphone connected yet) is silence, not a crash.
{
  const gate = new Gate(RATE);
  const out = new Float32Array(BLOCK).fill(1);
  gate.process(undefined, out);
  assert.equal(rms(out, 0, BLOCK / RATE), 0);
}

console.log('gate: ok');
