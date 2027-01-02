// Checks the voice gate with made-up sound: `node client/scripts/gate.check.mjs`
// (after `pnpm --dir client install`, which brings the voice detector).
//
// Two gates are checked: the one that goes by loudness alone, which a browser
// without WebAssembly gets and which is what Schatter had before, and the one
// with the voice detector. The typing checks fail on the first by design; the
// numbers at the end say by how much.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { Gate, VoiceDetector } from '../public/gate-worklet.js';
import { RATE, click, fan, join, mix, sentence, silence, typing } from './sounds.mjs';

const BLOCK = 128;

let wasm;
try {
  wasm = readFileSync(new URL('../node_modules/@jitsi/rnnoise-wasm/dist/rnnoise.wasm', import.meta.url));
} catch {
  console.error('gate: the voice detector is not installed, run `pnpm --dir client install` first');
  process.exit(1);
}

/** A 440 Hz tone at `db` dBFS (RMS) for `seconds`, or silence when `db` is null. */
function tone(db, seconds) {
  const out = new Float32Array(Math.round(seconds * RATE));
  if (db === null) return out;
  const peak = Math.SQRT2 * 10 ** (db / 20);
  for (let i = 0; i < out.length; i++) out[i] = peak * Math.sin((2 * Math.PI * 440 * i) / RATE);
  return out;
}

/**
 * Runs `parts` through a gate, with the voice detector if `voice`. Returns the
 * input, the output, the gate, and for every block whether speech was detected
 * (`open`) and the gain at its end (`gain`).
 */
function run(parts, { voice = false, rate = RATE, setup = () => {} } = {}) {
  const input = join(...[parts].flat());
  const output = new Float32Array(input.length);
  const gate = new Gate(rate, voice ? new VoiceDetector(wasm) : null);
  setup(gate);
  const open = [];
  const gain = [];
  for (let at = 0; at + BLOCK <= input.length; at += BLOCK) {
    gate.process(input.subarray(at, at + BLOCK), output.subarray(at, at + BLOCK));
    open.push(gate.open);
    gain.push(gate.gain);
  }
  return { input, output, gate, open, gain, delay: gate.delay.length };
}

const rms = (a, from, to) => {
  let sum = 0;
  for (let i = Math.round(from * RATE); i < Math.round(to * RATE); i++) sum += a[i] * a[i];
  return Math.sqrt(sum / Math.round((to - from) * RATE));
};

const energy = (a) => a.reduce((sum, x) => sum + x * x, 0);

/**
 * The share of `sound` (0..1, by energy) that a run let through. `sound` is
 * what went in, or one part of a mix that went in: the gain the gate applied
 * is laid over it, shifted by the gate's delay.
 */
function through(r, sound = r.input) {
  let sent = 0;
  for (let i = 0; i + r.delay < r.output.length && i < sound.length; i++) {
    const g = r.gain[Math.floor((i + r.delay) / BLOCK)] ?? 0;
    sent += (sound[i] * g) ** 2;
  }
  return sent / energy(sound);
}

/** Milliseconds from `at` (seconds, in the input) until the gate lets at least half through. */
function lateBy(r, at) {
  let block = Math.floor((at * RATE + r.delay) / BLOCK);
  const first = block;
  while (block < r.gain.length && r.gain[block] < 0.5) block++;
  return ((block - first) * BLOCK * 1000) / RATE;
}

const percent = (x) => `${(100 * x).toFixed(1)} %`;

// The gate that goes by loudness alone.

// Noise under the threshold never gets through.
{
  const { output, gate } = run(tone(-60, 1));
  assert.equal(rms(output, 0, 1), 0);
  assert.equal(gate.open, false);
}

// Speech gets through in full, including its very first samples (delayed by the look-ahead).
{
  const { input, output, delay } = run([tone(null, 0.5), tone(-30, 0.5)]);
  assert.equal(delay, 0.01 * RATE);
  assert.equal(rms(output, 0, 0.5), 0);
  const sent = rms(output, 0.51, 0.61);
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
  assert.equal(run(tone(-48, 1)).gate.open, false);
}

// The threshold and the hold time are settings.
{
  assert.equal(run(tone(-48, 0.5), { setup: (g) => (g.threshold = -55) }).gate.open, true);
  const long = run([tone(-30, 0.3), tone(null, 0.6)], { setup: (g) => (g.hold = 1) });
  assert.equal(long.gate.open, true);
}

// "Always" passes everything and still reports whether someone speaks.
{
  const { output, gate } = run(tone(-60, 1), { setup: (g) => (g.mode = 'open') });
  assert.ok(rms(output, 0.5, 1) > 0);
  assert.equal(gate.open, false);
}

// "Closed" passes nothing, however loud, and still reports speech.
{
  const { output, gate } = run(tone(-10, 1), { setup: (g) => (g.mode = 'closed') });
  assert.equal(rms(output, 0, 1), 0);
  assert.equal(gate.open, true);
}

// A missing input (no microphone connected yet) is silence, not a crash.
for (const detector of [null, new VoiceDetector(wasm)]) {
  const gate = new Gate(RATE, detector);
  const out = new Float32Array(BLOCK).fill(1);
  gate.process(undefined, out);
  assert.equal(rms(out, 0, BLOCK / RATE), 0);
}

// The gate with the voice detector. Threshold -45 dBFS and 0.3 s hold, as shipped.

const speech = sentence(-26);
const numbers = [];
const note = (what, before, after) => numbers.push([what, before, after]);

// A key click far above the threshold does not open the gate. By loudness alone it does.
{
  const stroke = [silence(0.5), click(-20), silence(1)];
  const after = run(stroke, { voice: true });
  assert.ok(!after.open.includes(true), 'a key click opened the gate');
  assert.equal(energy(after.output), 0);
  assert.ok(run(stroke).open.includes(true));
}

// Typing, slow and fast, loud and soft, with a fan running: next to nothing gets through.
for (const [perSecond, db] of [
  [3, -15],
  [6, -15],
  [10, -15],
  [6, -30],
]) {
  const keys = mix(typing(12, perSecond, db, perSecond + 1), fan(12, -55));
  const before = run(keys);
  const after = run(keys, { voice: true });
  const share = after.open.filter(Boolean).length / after.open.length;
  assert.ok(share < 0.03, `typing at ${perSecond} keys a second kept the gate open ${percent(share)} of the time`);
  assert.ok(through(after) < 0.03, `typing at ${perSecond} keys a second: ${percent(through(after))} got through`);
  assert.ok(through(before) > 0.9, 'this typing would not have bothered the old gate either');
  note(`typing, ${perSecond} keys/s, clicks up to ${db} dBFS: sent`, percent(through(before)), percent(through(after)));
}

// A fan louder than the threshold is not a voice either.
{
  const hum = fan(5, -35);
  const after = run(hum, { voice: true });
  assert.ok(!after.open.includes(true), 'a fan opened the gate');
  note('fan at -35 dBFS: sent', percent(through(run(hum))), percent(through(after)));
}

// A steady noise that starts out of silence could be the hiss at the start of a
// word, so it opens the gate on trial: for 0.15 s and the release, once.
{
  const after = run([silence(0.5), fan(4, -35)], { voice: true });
  const open = after.open.filter(Boolean).length * (BLOCK / RATE);
  assert.ok(open > 0.1 && open < 0.2, `a noise out of silence held the gate open for ${open} s`);
  assert.equal(rms(after.output, 1, 4.5), 0);
}

// Speech gets through: a man's pitch and a woman's, a normal level and a quiet
// one (with the threshold lowered for it, as someone with a quiet microphone would).
for (const [name, said, threshold] of [
  ['speech', speech, -45],
  ['speech, higher voice', sentence(-26, 1.8), -45],
  ['speech, quiet (-38 dBFS, threshold -55)', sentence(-38), -55],
]) {
  const setup = (g) => (g.threshold = threshold);
  const before = run(said.samples, { setup });
  const after = run(said.samples, { voice: true, setup });
  const lost = 1 - through(after);
  assert.ok(lost < 0.02, `${name}: ${percent(lost)} lost`);
  note(`${name}: lost`, percent(1 - through(before)), percent(lost));

  // The start of each group of syllables, which finds the gate closed.
  const starts = said.marks.filter((m, n) => n % 2 === 0);
  for (const m of starts.filter((m) => !m.onset)) {
    assert.equal(lateBy(after, m.at), 0, `${name}: a word starting with a vowel lost its start`);
  }
  // A word starting with a hiss never loses any of its vowel. The hiss itself
  // it does lose after a pause, all but the last milliseconds: a hiss alone is
  // not a voice to the detector, and the gate looks only 30 ms ahead. That is
  // the price of keeping typing out, so it is printed here, not hidden.
  for (const m of starts.filter((m) => m.onset)) {
    assert.equal(lateBy(after, m.voicedAt), 0, `${name}: a word starting with "${m.onset}" lost part of its vowel`);
    const length = `${((m.voicedAt - m.at) * 1000).toFixed(0)} ms`;
    note(`${name}: of the ${length} "${m.onset}" before a vowel, cut`, `${lateBy(before, m.at).toFixed(0)} ms`, `${lateBy(after, m.at).toFixed(0)} ms`);
  }
}

// What passes is the microphone's own sound, 30 ms late, not something the detector made of it.
{
  const r = run(speech.samples, { voice: true, setup: (g) => (g.level = false) });
  assert.equal(r.delay, 0.03 * RATE);
  const at = Math.round((speech.marks[0].at + 0.1) * RATE);
  for (let i = at; i < at + 4800; i++) assert.equal(r.output[i + r.delay], r.input[i]);
}

// The gain never jumps: it takes 5 ms to open and 50 ms to close.
{
  const r = run(mix(speech.samples, typing(6, 6, -15)), { voice: true });
  let step = 0;
  for (let b = 1; b < r.gain.length; b++) step = Math.max(step, Math.abs(r.gain[b] - r.gain[b - 1]));
  assert.ok(step <= BLOCK / (0.005 * RATE) + 1e-6, `the gain jumped by ${step} within one block`);
}

// Speech while typing: the speech still gets through. Typing after the last
// word does not keep the gate open, as it did by loudness alone.
{
  const said = join(speech.samples, silence(6));
  const keys = typing(said.length / RATE, 6, -15, 21);
  const both = mix(said, keys);
  const before = run(both);
  const after = run(both, { voice: true });
  const lost = 1 - through(after, said);
  assert.ok(lost < 0.03, `speech over typing: ${percent(lost)} of the speech lost`);
  const tail = (r) => r.open.slice(Math.round(((speech.samples.length / RATE + 0.5) * RATE) / BLOCK));
  const openAfter = tail(after).filter(Boolean).length / tail(after).length;
  assert.ok(openAfter < 0.03, `typing after speech kept the gate open ${percent(openAfter)} of the time`);
  assert.ok(tail(before).filter(Boolean).length / tail(before).length > 0.9);
  note('speech over typing: speech lost', percent(1 - through(before, said)), percent(lost));
  note('typing after the last word: gate open', percent(tail(before).filter(Boolean).length / tail(before).length), percent(openAfter));
}

// A browser that runs its sound at 44.1 kHz: the detector still gets the 48 kHz
// it wants. (The same samples played slower, so a deeper voice and duller keys.)
{
  const rate = 44100;
  assert.ok(through(run(typing(12, 6, -15), { voice: true, rate })) < 0.03, 'typing got through at 44.1 kHz');
  const said = run(speech.samples, { voice: true, rate });
  assert.equal(said.delay, 0.03 * rate);
  assert.ok(1 - through(said) < 0.02, `at 44.1 kHz ${percent(1 - through(said))} of the speech was lost`);
}

// The threshold still holds: a voice quieter than it does not open the gate.
{
  const faint = sentence(-62).samples;
  assert.ok(!run(faint, { voice: true }).open.includes(true), 'a voice under the threshold opened the gate');
  assert.ok(run(faint, { voice: true, setup: (g) => (g.threshold = -70) }).open.includes(true));
}

// Somebody three rooms away: above the threshold, but much quieter than the person at the
// microphone. Heard while nobody spoke yet; once the person has, no more.
{
  const near = sentence(-20).samples;
  const far = sentence(-40, 1.8).samples;
  assert.ok(through(run(far, { voice: true })) > 0.9, 'this voice is not above the threshold');
  const r = run([near, silence(1), far, silence(1), near], { voice: true });
  const at = near.length + RATE;
  const during = r.open.slice(Math.round(at / BLOCK), Math.round((at + far.length) / BLOCK));
  const share = during.filter(Boolean).length / during.length;
  assert.ok(share < 0.03, `a voice 20 dB quieter than one's own held the gate open ${percent(share)} of the time`);
  const again = r.gain.slice(Math.round((at + far.length + RATE) / BLOCK));
  const alone = run(near, { voice: true }).gain;
  const open = (g) => g.filter((x) => x > 0.5).length;
  assert.ok(open(again) > 0.95 * open(alone), 'the person was not heard as before afterwards');
  note('a voice 20 dB quieter than one\'s own: gate open', '', percent(share));
}

// Who was loud for once and then speaks as usual is heard, and so is a quiet microphone.
{
  const usual = sentence(-32).samples;
  const r = run([sentence(-12).samples, usual, usual], { voice: true });
  const tail = r.gain.slice(-Math.round(usual.length / BLOCK)).filter((g) => g > 0.5).length;
  const alone = run(usual, { voice: true }).gain.filter((g) => g > 0.5).length;
  assert.ok(tail > 0.85 * alone, `after a loud sentence ${tail} of ${alone} blocks were sent`);
  const quiet = sentence(-49).samples;
  const q = run([quiet, quiet, quiet], { voice: true });
  assert.ok(through(q) > 0.5, `a quiet microphone: ${percent(through(q))} got through`);
}

// Nobody stays unheard for having been loud: a voice after a cough, after a loud hello, after long
// and loud talk, and at a microphone turned down by 25 dB, is sent nearly as well as if it came first.
{
  const hello = sentence(-15).samples;
  const blocks = (seconds) => Math.round((seconds * RATE) / BLOCK);
  for (const [what, before, db, wait] of [
    ['a cough', hello.subarray(RATE / 2, RATE), -43, 0],
    ['a loud hello', hello.subarray(0, 2 * RATE), -43, 4],
    ['25 dB quieter in mid-call', join(hello, hello, hello, hello), -40, 8],
    ['the microphone turned down by 25 dB', join(hello, hello, hello, hello), -50, 12],
  ]) {
    const said = sentence(db).samples;
    const voice = join(said, said, said, said, said, said);
    const share = (r, from) => r.gain.slice(from + blocks(wait)).filter((g) => g > 0.5).length;
    const alone = share(run(voice, { voice: true }), 0);
    const after = share(run([before, voice], { voice: true }), Math.round(before.length / BLOCK));
    assert.ok(alone > 100 && after > 0.9 * alone, `${what}: ${after} of ${alone} blocks were sent`);
  }
}

// Muted, or with the key to talk up, nothing is learnt: neither how loud one is nor the gain.
{
  const gate = new Gate(RATE, new VoiceDetector(wasm));
  gate.mode = 'closed';
  const out = new Float32Array(BLOCK);
  const shout = sentence(-15).samples;
  for (let n = 0; n < 4; n++) for (let at = 0; at + BLOCK <= shout.length; at += BLOCK) gate.process(shout.subarray(at, at + BLOCK), out);
  assert.equal(gate.own, null);
  assert.equal(gate.levelDb, 0);
}

// What is learnt of a person is the same in the native client: its tests read the same file.
{
  const gate = new Gate(RATE);
  gate.lowered = 0;
  for (const line of readFileSync(new URL('../../native/crates/gate/src/rule.txt', import.meta.url), 'utf8').trim().split('\n')) {
    if (line.startsWith('#')) continue;
    const [db, voice, frames, own, floor] = line.split(' ');
    for (let n = 0; n < Number(frames); n++) gate.frameHeard(Number(db), Number(voice));
    assert.equal(gate.own?.toFixed(2) ?? '-', own, line);
    assert.equal(gate.floor().toFixed(2), floor, line);
  }
}

// The level control raises a quiet voice, slowly, never noise, and lets no peak through.
{
  const quiet = sentence(-40).samples;
  const r = run([quiet, quiet, quiet, quiet], { voice: true });
  assert.ok(r.gate.levelDb > 6 && r.gate.levelDb <= 20, `raised by ${r.gate.levelDb} dB`);
  const off = run([quiet, quiet], { voice: true, setup: (g) => (g.level = false) });
  assert.equal(off.gate.applied, 1);
  assert.equal(run(fan(5, -35), { voice: true }).gate.levelDb, 0);
  const shout = sentence(-10).samples;
  const peak = (a) => a.reduce((m, x) => Math.max(m, Math.abs(x)), 0);
  const loud = run([quiet, quiet, quiet, quiet, shout], { voice: true });
  assert.ok(peak(loud.output) <= Math.max(0.9, peak(shout)), 'a peak was raised over full scale');
}

// The hold time is counted from the end of the voice.
{
  const said = join(speech.samples.subarray(0, Math.round(speech.marks[0].end * RATE)), silence(1.5));
  const end = speech.marks[0].end;
  const short = run(said, { voice: true });
  assert.ok(lateBy(short, end + 0.2) === 0 && !short.gate.open, 'the gate did not hold for 0.3 s and then close');
  assert.equal(rms(short.output, end + 0.6, end + 1.4), 0);
  assert.ok(run(said, { voice: true, setup: (g) => (g.hold = 2) }).gate.open);
}

// "Always" passes typing too and reports no speech; "closed" passes no speech and still reports it.
{
  const keys = typing(3, 6, -15);
  const always = run(keys, { voice: true, setup: (g) => (g.mode = 'open') });
  assert.ok(through(always) > 0.99 && !always.open.includes(true));
  const closed = run(speech.samples, { voice: true, setup: (g) => (g.mode = 'closed') });
  assert.equal(energy(closed.output), 0);
  assert.ok(closed.open.includes(true));
}

// A detector that cannot be built (no WebAssembly, or not the file) is an error to catch, not a crash later.
assert.throws(() => new VoiceDetector(new Uint8Array(8)));

const width = Math.max(...numbers.map(([what]) => what.length));
console.log(`${''.padEnd(width)}  by loudness  with the voice detector`);
for (const [what, before, after] of numbers) console.log(`${what.padEnd(width)}  ${before.padStart(11)}  ${after.padStart(11)}`);
console.log('gate: ok');
