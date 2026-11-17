// Measures the voice gate on real recordings, which are not part of this
// repository (docs/testing.md says where the ones used so far came from):
//
//   node client/scripts/gate.measure.mjs noise DIR [PEAK]    typing and other noise
//   node client/scripts/gate.measure.mjs speech DIR [LEVEL]  speech without noise
//
// DIR holds mono recordings as raw 32-bit floats at 48 kHz, which
// `ffmpeg -i in.wav -ac 1 -ar 48000 -f f32le out.f32` makes of anything. PEAK
// and LEVEL (dBFS) scale every recording first: its loudest moments to PEAK,
// or its loud speech to LEVEL. Prints the gate by loudness alone next to the
// gate with the voice detector, at the shipped threshold and hold time.
//
// A browser's own noise suppression and gain change these numbers, typing for
// the worse: to measure that, record what getUserMedia returns for a file
// played as Chromium's fake microphone and feed the result to this script.
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { Gate, VoiceDetector } from '../public/gate-worklet.js';

const RATE = 48000;
const BLOCK = 128;
const wasm = readFileSync(new URL('../node_modules/@jitsi/rnnoise-wasm/dist/rnnoise.wasm', import.meta.url));
const [kind, dir, scaleTo] = process.argv.slice(2);
if ((kind !== 'noise' && kind !== 'speech') || !dir) {
  console.error('usage: node client/scripts/gate.measure.mjs noise|speech DIR [dBFS]');
  process.exit(2);
}

const db = (meanSquare) => (meanSquare > 0 ? 10 * Math.log10(meanSquare) : -200);

/** Mean square of every `length` samples of `a`. */
function levels(a, length) {
  const out = new Float64Array(Math.floor(a.length / length));
  for (let f = 0; f < out.length; f++) {
    let sum = 0;
    for (let i = f * length; i < (f + 1) * length; i++) sum += a[i] * a[i];
    out[f] = sum / length;
  }
  return out;
}

const quantile = (values, q) => Float64Array.from(values).sort()[Math.min(values.length - 1, Math.floor(q * values.length))];

/** The level of the loudest moments of typing (blocks), or of loud speech (10 ms frames). */
const reference = (a) => (kind === 'noise' ? db(quantile(levels(a, BLOCK), 0.999)) : db(quantile(levels(a, 480), 0.95)));

const clips = readdirSync(dir)
  .sort()
  .map((name) => {
    const bytes = readFileSync(join(dir, name));
    const a = new Float32Array(bytes.buffer, bytes.byteOffset, bytes.length >> 2).slice();
    if (scaleTo !== undefined) {
      const g = 10 ** ((Number(scaleTo) - reference(a)) / 20);
      for (let i = 0; i < a.length; i++) a[i] *= g;
    }
    return a;
  });

for (const [name, make] of [
  ['by loudness', () => new Gate(RATE)],
  ['with the voice detector', () => new Gate(RATE, new VoiceDetector(wasm))],
]) {
  let blocks = 0;
  let openBlocks = 0;
  let openings = 0;
  let never = 0;
  let speechBlocks = 0;
  let muted = 0;
  const cut = [];
  for (const a of clips) {
    const gate = make();
    const out = new Float32Array(BLOCK);
    const gain = [];
    let opened = 0;
    for (let at = 0; at + BLOCK <= a.length; at += BLOCK) {
      const was = gate.open;
      gate.process(a.subarray(at, at + BLOCK), out);
      gain.push(gate.gain);
      if (gate.open) openBlocks++;
      if (gate.open && !was) opened++;
      blocks++;
    }
    openings += opened;
    if (!opened) never++;
    if (kind !== 'speech') continue;

    // Speech is what lies within 25 dB of the recording's loud speech. The
    // gain a block of it got is the gate's gain one delay later.
    const level = levels(a, BLOCK);
    const loud = reference(a);
    const late = Math.round(gate.delay.length / BLOCK);
    const isSpeech = (b) => b >= 0 && db(level[b]) > loud - 25;
    const sent = (b) => (gain[b + late] ?? 0) >= 0.5;
    for (let b = 0; b < level.length; b++) {
      if (!isSpeech(b)) continue;
      speechBlocks++;
      if (!sent(b)) muted++;
    }
    // At every opening: how much speech right before it was not sent (gaps under 10 ms do not end it).
    for (let b = 1; b < level.length; b++) {
      if (!sent(b) || sent(b - 1)) continue;
      let lost = 0;
      for (let k = b - 1, gap = 0; k >= 0 && gap < 4; k--) {
        if (isSpeech(k)) {
          lost = b - k;
          gap = 0;
        } else gap++;
      }
      cut.push((lost * BLOCK * 1000) / RATE);
    }
  }
  const minutes = (blocks * BLOCK) / RATE / 60;
  let line = `${name}: open ${((100 * openBlocks) / blocks).toFixed(1)} % of ${minutes.toFixed(1)} min, ${(openings / minutes).toFixed(1)} openings a minute, never open in ${never} of ${clips.length} recordings`;
  if (kind === 'speech') {
    const over = cut.filter((ms) => ms > 20).length;
    line += `; ${((100 * muted) / speechBlocks).toFixed(2)} % of the speech not sent; cut right before an opening: median ${quantile(cut, 0.5).toFixed(0)} ms, 90 % under ${quantile(cut, 0.9).toFixed(0)} ms, longest ${quantile(cut, 1).toFixed(0)} ms, over 20 ms at ${((100 * over) / cut.length).toFixed(1)} % of ${cut.length} openings`;
  }
  console.log(line);
}
