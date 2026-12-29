// The tones of voice: someone comes, goes, shares their screen or pokes, and one's own microphone
// and headphones go off and on. Each family has a sound of its own kind, to be told apart without
// looking: people are one short plain glide (up: came, down: left), a screen is a short note twice and a
// higher one that rings, a poke is a small bell struck twice, the microphone two dry knocks on
// wood, the headphones one long glide.
//
// What they are made of is in `data/tones.json`, which the native client and the Android app read
// too (`native/crates/audio/src/tones.rs`); all make the same samples of it.
import made from '../data/tones.json' with { type: 'json' };

export type ToneKind = keyof typeof made.tones;
export const TONES = Object.keys(made.tones) as ToneKind[];

export const RATE = 48_000;
/** Gain of a tone at full volume. The default volume gives 0.3; it was 0.07 and too quiet to notice. */
export const TONE_PEAK = 0.5;
/** A note is faded out over its last so many seconds, so that it does not end in a click. */
const FADE = 0.01;

interface Note {
  /** Seconds from the tone's start. */
  at: number;
  colour: string;
  /** The pitch in Hz, which goes from one to the other within `glide` seconds. */
  from: number;
  to: number;
  glide: number;
  /** Seconds until it is loudest, and from there until it is down to a third. */
  rise: number;
  decay: number;
  length: number;
  amp: number;
}

/** The samples of a tone at 48 kHz, its loudest at the tone's own level (1 at most). */
export function toneSamples(kind: ToneKind): Float32Array<ArrayBuffer> {
  const { level, notes } = made.tones[kind] as { level: number; notes: Note[] };
  const colours = made.colours as unknown as Record<string, [number, number][]>;
  const sum = new Float64Array(Math.ceil(Math.max(...notes.map((n) => n.at + n.length)) * RATE));
  for (const note of notes) {
    const start = Math.round(note.at * RATE);
    const count = Math.min(Math.round(note.length * RATE), sum.length - start);
    let turns = 0;
    for (let i = 0; i < count; i++) {
      const t = i / RATE;
      const envelope =
        (t < note.rise ? t / note.rise : Math.exp((note.rise - t) / note.decay)) * Math.min(1, (note.length - t) / FADE);
      let s = 0;
      for (const [ratio, amp] of colours[note.colour]) s += amp * Math.sin(2 * Math.PI * ratio * turns);
      sum[start + i] += note.amp * envelope * s;
      turns += (t < note.glide ? note.from * (note.to / note.from) ** (t / note.glide) : note.to) / RATE;
    }
  }
  const loudest = sum.reduce((max, s) => Math.max(max, Math.abs(s)), 0) || 1;
  return Float32Array.from(sum, (s) => (s / loudest) * level);
}
