// The sounds a game may ask for, made as the native host makes them
// (`native/crates/game/src/sound.rs`): a few decaying tones and a little
// noise, 48 kHz, mono, each in a few variants a little higher or lower, so
// that a run of them does not sound like one sound repeated. A game names
// one and how loud; it sends no sound of its own. Played here only, never
// into a call.

import type { Sound, SoundKind } from './runtime.ts';
import { playOn } from '../devices.ts';

export const RATE = 48_000;
export const VARIANTS = 4;

interface Ring {
  hz: number;
  amp: number;
  /** Seconds after which it is down to a third. */
  decay: number;
}

const KIND_NUMBER: Record<SoundKind, number> = {
  ball: 1,
  cushion: 2,
  pocket: 3,
  cue: 4,
  cascade: 5,
  'fuse-chime': 6,
  'heavy-blast': 7,
  'drone-motor': 8,
  flyover: 9,
};

/** A small fixed generator: the same sounds on every run. From -1 to 1. */
function noise(seed: number): () => number {
  let x = seed >>> 0;
  return () => {
    x = (x ^ (x << 13)) >>> 0;
    x = (x ^ (x >>> 17)) >>> 0;
    x = (x ^ (x << 5)) >>> 0;
    return (x / 0xffffffff) * 2 - 1;
  };
}

/** `seconds` of decaying tones, each after a ramp of half a millisecond. */
function rings(seconds: number, pitch: number, list: Ring[]): Float32Array {
  const n = Math.floor(seconds * RATE);
  const ramp = RATE * 0.0005;
  const out = new Float32Array(n);
  for (let i = 0; i < n; i++) {
    const t = i / RATE;
    const attack = Math.min(i / ramp, 1);
    let s = 0;
    for (const r of list) s += r.amp * Math.exp(-t / r.decay) * Math.sin(2 * Math.PI * r.hz * pitch * t);
    out[i] = s * attack;
  }
  return out;
}

/** Adds a burst of noise at the start, smoothed by `bright` (1: as it is, near 0: dull). */
function burst(out: Float32Array, next: () => number, amp: number, decay: number, bright: number): void {
  let smooth = 0;
  const k = Math.min(1, Math.max(0.001, bright));
  for (let i = 0; i < out.length; i++) {
    const env = amp * Math.exp(-i / RATE / decay);
    if (env < 1e-4) break;
    smooth += (next() - smooth) * k;
    out[i] += env * smooth;
  }
}

/** One sound, variant `v`. */
export function make(kind: SoundKind, v: number): Float32Array {
  const pitch = 1 + (v - (VARIANTS - 1) / 2) * 0.03;
  const next = noise(0x9e3779b9 ^ (KIND_NUMBER[kind] << 8) ^ v);
  switch (kind) {
    case 'ball': {
      // Phenolic balls: bright, short, a little ring above 2 kHz.
      const out = rings(0.045, pitch, [
        { hz: 2650, amp: 0.3, decay: 0.006 },
        { hz: 4350, amp: 0.2, decay: 0.004 },
        { hz: 6900, amp: 0.1, decay: 0.0025 },
        { hz: 1300, amp: 0.08, decay: 0.008 },
      ]);
      burst(out, next, 0.25, 0.0008, 1);
      return out;
    }
    case 'cushion': {
      // Rubber under cloth: low and soft, a muffled attack.
      const out = rings(0.14, pitch, [
        { hz: 170, amp: 0.3, decay: 0.03 },
        { hz: 410, amp: 0.16, decay: 0.018 },
        { hz: 900, amp: 0.05, decay: 0.008 },
      ]);
      burst(out, next, 0.18, 0.006, 0.08);
      return out;
    }
    case 'pocket': {
      // A thud as it drops, then two smaller knocks as it rolls in.
      const out = rings(0.3, pitch, [
        { hz: 125, amp: 0.3, decay: 0.045 },
        { hz: 310, amp: 0.14, decay: 0.025 },
      ]);
      burst(out, next, 0.15, 0.01, 0.05);
      for (const [at, amp] of [
        [0.085, 0.45],
        [0.165, 0.25],
      ]) {
        const knock = rings(0.05, pitch, [
          { hz: 1150, amp: 0.2 * amp, decay: 0.006 },
          { hz: 240, amp: 0.25 * amp, decay: 0.015 },
        ]);
        const start = Math.floor(at * RATE);
        for (let i = 0; i < knock.length && start + i < out.length; i++) out[start + i] += knock[i];
      }
      return out;
    }
    case 'cascade': {
      const out = rings(0.26, pitch, [
        { hz: 190, amp: 0.30, decay: 0.034 },
        { hz: 810, amp: 0.18, decay: 0.017 },
      ]);
      for (const [at, gain] of [[0, 1], [2500, 0.75], [5100, 0.6]]) {
        burst(out.subarray(at), next, 0.34 * gain, 0.013, 0.85);
      }
      return out;
    }
    case 'fuse-chime':
      return rings(0.29, pitch, [
        { hz: 523.25, amp: 0.25, decay: 0.051 },
        { hz: 659.25, amp: 0.18, decay: 0.047 },
        { hz: 783.99, amp: 0.13, decay: 0.042 },
      ]);
    case 'drone-motor': {
      const out = rings(0.24, pitch, [
        { hz: 168, amp: 0.30, decay: 0.058 },
        { hz: 501, amp: 0.17, decay: 0.038 },
        { hz: 841, amp: 0.12, decay: 0.032 },
      ]);
      for (let i = 0; i < out.length; i++) out[i] *= 0.75 + 0.25 * Math.cos(i * 2 * Math.PI * 46 / RATE);
      return out;
    }
    case 'flyover': {
      const out = new Float32Array(Math.floor(RATE * 0.30));
      for (let i = 0; i < out.length; i++) {
        const t = i / RATE;
        const envelope = Math.min(t / 0.035, 1) * Math.exp(-t / 0.060);
        out[i] = 0.48 * envelope * Math.sin(2 * Math.PI * pitch * t * (690 - 760 * t));
      }
      burst(out, next, 0.19, 0.042, 0.31);
      return out;
    }
    case 'heavy-blast': {
      const out = rings(0.30, pitch, [
        { hz: 54, amp: 0.47, decay: 0.069 },
        { hz: 118, amp: 0.18, decay: 0.049 },
      ]);
      burst(out, next, 0.40, 0.038, 0.27);
      return out;
    }
    case 'cue': {
      // Leather on phenolic: duller than two balls, and shorter.
      const out = rings(0.04, pitch, [
        { hz: 1250, amp: 0.26, decay: 0.006 },
        { hz: 2300, amp: 0.12, decay: 0.004 },
        { hz: 520, amp: 0.1, decay: 0.01 },
      ]);
      burst(out, next, 0.15, 0.0015, 0.3);
      return out;
    }
  }
}

/** Plays a game's sounds while it is open; made when the game is opened by a click. */
export class GameSounds {
  private ctx: AudioContext | null = null;
  private buffers = new Map<SoundKind, AudioBuffer[]>();
  private played = 0;

  /** `sink`: the speakers chosen in the settings; empty for the system's default. */
  constructor(sink = '') {
    try {
      this.ctx = new AudioContext();
      void playOn(this.ctx, sink);
    } catch {
      this.ctx = null;
    }
  }

  play(sound: Sound): void {
    const ctx = this.ctx;
    if (!ctx) return;
    if (ctx.state === 'suspended') void ctx.resume();
    let list = this.buffers.get(sound.kind);
    if (!list) {
      list = Array.from({ length: VARIANTS }, (_, v) => {
        const pcm = make(sound.kind, v);
        const buffer = ctx.createBuffer(1, pcm.length, RATE);
        buffer.copyToChannel(pcm as Float32Array<ArrayBuffer>, 0);
        return buffer;
      });
      this.buffers.set(sound.kind, list);
    }
    this.played += 1;
    const source = ctx.createBufferSource();
    source.buffer = list[this.played % VARIANTS];
    const gain = ctx.createGain();
    gain.gain.value = Math.min(1000, Math.max(0, sound.volume)) / 1000;
    source.connect(gain).connect(ctx.destination);
    source.start();
  }

  close(): void {
    void this.ctx?.close().catch(() => {});
    this.ctx = null;
  }
}
