// PROTOTYPE. Opening a case: when what happens, and how it sounds. The picture and the sound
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

/** Notes of one chord, low to high; a rarer tier is given more of them. */
const CHORD = [130.81, 196.0, 261.63, 329.63, 392.0, 493.88, 587.33, 659.25];
const VOICES: Record<Tier, number[]> = {
  ash: [2],
  ember: [2, 4],
  flame: [1, 2, 3, 4],
  aurora: [1, 2, 3, 4, 5, 6],
  starlight: [0, 1, 2, 3, 4, 5, 6, 7],
};

/**
 * Lays the whole sound of an opening onto `ctx`, starting at `t0`: the latch, the strip running
 * past, its ticks, the silence, and what was in the case. Works on a context that plays and on
 * one that renders to a file.
 */
export function sound(ctx: BaseAudioContext, t0: number, p: Plan, volume: number, motion = true): void {
  const out = ctx.createDynamicsCompressor();
  const master = ctx.createGain();
  master.gain.value = volume;
  out.connect(master).connect(ctx.destination);

  // A little room: a tail that fades evenly, with no single echo to be heard in it. It is
  // noise that dies away, dulled, and every sound sent to `room` is spread over it.
  const room = ctx.createGain();
  room.gain.value = 0.55;
  const tail = ctx.createBuffer(1, Math.floor(ctx.sampleRate * 1.5), ctx.sampleRate);
  const fall = tail.getChannelData(0);
  let r = 0x51f15e3;
  let held = 0;
  for (let i = 0; i < fall.length; i++) {
    r ^= r << 13;
    r ^= r >>> 17;
    r ^= r << 5;
    // Held back towards the last value: the high part of the noise goes, more as it fades.
    held += (((r >>> 0) / 0xffffffff) * 2 - 1 - held) * 0.12;
    const t = i / ctx.sampleRate;
    fall[i] = held * Math.exp(-t / 0.32) * Math.min(1, t / 0.012);
  }
  const hall = ctx.createConvolver();
  hall.normalize = true;
  hall.buffer = tail;
  room.connect(hall).connect(out);

  const hiss = ctx.createBuffer(1, ctx.sampleRate, ctx.sampleRate);
  const data = hiss.getChannelData(0);
  let x = 0x2f6e2b1;
  for (let i = 0; i < data.length; i++) {
    x ^= x << 13;
    x ^= x >>> 17;
    x ^= x << 5;
    data[i] = ((x >>> 0) / 0xffffffff) * 2 - 1;
  }

  const tone = (at: number, hz: number, peak: number, decay: number, type: OscillatorType = 'sine', to: AudioNode = out, glide?: number) => {
    const o = ctx.createOscillator();
    const g = ctx.createGain();
    o.type = type;
    o.frequency.setValueAtTime(hz, at);
    if (glide) o.frequency.exponentialRampToValueAtTime(glide, at + decay);
    g.gain.setValueAtTime(0, at);
    g.gain.linearRampToValueAtTime(peak, at + 0.004);
    g.gain.exponentialRampToValueAtTime(0.0001, at + decay);
    o.connect(g).connect(to);
    o.start(at);
    o.stop(at + decay + 0.05);
  };
  const burst = (at: number, hz: number, q: number, peak: number, decay: number, type: BiquadFilterType = 'bandpass', to: AudioNode = out) => {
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
    n.connect(f).connect(g).connect(to);
    n.start(at, (at * 0.37) % 0.9);
    n.stop(at + decay + 0.02);
    return f;
  };

  let reveal = t0;
  if (motion) {
    // The latch: two clicks, then the lid, a low knock with wood in it.
    tone(t0 + 0.02, 620, 0.3, 0.04, 'triangle');
    tone(t0 + 0.16, 480, 0.35, 0.05, 'triangle');
    const lid = t0 + JOLT - 0.12;
    tone(lid, 150, 0.9, 0.22, 'sine', out, 48);
    burst(lid, 700, 0.8, 0.5, 0.11, 'lowpass');

    // The strip running past: air, loud and bright while it is fast.
    const start = t0 + JOLT;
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
    air.connect(band).connect(airGain).connect(out);
    air.start(start);
    air.stop(start + ROLL + 0.05);

    // A tick for every tile that passes the mark: a click with a pitch. The pitch falls as the
    // strip slows, and a rare tile rings a little as it goes by. The last ones stand alone.
    p.ticks.forEach((tick, i) => {
      const at = start + tick.at;
      const left = p.ticks.length - 1 - i;
      const slow = tick.at / ROLL;
      const rank = TIERS.indexOf(tick.tier);
      burst(at, 3400 - 900 * slow, 5, 0.34, 0.018);
      tone(at, 1250 - 380 * slow, 0.16 + 0.05 * Math.min(1, slow * 1.4), 0.03 + 0.05 * slow, 'triangle');
      if (rank >= 2) tone(at, CHORD[2 + rank], 0.05 + 0.02 * rank, 0.25, 'sine', room);
      if (left < 3) tone(at, 190, 0.3, 0.09, 'sine', out, 120);
    });
    reveal = start + ROLL + HOLD;
  }

  // What was in the case. Everyone gets a knock and a note; the rarer, the more notes, the
  // longer they ring, and from the middle tier on a rush of air before them and sparks after.
  const tier = p.tiles[p.won].tier;
  const rank = TIERS.indexOf(tier);
  const ring = 0.7 + rank * 0.55;
  tone(reveal, 110 - rank * 9, 0.55 + rank * 0.1, 0.3 + rank * 0.12, 'sine', out, 42);
  burst(reveal, 500 + rank * 220, 0.7, 0.2 + rank * 0.05, 0.14, 'lowpass');
  VOICES[tier].forEach((note, i) => {
    const at = reveal + i * (rank >= 3 ? 0.055 : 0.03);
    const peak = 0.2 / Math.sqrt(VOICES[tier].length);
    tone(at, CHORD[note], peak * 1.8, ring, 'sine');
    if (CHORD[note] < 300) tone(at, CHORD[note] * 2.003, peak * 0.3, ring * 0.6, 'sine', room);
    if (rank >= 2) tone(at, CHORD[note] * 0.997, peak, ring, 'sine', room);
  });
  if (rank >= 2) {
    const air = ctx.createGain();
    air.gain.setValueAtTime(0.0001, reveal);
    air.gain.exponentialRampToValueAtTime(0.16 + rank * 0.03, reveal + 0.07);
    air.gain.exponentialRampToValueAtTime(0.0001, reveal + 0.8 + rank * 0.2);
    burst(reveal, 700, 0.6, 1, 1.4 + rank * 0.2, 'bandpass', air);
    air.connect(room);
  }
  if (rank >= 3) {
    // Sparks: notes from the middle of the chord, thrown after it, soft as a struck bowl.
    let d = 0x9e3779b9 ^ p.tiles[p.won].seed.length;
    const count = rank === 4 ? 22 : 9;
    for (let i = 0; i < count; i++) {
      d = (Math.imul(d ^ (d >>> 15), 0x2c1b3c6d) + i) >>> 0;
      const at = reveal + 0.18 + (i / count) * (rank === 4 ? 2.1 : 1.1) + (d % 40) / 1000;
      tone(at, CHORD[2 + (d % 4)], 0.06, 0.9, 'sine', room);
    }
  }
}

/** How long the whole thing is heard, in seconds. */
export const length = (tier: Tier, motion = true) => (motion ? JOLT + ROLL + HOLD : 0) + 1.6 + TIERS.indexOf(tier) * 0.8;
