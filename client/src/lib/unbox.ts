// Opening a case, and fusing ten items into one: when what happens, and how it sounds. The picture and the sound
// are both laid out from one plan before anything moves, so that a tick falls on the tile it
// belongs to. The sounds are made here, from tones and noise; there is no file.

import { TIERS, type Item, type Tier } from './skin';

/** Seconds, from the press of the button. */
export const JOLT = 0.55;
export const ROLL = 6.2;
/** Nothing, between the last tick and what was in the case: the held breath. */
export const HOLD = 0.42;

/** How far along the strip is, 0 to 1, at a share `u` of the roll: fast, then long in coming to rest. */
export const ease = (u: number) => 1 - Math.pow(1 - Math.min(1, Math.max(0, u)), 4);

export interface Plan {
  /** The strip, left to right; the one that was in the case is `tiles[won]`. */
  tiles: Item[];
  won: number;
  /** How far the strip travels, in widths of a tile: to somewhere on the tile that was won. */
  travel: number;
  /** When each tile's edge passes the mark, in seconds from the start of the roll, and that tile's tier. */
  ticks: { at: number; tier: Tier }[];
}

/** The strip is thrown by the same odds as the case, and the picture that was won is put in its place. */
export function plan(wonItem: Item, filler: () => Item, next: () => number): Plan {
  const won = 44;
  const tiles = Array.from({ length: won + 5 }, (_, i) => (i === won ? wonItem : filler()));
  // It comes to rest anywhere on the tile but its edges; where says nothing about what was near.
  const travel = won + 0.15 + next() * 0.7;
  const ticks = [];
  for (let edge = 1; edge <= Math.floor(travel); edge++) {
    ticks.push({ at: (1 - Math.pow(1 - edge / travel, 1 / 4)) * ROLL, tier: tiles[edge].tier });
  }
  return { tiles, won, travel, ticks };
}

// How it is meant to sound: like wood, a drum and a bowl beside a fire, and never shrill. A
// note that lasts is a plain tone and lies no higher than the G above middle C, 392 Hz; the
// one thing that lasts above it is the C over that, softly, as the octave of a lower note
// and once as the top of the rarest chord. What is higher still is the knock of something
// being struck, and is gone within a fifth of a second. A rarer picture is not sharper than
// a common one: it is deeper, longer, fuller, and in a larger room. Whatever goes by tier
// below is a list from the commonest to the rarest, as `TIERS` is, and nothing here knows a
// tier by its name.

/** The notes everything is tuned to: the chord of C, and nothing between its notes, which would rub. */
const [C2, G2, C3, G3, C4, E4, G4, C5] = [65.41, 98.0, 130.81, 196.0, 261.63, 329.63, 392.0, 523.25];

/**
 * Mallets on wood: seconds after the knock, the note, and how hard. Rolled upwards, as a chord
 * is on a marimba. Only the rarest is rolled all the way to the keynote at the top: that is
 * what an ending sounds like, and the others stop short of it.
 */
const STRIKES: [number, number, number][][] = [
  [[0, C3, 0.16], [0, C4, 0.26]],
  [[0, C3, 0.15], [0, C4, 0.24], [0.12, G4, 0.22]],
  [[0.02, C3, 0.2], [0.065, G3, 0.19], [0.11, C4, 0.2], [0.155, E4, 0.2], [0.2, G4, 0.2]],
  [[0.02, C4, 0.18], [0.1, E4, 0.17], [0.18, G4, 0.17], [0.76, G3, 0.09], [0.86, C4, 0.1], [0.96, E4, 0.1]],
  [[0.02, C3, 0.18], [0.08, G3, 0.18], [0.14, C4, 0.22], [0.2, E4, 0.22], [0.26, G4, 0.2], [0.32, C5, 0.15]],
];
/** What the rarest tier's slow notes are drawn from. */
const STARS = [G3, C4, E4, G4, C4, E4, G4];
/** How long a mallet's note rings, and the room it is in: the time it is asked to fall by 60 dB in. */
const RING = [1.9, 2.3, 2.7, 2.8, 2.8];
const HALL = [1.0, 1.2, 1.6, 2.1, 2.6];
/**
 * The drum under the knock: its note, how hard, how long, and how far above its note the skin
 * starts. For the two commonest it is a log drum, on the note the mallets play, so that the two
 * do not growl against each other; from the middle tier on it is a skin an octave deeper.
 */
const DRUM: [number, number, number, number][] = [[C3, 0.3, 0.26, 1.6], [C3, 0.3, 0.32, 1.6], [C2, 0.4, 0.5, 2.4], [C2, 0.36, 0.7, 2.4], [C2, 0.34, 0.95, 2.4]];
/** Sparks of noise after the knock, for the two tiers above the commonest: there a fire crackles. */
const SPARKS = [0, 4, 9, 0, 0];

/** How loud everything is before the person's own volume: set so that the loudest opening stays under the ceiling. */
const LEVEL = 0.9;
/** The strip and its ticks against the rest, and what was in the case, by tier. */
const STRIP = 1.6;
const PRIZE = [1, 1, 0.94, 1.06, 1];
/** A ceiling: what stays under 0.8 passes untouched, what is louder is bent towards 1 and never cut off square. */
const CEILING = Float32Array.from({ length: 1025 }, (_, i) => {
  const x = i / 512 - 1;
  const over = Math.abs(x) - 0.8;
  return over <= 0 ? x : Math.sign(x) * (0.8 + 0.2 * Math.tanh(over / 0.2));
});

/** Numbers from -1 to 1 that follow from the seed alone (xorshift). */
function noise(seed: number): () => number {
  let x = seed | 0 || 1;
  return () => {
    x ^= x << 13;
    x ^= x >>> 17;
    x ^= x << 5;
    return ((x >>> 0) / 0xffffffff) * 2 - 1;
  };
}

/** A number that follows from a text (FNV-1a). */
function hash(text: string): number {
  let h = 2166136261;
  for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 16777619);
  return h >>> 0;
}

/**
 * A room, as what it gives back to one clap: noise that dies away evenly, by 60 dB in about
 * four fifths of `seconds`. There is no single echo in it to be heard. The high part goes
 * first, as in a room with wood and cloth in it, and the low part is left out, so that a drum
 * does not turn the room to mud. The two ears are given different noise: the room is around,
 * what is struck is in front.
 */
function room(ctx: BaseAudioContext, seconds: number): AudioBuffer {
  const rate = ctx.sampleRate;
  const n = Math.floor(rate * seconds);
  const buffer = ctx.createBuffer(2, n, rate);
  const low = 1 - Math.exp((-2 * Math.PI * 180) / rate);
  const fade = Math.exp(-6.91 / n);
  const soft = Math.floor(rate * 0.008);
  for (let c = 0; c < 2; c++) {
    const data = buffer.getChannelData(c);
    const next = noise(0x51f15e3 + c * 0x9e3779b);
    let a = 0;
    let b = 0;
    let under = 0;
    let level = 1;
    let given = 0;
    let k = 0;
    for (let i = 0; i < n; i++) {
      // Twice held back towards the last value, more and more as it fades: that is the dulling.
      if (i % 64 === 0) k = 1 - Math.exp((-2 * Math.PI * (500 + 2200 * Math.exp(-i / (n * 0.18)))) / rate);
      a += (next() - a) * k;
      b += (a - b) * k;
      under += (b - under) * low;
      data[i] = (b - under) * level;
      given += level * level;
      level *= fade;
    }
    // It does not begin at once, which would be an echo of its own; and it is as loud as what
    // went in, for the tones that pass (the noise is even, so a third of full).
    const scale = 1 / Math.sqrt(given / 3);
    for (let i = 0; i < n; i++) data[i] *= scale * Math.min(1, i / soft);
  }
  return buffer;
}

/** What every opening on one context shares, made once: the noise, and the rooms by their length. */
const stock = new WeakMap<BaseAudioContext, { hiss: AudioBuffer; rooms: Map<number, AudioBuffer> }>();

/** What everything here is struck, blown and rung with, on `ctx` from `t0` on, at `volume`. */
function bench(ctx: BaseAudioContext, t0: number, volume: number) {
  let made = stock.get(ctx);
  if (!made) {
    const hiss = ctx.createBuffer(1, ctx.sampleRate * 2, ctx.sampleRate);
    const data = hiss.getChannelData(0);
    const next = noise(0x2f6e2b1);
    for (let i = 0; i < data.length; i++) data[i] = next();
    made = { hiss, rooms: new Map() };
    stock.set(ctx, made);
  }
  const { hiss, rooms } = made;

  // No compressor: browsers build theirs differently, and one that squeezes a knock takes the
  // knock out of it. The levels are set by measuring instead, and the ceiling is only there
  // for what was not foreseen.
  const out = ctx.createGain();
  out.gain.value = LEVEL;
  const ceiling = ctx.createWaveShaper();
  ceiling.curve = CEILING;
  const master = ctx.createGain();
  master.gain.value = volume;
  out.connect(ceiling).connect(master).connect(ctx.destination);

  const spaces: [ConvolverNode, number][] = [];
  const space = (seconds: number, to: AudioNode) => {
    const echo = ctx.createConvolver();
    echo.normalize = false;
    echo.connect(to);
    spaces.push([echo, seconds]);
    return echo;
  };
  // A share of a sound, sent somewhere; one node for all that send the same share to the same place.
  const shares = new Map<AudioNode, Map<number, GainNode>>();
  const send = (to: AudioNode, share: number) => {
    const known = shares.get(to) ?? new Map<number, GainNode>();
    shares.set(to, known);
    let g = known.get(share);
    if (!g) {
      g = ctx.createGain();
      g.gain.value = share;
      g.connect(to);
      known.set(share, g);
    }
    return g;
  };

  interface Shape {
    type?: OscillatorType;
    /** The pitch it starts at, before it falls to its own within `fall` seconds: a skin that was struck. */
    from?: number;
    fall?: number;
    /** Seconds until it is at its loudest: short for wood on wood, longer for felt. */
    attack?: number;
  }
  const tone = (at: number, hz: number, peak: number, decay: number, to: AudioNode[] = [out], shape: Shape = {}) => {
    const o = ctx.createOscillator();
    const g = ctx.createGain();
    o.type = shape.type ?? 'sine';
    o.frequency.setValueAtTime(shape.from ?? hz, at);
    if (shape.from) o.frequency.exponentialRampToValueAtTime(hz, at + (shape.fall ?? decay));
    g.gain.setValueAtTime(0, at);
    g.gain.linearRampToValueAtTime(peak, at + (shape.attack ?? 0.004));
    g.gain.exponentialRampToValueAtTime(0.0001, at + decay);
    o.connect(g);
    for (const node of to) g.connect(node);
    o.start(at);
    o.stop(at + decay + 0.05);
  };
  // Which piece of the noise is played follows from when in the opening it is, not from the clock.
  const piece = (at: number) => (Math.abs(at - t0) * 0.37 + 0.05) % 1.8;
  const burst = (at: number, hz: number, q: number, peak: number, decay: number, type: BiquadFilterType = 'bandpass', to: AudioNode[] = [out]) => {
    const n = ctx.createBufferSource();
    n.buffer = hiss;
    n.loop = true;
    const f = ctx.createBiquadFilter();
    f.type = type;
    f.frequency.value = hz;
    f.Q.value = q;
    const g = ctx.createGain();
    g.gain.setValueAtTime(peak, at);
    g.gain.exponentialRampToValueAtTime(0.0001, at + decay);
    n.connect(f).connect(g);
    for (const node of to) g.connect(node);
    n.start(at, piece(at));
    n.stop(at + decay + 0.02);
  };
  /** Noise that swells for `rise` seconds and sinks for `fade`, through a band that moves over three pitches: air, a breath, a fire catching. */
  const swell = (at: number, rise: number, peak: number, fade: number, hz: [number, number, number], q: number, to: AudioNode[]) => {
    const n = ctx.createBufferSource();
    n.buffer = hiss;
    n.loop = true;
    const f = ctx.createBiquadFilter();
    f.type = 'bandpass';
    f.Q.value = q;
    f.frequency.setValueAtTime(hz[0], at);
    f.frequency.exponentialRampToValueAtTime(hz[1], at + rise);
    f.frequency.exponentialRampToValueAtTime(hz[2], at + rise + fade);
    // The band lets a little of everything above it through, and air that hisses is not wanted.
    const dull = ctx.createBiquadFilter();
    dull.frequency.value = 1500;
    const g = ctx.createGain();
    g.gain.setValueAtTime(0.0001, at);
    g.gain.exponentialRampToValueAtTime(peak, at + rise);
    g.gain.exponentialRampToValueAtTime(0.0001, at + rise + fade);
    n.connect(f).connect(dull).connect(g);
    for (const node of to) g.connect(node);
    n.start(at, piece(at));
    n.stop(at + rise + fade + 0.02);
  };

  // The rooms take longer to put up than all the rest, and whoever called starts the picture
  // when this returns: on a context that plays they are put up just after, so that the sound
  // does not run ahead of the picture. A context that renders to a file has no just after.
  const build = () => {
    for (const [echo, seconds] of spaces) {
      if (!rooms.has(seconds)) rooms.set(seconds, room(ctx, seconds));
      echo.buffer = rooms.get(seconds)!;
    }
  };
  const finish = () => {
    if (typeof OfflineAudioContext !== 'undefined' && ctx instanceof OfflineAudioContext) build();
    else queueMicrotask(build);
  };
  /** Cuts off all that is still to come, without a click. */
  const hush = () => {
    master.gain.setTargetAtTime(0, ctx.currentTime, 0.02);
    setTimeout(() => master.disconnect(), 200);
  };
  return { ctx, out, space, send, tone, burst, swell, hiss, finish, hush };
}
type Bench = ReturnType<typeof bench>;

/**
 * Lays the whole sound of an opening onto `ctx`, starting at `t0`: the latch, the strip running
 * past, its ticks, the silence, and what was in the case. Works on a context that plays and on
 * one that renders to a file. With `motion` off, only what was in the case is heard.
 *
 * It is written in the order it is heard: laying it all out takes a moment, and what sounds
 * first must be there first.
 */
export function sound(ctx: BaseAudioContext, t0: number, p: Plan, volume: number, motion = true): void {
  const item = p.tiles[p.won];
  const b = bench(ctx, t0, volume);
  const { out, space, send, tone, burst, hiss } = b;

  let reveal = t0;
  if (motion) {
    // The case and the strip are small things close by: a small room, the same for every opening.
    const box = space(0.55, out);
    const near = (share: number) => send(box, share);

    // The latch: two clicks of wood, the second lower. Then the lid: a knock with a hollow in it.
    // They step down to the note the strip will hum on, so that all of it leads one way.
    for (const [after, hz, peak] of [[0.02, C5, 0.26], [0.16, G4, 0.3]]) {
      burst(t0 + after, 1800, 1.5, 0.1, 0.012);
      tone(t0 + after, hz, peak, 0.045, [out, near(0.3)], { type: 'triangle' });
      tone(t0 + after, hz * 2.7, peak * 0.2, 0.02);
    }
    const lid = t0 + JOLT - 0.12;
    tone(lid, 58, 0.5, 0.24, [out], { from: 150, fall: 0.07 });
    tone(lid, G3, 0.2, 0.1, [out, near(0.3)]);
    tone(lid, 318, 0.08, 0.06);
    burst(lid, 650, 0.8, 0.34, 0.1, 'lowpass', [out, near(0.3)]);

    // The strip running past: air, loud and bright while it is fast.
    const start = t0 + JOLT;
    const strip = send(out, STRIP);
    const air = ctx.createBufferSource();
    air.buffer = hiss;
    air.loop = true;
    const band = ctx.createBiquadFilter();
    band.type = 'bandpass';
    band.Q.value = 0.7;
    const airGain = ctx.createGain();
    const steps = 64;
    const loud = new Float32Array(steps);
    const bright = new Float32Array(steps);
    for (let i = 0; i < steps; i++) {
      const speed = Math.pow(1 - i / (steps - 1), 3);
      loud[i] = 0.13 * speed;
      bright[i] = 180 + 700 * speed;
    }
    airGain.gain.setValueCurveAtTime(loud, start, ROLL);
    band.frequency.setValueCurveAtTime(bright, start, ROLL);
    air.connect(band).connect(airGain).connect(strip);
    air.start(start);
    air.stop(start + ROLL + 0.05);

    // A tick for every tile that passes the mark: a click with a pitch. The pitch falls as the
    // strip slows. No two are quite alike, as no two teeth of a ratchet are. The further apart
    // they come, the more each one weighs: a low knock under it, and more of the room after it.
    // A rare tile rings a little as it goes by.
    const vary = noise(hash(item.seed) ^ Math.round(p.travel * 1e6));
    p.ticks.forEach((tick, i) => {
      const at = start + tick.at;
      const slow = tick.at / ROLL;
      const gap = tick.at - (i ? p.ticks[i - 1].at : 0);
      const heavy = Math.round(Math.min(1, Math.max(0, (gap - 0.1) / 0.4)) * 4) / 4;
      const tune = 1 + vary() * 0.02;
      const hit = 1 + vary() * 0.1;
      // While they come thick, the click of each is held back a little: together they would hiss.
      const thick = Math.min(1, 0.5 + (gap - 0.035) * 10);
      const passing = TIERS.indexOf(tick.tier);
      burst(at, (3400 - 900 * slow) * tune, 5, 0.34 * hit * thick, 0.018, 'bandpass', [strip]);
      tone(at, (1250 - 380 * slow) * tune, (0.16 + 0.05 * Math.min(1, slow * 1.4)) * hit, 0.03 + 0.05 * slow, heavy ? [strip, near(0.3 * heavy)] : [strip], { type: 'triangle' });
      if (heavy) tone(at, 120, 0.25 * heavy, 0.07 + 0.03 * heavy, [strip], { from: 190 });
      if (passing >= 2) {
        tone(at, [E4, G4, C4][passing - 2], 0.05 + 0.02 * passing, 0.3, [send(out, 0.3), near(0.5)], { attack: 0.006 });
        if (passing === 4) tone(at, G4, 0.09, 0.3, [send(out, 0.3), near(0.5)], { attack: 0.006 });
      }
    });

    // While the strip creeps to rest, a low note under it that grows: the fifth below the chord
    // that is to come, which asks for it. It is gone before the strip stands, and then nothing.
    const hum = ctx.createGain();
    const grow = Float32Array.from({ length: 32 }, (_, i) => Math.pow(i / 31, 2));
    hum.gain.setValueCurveAtTime(grow, start + ROLL * 0.3, ROLL * 0.7 - 0.7);
    hum.gain.setTargetAtTime(0, start + ROLL - 0.699, 0.12);
    hum.connect(out);
    hum.connect(near(0.5));
    for (const [hz, level] of [[G2, 0.032], [G3, 0.018], [G3 + 0.7, 0.012]]) {
      const o = ctx.createOscillator();
      o.frequency.value = hz;
      o.connect(send(hum, level));
      o.start(start + ROLL * 0.3);
      o.stop(start + ROLL + 0.3);
    }
    reveal = start + ROLL + HOLD;
  }
  prize(b, reveal, item, motion);
  b.finish();
}

/** What was in the case, or what ten were fused into, shown at `reveal`. It is in a room of its own, larger the rarer the picture. */
function prize({ ctx, out, space, send, tone, burst, swell }: Bench, reveal: number, item: Item, motion: boolean): void {
  const rank = TIERS.indexOf(item.tier);
  const stage = send(out, PRIZE[rank]);
  const hall = space(HALL[rank], stage);
  const wet = (share: number) => send(hall, share);
  const dice = noise(hash(item.seed));

  // From the middle tier on, a breath is drawn just before: the last of the silence leans in.
  if (motion && rank >= 2) swell(reveal - 0.34, 0.34, 0.06 + 0.03 * rank, 0.03, [220, 520, 520], 0.9, [stage, wet(0.3)]);

  // Everyone gets a knock on wood and a drum. The knock is a little noise and two short tones,
  // the highest thing in what follows; it has to be heard through more the more there is.
  const knock = 1 + 0.2 * rank;
  burst(reveal, 1400, 2.5, 0.5 * knock, 0.014, 'bandpass', [stage, wet(0.2)]);
  tone(reveal, C5, 0.26 * knock, 0.06, [stage, wet(0.2)], { attack: 0.002 });
  tone(reveal, 2 * C5, 0.17 * knock, 0.025, [stage], { attack: 0.002 });
  // The drum is deeper and longer the rarer the picture, and is kept out of the room. Its skin
  // swells a moment after the wood has spoken, so that the two do not add up to one spike.
  const [deep, boom, long, above] = DRUM[rank];
  tone(reveal, deep, boom, long, [stage], { from: deep * above, fall: 0.05, attack: 0.008 });
  // The same an octave up, for loudspeakers too small for the drum itself.
  tone(reveal, deep * 2, boom * 0.45, long * 0.6, [stage], { from: deep * 2 * Math.sqrt(above), fall: 0.04, attack: 0.008 });
  burst(reveal, 480 + 40 * rank, 0.8, 0.14 + 0.02 * rank, 0.09, 'lowpass', [stage]);

  // A note struck with a soft mallet. In the chord, a lower note has its octave sounding along,
  // softly and not for as long: a bare low tone is dull rather than warm, and a small
  // loudspeaker gives little of it. For a moment it also has the note two octaves up, as a bar
  // of wood does. The slow notes of the rarest are bare, and come from left and right.
  const sides = new Map<number, AudioNode>([[0, stage]]);
  const side = (pan: number) => {
    let node = sides.get(pan);
    if (!node) {
      const panner = ctx.createStereoPanner();
      panner.pan.value = pan;
      panner.connect(stage);
      sides.set(pan, (node = panner));
    }
    return node;
  };
  const mallet = (at: number, hz: number, peak: number, ring: number, pan = 0) => {
    tone(at, hz, peak, ring, [side(pan), wet(0.2 + 0.04 * rank)], { attack: 0.006 });
    // Over a higher note either would be a high note of its own.
    if (hz > C4 || pan) return;
    tone(at, hz * 2, peak * 0.14, ring * 0.5, [stage], { attack: 0.006 });
    tone(at, hz * 4, peak * 0.1, Math.min(0.2, ring * 0.15), [stage], { attack: 0.003 });
  };
  for (const [after, hz, peak] of STRIKES[rank]) mallet(reveal + after, hz, peak, RING[rank]);

  // A bowl, struck: each of its tones is two a little apart, so that it swells and sinks slowly
  // and each at its own pace. That wavering is what the two rarest have for themselves. The
  // upper tones are what a small loudspeaker gives of it; the higher bowl is left without its
  // third, which would be the one high note in all of this.
  const bowl = (at: number, hz: number, peak: number, ring: number, tones: number) => {
    for (const [n, level, life, apart] of [[1, 1, 1, 0.8], [2, 0.5, 0.6, 1.3], [3, 0.4, 0.45, 2.1]].slice(0, tones)) {
      const g = ctx.createGain();
      g.gain.setValueAtTime(0, at);
      g.gain.linearRampToValueAtTime(peak * level, at + 0.025);
      g.gain.exponentialRampToValueAtTime(0.0001, at + ring * life);
      g.connect(stage);
      g.connect(wet(0.3));
      for (const second of [false, true]) {
        const o = ctx.createOscillator();
        o.frequency.value = hz * n + (second ? apart : 0);
        o.connect(second ? send(g, 0.35) : g);
        // The lowest tone's second half starts against the first: the bowl is not at its
        // fullest when struck, with the drum, but opens after it.
        o.start(at + (second && n === 1 ? 0.5 / hz : 0));
        o.stop(at + ring * life + 0.05);
      }
    }
  };
  if (rank >= 3) {
    bowl(reveal, C3, 0.19, 1.2 + rank, 3);
    bowl(reveal + 0.03, G3, 0.13, rank, 2);
  }

  // Air after the knock: a small fire for the second tier and one that catches for the middle
  // one, a slow breath of wind for the next, and for the rarest the fire again, larger.
  if (rank === 1) swell(reveal, 0.06, 0.08, 0.7, [280, 480, 240], 0.7, [send(stage, 0.6), wet(0.3)]);
  if (rank === 2) swell(reveal, 0.08, 0.2, 1.0, [280, 600, 220], 0.7, [send(stage, 0.6), wet(0.4)]);
  if (rank === 3) swell(reveal, 0.35, 0.12, 1.8, [300, 520, 380], 1.2, [send(stage, 0.5), wet(0.5)]);
  if (rank === 4) swell(reveal, 0.1, 0.18, 1.6, [260, 560, 300], 0.8, [send(stage, 0.6), wet(0.5)]);

  for (let i = 0; i < SPARKS[rank]; i++) {
    // Most of them early, and none once the fire's own sound has gone: a spark alone in the
    // quiet would be taken for a fault.
    const at = reveal + 0.1 + Math.pow(Math.abs(dice()), 1.7) * (0.25 + 0.35 * rank);
    burst(at, 800 + Math.abs(dice()) * 1100, 3.5, 0.02 + Math.abs(dice()) * 0.05, 0.006 + Math.abs(dice()) * 0.01, 'bandpass', [stage, wet(0.25)]);
  }

  // The rarest: after the chord, single notes one by one, slower and softer as they go, as
  // stars come out. They are the chord's own notes from its middle; nothing here is high.
  // Which notes follows from the picture, so each has a tune of its own; the last comes home.
  if (rank === 4) {
    let last = 0;
    for (let i = 0; i < 14; i++) {
      let hz = STARS[Math.floor(Math.abs(dice()) * STARS.length) % STARS.length];
      if (hz === last) hz = STARS[(STARS.indexOf(hz) + 1) % STARS.length];
      if (i === 13) hz = C4;
      last = hz;
      const at = reveal + 0.5 + 2.6 * Math.pow(i / 13, 1.4) + dice() * 0.02;
      const pan = [-0.5, 0.3, -0.3, 0.5][i % 4];
      mallet(at, hz, 0.15 - 0.006 * i, 1.4, pan);
      if (i === 13) mallet(at, C3, 0.05, 1.4, pan);
    }
  }
}

/**
 * Seconds that what is fused takes to run together, and the silence before it is struck into
 * its new colour, by the tier of what comes of it: the rarer, the longer it is waited for.
 */
export const melt = (rank: number) => 1.15 + 0.12 * rank;
export const hush = (rank: number) => 0.28 + 0.05 * rank;

/** What the pieces sound, in the order they are laid down: up through the chord, two on a note at most. */
const LADDER = [C3, C3, G3, G3, C4, C4, E4, E4, G4, G4];

/**
 * A piece laid into the crucible, the `n`th (from 0) of `of`, or taken out of it again: wood on
 * wood, a step higher with every one. The last is answered by the fifth below it and a drum: it
 * is ready.
 */
export function laid(ctx: BaseAudioContext, n: number, of: number, volume: number, out_ = false): void {
  const at = ctx.currentTime + 0.005;
  const { out, space, send, tone, burst, finish } = bench(ctx, at, volume);
  const near = send(space(0.55, out), 0.35);
  const hz = LADDER[Math.min(LADDER.length - 1, Math.floor((n / Math.max(1, of)) * LADDER.length))];
  burst(at, out_ ? 900 : 1700, 2, out_ ? 0.08 : 0.16, 0.014, 'bandpass', [out, near]);
  tone(at, out_ ? hz / 2 : hz, out_ ? 0.12 : 0.18, out_ ? 0.16 : 0.34, [out, near], { attack: 0.004 });
  if (!out_ && n + 1 >= of) {
    tone(at + 0.12, C3, 0.2, 0.9, [out, near], { attack: 0.008 });
    tone(at + 0.12, G3, 0.12, 0.9, [out, near], { attack: 0.008 });
    tone(at + 0.12, C2, 0.26, 0.4, [out], { from: C2 * 2, fall: 0.05, attack: 0.008 });
  }
  finish();
}

/**
 * Fusing, from the server's answer on: the pieces run together, each a note of a chord that
 * climbs and closes up, over a fire that draws breath; nothing; and what came of it, as at the
 * opening of a case. Gives back what cuts it off. With `motion` off only the last is heard.
 */
export function fusing(ctx: BaseAudioContext, t0: number, item: Item, of: number, volume: number, motion = true): () => void {
  const b = bench(ctx, t0, volume);
  const rank = TIERS.indexOf(item.tier);
  let reveal = t0;
  if (motion) {
    const { out, space, send, tone, burst, swell } = b;
    const near = send(space(0.55, out), 0.4);
    const long = melt(rank);
    // The fire takes hold: air that rises until all of it is one, and is cut off there.
    swell(t0, long - 0.04, 0.34, 0.05, [170, 760, 500], 0.8, [out, near]);
    // Under it the fifth below the chord that is to come, as while the strip of a case creeps to rest.
    tone(t0, G2, 0.16, long + 0.02, [out], { attack: long * 0.85 });
    tone(t0, G3, 0.07, long + 0.02, [out, near], { attack: long * 0.85 });
    // Each piece as it goes in, closer and closer.
    const vary = noise(hash(item.seed));
    for (let i = 0; i < of; i++) {
      const at = t0 + 0.06 + (long - 0.2) * Math.pow(i / of, 0.72);
      const hz = LADDER[Math.min(LADDER.length - 1, Math.floor((i / of) * LADDER.length))];
      burst(at, 1500 + vary() * 250, 2, 0.13, 0.012, 'bandpass', [out, near]);
      tone(at, hz, 0.15, 0.3, [out, near], { attack: 0.004 });
    }
    reveal = t0 + long + hush(rank);
  }
  // No breath before it here: the silence is a silence.
  prize(b, reveal, item, false);
  b.finish();
  return b.hush;
}

/** How long the whole thing is heard, in seconds. */
export const length = (tier: Tier, motion = true) => (motion ? JOLT + ROLL + HOLD : 0) + [1.6, 2.0, 2.6, 3.6, 5.0][TIERS.indexOf(tier)];
