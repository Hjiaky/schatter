// Made-up sounds for the checks: key clicks, a fan, and something close enough
// to speech that a voice detector takes it for a voice. Nobody recorded any of
// this; `docs/testing.md` says what was measured with real recordings.
//
// Everything is mono at 48 kHz in -1..1 and comes out the same on every run.

export const RATE = 48000;

/** A random number generator with a seed (mulberry32), giving -1..1. */
function random(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return (((t ^ (t >>> 14)) >>> 0) / 2 ** 31) - 1;
  };
}

const samples = (seconds) => Math.round(seconds * RATE);
const gain = (db) => 10 ** (db / 20);

/** A resonance at `hz` with bandwidth `bw` (two poles); call it sample by sample. */
function resonator(hz, bw) {
  let y1 = 0;
  let y2 = 0;
  let a1 = 0;
  let a2 = 0;
  let b0 = 0;
  const tune = (f, b) => {
    const r = Math.exp((-Math.PI * b) / RATE);
    a1 = 2 * r * Math.cos((2 * Math.PI * f) / RATE);
    a2 = -r * r;
    b0 = 1 - a1 - a2;
  };
  tune(hz, bw);
  const run = (x) => {
    const y = b0 * x + a1 * y1 + a2 * y2;
    y2 = y1;
    y1 = y;
    return y;
  };
  run.tune = tune;
  return run;
}

/** Scales `a` in place so that its loudest 128-sample block sits at `db` dBFS (RMS). */
function loudestBlockAt(a, db) {
  let max = 0;
  for (let at = 0; at + 128 <= a.length; at += 128) {
    let sum = 0;
    for (let i = at; i < at + 128; i++) sum += a[i] * a[i];
    max = Math.max(max, sum / 128);
  }
  const g = gain(db) / Math.sqrt(max || 1);
  for (let i = 0; i < a.length; i++) a[i] *= g;
  return a;
}

/** Scales `a` in place so that its sounding part (10 ms frames within 30 dB of the loudest) averages `db` dBFS. */
function activeLevelAt(a, db) {
  const frames = [];
  for (let at = 0; at + 480 <= a.length; at += 480) {
    let sum = 0;
    for (let i = at; i < at + 480; i++) sum += a[i] * a[i];
    frames.push(sum / 480);
  }
  const top = Math.max(...frames);
  const active = frames.filter((f) => f > top / 1000);
  const mean = active.reduce((s, f) => s + f, 0) / active.length;
  const g = gain(db) / Math.sqrt(mean || 1);
  for (let i = 0; i < a.length; i++) a[i] *= g;
  return a;
}

export function silence(seconds) {
  return new Float32Array(samples(seconds));
}

/** `parts` one after the other. */
export function join(...parts) {
  const out = new Float32Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}

/** `a` with `b` laid over it from `at` seconds on (`b` is cut where `a` ends). */
export function mix(a, b, at = 0) {
  const out = Float32Array.from(a);
  const from = samples(at);
  for (let i = 0; i < b.length && from + i < out.length; i++) out[from + i] += b[i];
  return out;
}

/**
 * One key stroke, 60 ms long: a broadband snap that dies within a few
 * milliseconds, and the rattle of cap and board after it, noise in two wide
 * bands (somewhere in 4-7 kHz and in 0.6-1.2 kHz) that dies within 20 ms. Its
 * loudest 128-sample block is at `db` dBFS. Real keys differ a lot; this has
 * their decisive traits: the sudden start, the fast decay, no pitch.
 */
export function click(db, seed = 1) {
  const rnd = random(seed);
  const out = new Float32Array(samples(0.06));
  const cap = resonator(4000 + 3000 * Math.abs(rnd()), 3000);
  const board = resonator(600 + 600 * Math.abs(rnd()), 800);
  for (let i = 0; i < out.length; i++) {
    const t = i / RATE;
    const rattle = rnd() * Math.exp(-t / 0.006);
    out[i] = rnd() * Math.exp(-t / 0.002) + cap(rattle) + 0.7 * board(rattle);
  }
  return loudestBlockAt(out, db);
}

/**
 * Typing: `perSecond` keys a second with uneven gaps, each a press and a
 * softer release, the loudest clicks at `db` dBFS and the others up to 8 dB
 * below.
 */
export function typing(seconds, perSecond, db, seed = 7) {
  const rnd = random(seed);
  let out = silence(seconds);
  let t = 0.05;
  let n = 0;
  while (t < seconds - 0.2) {
    const level = db - 8 * Math.abs(rnd());
    out = mix(out, click(level, seed * 1000 + n++), t);
    out = mix(out, click(level - 6, seed * 1000 + n++), t + 0.07 + 0.04 * Math.abs(rnd()));
    t += (1 / perSecond) * (1 + 0.6 * rnd());
  }
  return out;
}

/** A fan or the hum of a room: steady noise, mostly low, at `db` dBFS. */
export function fan(seconds, db, seed = 3) {
  const rnd = random(seed);
  const out = silence(seconds);
  let low = 0;
  for (let i = 0; i < out.length; i++) {
    low = 0.97 * low + 0.03 * rnd();
    out[i] = low + 0.02 * rnd();
  }
  let sum = 0;
  for (const x of out) sum += x * x;
  const g = gain(db) / Math.sqrt(sum / out.length);
  for (let i = 0; i < out.length; i++) out[i] *= g;
  return out;
}

/** Formants (Hz) of a few vowels of a man's voice. */
const VOWELS = {
  a: [730, 1090, 2440, 3400],
  i: [270, 2290, 3010, 3600],
  u: [300, 870, 2240, 3300],
  e: [530, 1840, 2480, 3500],
  o: [570, 840, 2410, 3300],
};

/**
 * Hissing sounds before a vowel: where the noise sits, how long it lasts and
 * how loud it is against the vowel. `t` is a short burst and then breath, the
 * others are steady.
 */
const ONSETS = {
  s: { hz: 6500, bw: 2500, seconds: 0.12, db: -12 },
  sh: { hz: 3000, bw: 1500, seconds: 0.12, db: -10 },
  f: { hz: 8000, bw: 6000, seconds: 0.1, db: -22 },
  t: { hz: 4500, bw: 3000, seconds: 0.05, db: -12, burst: 0.012 },
};

/**
 * One syllable: an optional hissing onset (`s`, `sh`, `f`, `t`), then voiced
 * sound gliding from one vowel to another while the pitch moves from `f0[0]`
 * to `f0[1]` Hz. Returns the samples and where the voiced part starts.
 *
 * The voice is a pulse train with a little jitter, tilted like a glottal
 * source and shaped by four formant resonances, with some breath mixed in. It
 * has what a voice detector listens for (harmonics of a moving pitch under a
 * formant envelope) and none of the detail of a real voice.
 */
function syllable({ onset = null, vowels = ['a', 'a'], f0 = [120, 100], seconds = 0.3, seed = 5 }) {
  const rnd = random(seed);
  const head = onset ? ONSETS[onset] : null;
  const lead = head ? samples(head.seconds) : 0;
  const body = samples(seconds);
  const out = new Float32Array(lead + body);
  const [from, to] = vowels.map((v) => VOWELS[v]);
  const formants = from.map((hz, k) => resonator(hz, 70 + 40 * k));

  // The vowel.
  let phase = 0;
  let tilt = 0;
  let tilt2 = 0;
  for (let i = 0; i < body; i++) {
    const x = i / body;
    if (i % 48 === 0) formants.forEach((f, k) => f.tune(from[k] + (to[k] - from[k]) * x, 70 + 40 * k));
    const hz = (f0[0] + (f0[1] - f0[0]) * x) * (1 + 0.01 * rnd());
    phase += hz / RATE;
    let pulse = 0;
    if (phase >= 1) {
      phase -= 1;
      pulse = 1;
    }
    // Two gentle low-passes: a glottal pulse has less and less above a few hundred hertz.
    tilt = 0.9 * tilt + pulse + 0.004 * rnd();
    tilt2 = 0.9 * tilt2 + tilt;
    let y = 0;
    for (let k = 0; k < formants.length; k++) y += formants[k](tilt2) / (1 + k);
    // Rise within 20 ms, fall within 60 ms.
    const envelope = Math.min(1, i / samples(0.02), (body - i) / samples(0.06));
    out[lead + i] = y * envelope;
  }
  let sum = 0;
  for (let i = lead; i < out.length; i++) sum += out[i] * out[i];
  const vowelRms = Math.sqrt(sum / body) || 1;

  // The hiss before it, scaled against the vowel.
  if (head) {
    const band = resonator(head.hz, head.bw);
    const hiss = new Float32Array(lead);
    for (let i = 0; i < lead; i++) {
      const steady = Math.min(1, i / samples(0.01), (lead - i) / samples(0.01));
      const envelope = head.burst ? Math.max(Math.exp(-i / samples(head.burst)), 0.3 * steady) : steady;
      hiss[i] = band(rnd()) * envelope;
    }
    let hsum = 0;
    for (const x of hiss) hsum += x * x;
    const g = (vowelRms * gain(head.db)) / (Math.sqrt(hsum / lead) || 1);
    for (let i = 0; i < lead; i++) out[i] = hiss[i] * g;
  }
  return { samples: out, voicedAt: lead / RATE };
}

/** What `sentence` says: syllables and the pauses (seconds) before each. */
const WORDS = [
  { pause: 0.4, onset: null, vowels: ['a', 'i'], f0: [125, 110], seconds: 0.32 },
  { pause: 0.05, onset: 's', vowels: ['i', 'e'], f0: [118, 104], seconds: 0.28 },
  { pause: 0.35, onset: 't', vowels: ['a', 'o'], f0: [130, 100], seconds: 0.3 },
  { pause: 0.08, onset: null, vowels: ['o', 'u'], f0: [108, 96], seconds: 0.26 },
  { pause: 0.45, onset: 'sh', vowels: ['u', 'a'], f0: [122, 112], seconds: 0.3 },
  { pause: 0.06, onset: 'f', vowels: ['e', 'i'], f0: [116, 98], seconds: 0.34 },
  { pause: 0.5, onset: 's', vowels: ['o', 'a'], f0: [128, 102], seconds: 0.3 },
  { pause: 0.07, onset: 't', vowels: ['i', 'a'], f0: [112, 94], seconds: 0.36 },
];

/**
 * A few seconds of speech-like sound at an active level of `db` dBFS: eight
 * syllables in four groups with pauses between, most of them starting with a
 * hiss. `pitch` scales the pitch (1 is a man's voice) and `pauses` the pauses.
 * Returns the samples and, for every syllable, where it starts (`at`), where
 * its voiced part starts (`voicedAt`), where it ends and what its onset is.
 */
export function sentence(db, pitch = 1, pauses = 1) {
  const parts = [];
  const marks = [];
  let at = 0;
  WORDS.forEach((w, n) => {
    parts.push(silence(w.pause * pauses));
    at += samples(w.pause * pauses) / RATE;
    const s = syllable({ ...w, f0: w.f0.map((hz) => hz * pitch), seed: 11 + n });
    marks.push({ onset: w.onset, at, voicedAt: at + s.voicedAt, end: at + s.samples.length / RATE });
    parts.push(s.samples);
    at += s.samples.length / RATE;
  });
  parts.push(silence(0.6 * pauses));
  return { samples: activeLevelAt(join(...parts), db), marks };
}

/** `a` as a 16-bit WAV file. */
export function wav(a) {
  const out = Buffer.alloc(44 + a.length * 2);
  out.write('RIFF', 0);
  out.writeUInt32LE(36 + a.length * 2, 4);
  out.write('WAVEfmt ', 8);
  out.writeUInt32LE(16, 16);
  out.writeUInt16LE(1, 20);
  out.writeUInt16LE(1, 22);
  out.writeUInt32LE(RATE, 24);
  out.writeUInt32LE(RATE * 2, 28);
  out.writeUInt16LE(2, 32);
  out.writeUInt16LE(16, 34);
  out.write('data', 36);
  out.writeUInt32LE(a.length * 2, 40);
  for (let i = 0; i < a.length; i++) {
    out.writeInt16LE(Math.round(32767 * Math.max(-1, Math.min(1, a[i]))), 44 + i * 2);
  }
  return out;
}
