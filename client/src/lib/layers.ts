// Which size of someone's screen or camera to ask for (feature `simulcast`), and in which sizes ours
// are sent. Kept apart from the call (voice.svelte.ts) so that `scripts/layers.check.mjs` can run it
// without a browser.
//
// The core of the other clients decides what to ask for the same way and by the same numbers
// (`core/src/layers.rs`); a change here is a change there.

/** A size of a picture, from the smallest to the largest. */
export type Layer = 'l' | 'm' | 'h';
export type Picture = 'screen' | 'camera';
export const LAYERS: readonly Layer[] = ['l', 'm', 'h'];

const rank = (layer: Layer) => LAYERS.indexOf(layer);
export const smaller = (a: Layer, b: Layer): Layer => (rank(a) < rank(b) ? a : b);
export const isLayer = (v: unknown): v is Layer => v === 'l' || v === 'm' || v === 'h';

/** What a person chose for one picture: what fits, always the large one, always the small one. */
export type Choice = 'auto' | 'large' | 'small';

/**
 * The largest layer a picture `height` pixels high on the screen (points times scale) has use for.
 * A camera's layers are some 180, 360 and 720 lines high; a screen's are the whole and the half,
 * and as text is not to be read off the half, that is for tiles that are thumbnails anyway. `now`:
 * the one it has, which it keeps while the height is only a little off, so that a window being
 * pulled at does not go back and forth.
 */
export function layerFor(kind: Picture, height: number, now?: Layer): Layer {
  // Above the edge by a tenth to leave what is below it.
  const past = (edge: number, below: Layer) => height > (now !== undefined && rank(now) <= rank(below) ? edge * 1.1 : edge);
  if (kind === 'screen') return past(360, 'l') ? 'h' : 'l';
  return past(400, 'm') ? 'h' : past(200, 'l') ? 'm' : 'l';
}

/** The layer to ask for: `fits` its place, and the most the `line` carries. */
export function layerToAsk(kind: Picture, choice: Choice, fits: Layer, line: Layer): Layer {
  if (choice === 'large') return 'h';
  if (choice === 'small') return 'l';
  const least = smaller(fits, line);
  // Of a screen there is nothing between.
  return kind === 'screen' && least !== 'h' ? 'l' : least;
}

/** Of all packets, how many may be missed before the line is short, and below how many it is fine. */
const LOST_BAD = 0.08;
const LOST_FINE = 0.02;
/** How much longer than at best the way there and back may take, in ms: packets waiting in a queue. */
const LATE_BAD = 400;
const LATE_FINE = 150;
/** For how long it has to be short before less is asked for. After a change that is given time to show. */
const BAD_FOR = 1500;
const SETTLES = 4000;
/** For how long it has to be fine before more is asked for again; twice as long each time that was too early. */
const FINE_FOR = 10_000;
const FINE_FOR_MOST = 240_000;
/** Short again this soon after more was asked for: that was too early. */
const TOO_EARLY = 20_000;
/**
 * The shortest way there and back is the shortest of the last one to two of these. A line can go
 * another, longer way from one moment to the next, and what it was once is then nothing to hold it
 * to for good.
 */
const BEST_OF = 60_000;

/** What our line carries: one for the whole connection, since all pictures come over the same line. */
export interface Line {
  /** The largest layer to ask for. */
  most: Layer;
  badSince: number | null;
  fineSince: number | null;
  /** When it last changed, and whether that was up. */
  changed: { at: number; up: boolean } | null;
  wait: number;
  /** The shortest way there and back: since when, and of the time before that. */
  best: { since: number; rtt: number } | null;
  bestBefore: number | null;
}

export const newLine = (): Line => ({ most: 'h', badSince: null, fineSince: null, changed: null, wait: FINE_FOR, best: null, bestBefore: null });

const real = (n: unknown): n is number => typeof n === 'number' && Number.isFinite(n) && n >= 0;

/**
 * The line after one more measurement at `now` (ms): which part of the packets sent to us was missed,
 * and how long the way there and back takes; null for what was not measured. Whoever heard more than
 * one word on what was missed since the last measurement gives the least and the most (`lostMost`) of
 * them: the line was short only if all of it was bad, and fine only if all of it was.
 */
export function readLine(line: Line, now: number, lost: number | null, rtt: number | null, lostMost = lost): Line {
  if (!Number.isFinite(now)) return line;
  let { best, bestBefore } = line;
  let late = 0;
  if (real(rtt)) {
    if (best && now - best.since < BEST_OF) best = { since: best.since, rtt: Math.min(best.rtt, rtt) };
    else {
      bestBefore = best?.rtt ?? null;
      best = { since: now, rtt };
    }
    late = rtt - Math.min(best.rtt, bestBefore ?? Infinity);
  }
  const missed = (part: number | null) => (real(part) ? part : 0);
  const bad = missed(lost) >= LOST_BAD || late >= LATE_BAD;
  const fine = missed(lostMost) < LOST_FINE && late < LATE_FINE;
  const badSince = bad ? (line.badSince ?? now) : null;
  const fineSince = fine ? (line.fineSince ?? now) : null;
  const since = line.changed ? now - line.changed.at : Infinity;
  if (badSince !== null && now - badSince >= BAD_FOR && since >= SETTLES && line.most !== 'l') {
    let { wait } = line;
    // Up for long: what was short then is over.
    if (line.changed?.up) wait = since < TOO_EARLY ? Math.min(wait * 2, FINE_FOR_MOST) : FINE_FOR;
    return { most: line.most === 'h' ? 'm' : 'l', badSince: null, fineSince, changed: { at: now, up: false }, wait, best, bestBefore };
  }
  if (fineSince !== null && now - fineSince >= line.wait && line.most !== 'h') {
    return { ...line, most: line.most === 'l' ? 'm' : 'h', badSince, fineSince: now, changed: { at: now, up: true }, best, bestBefore };
  }
  return { ...line, badSince, fineSince, best, bestBefore };
}

/** Why a picture is not in the size that was wished for: our line; the large one does not come from who sends it, or the small one does not. */
export type Why = 'line' | 'sender' | 'large';

/** For how long a size that was asked for may be on its way before we say that it does not come. */
const COMES_WITHIN = 5000;

/**
 * How long after a refusal another size is asked for again: twice as long each time that is refused
 * too, up to the longest, and after a time without one as at first.
 */
const AGAIN = 2000;
const AGAIN_MOST = 30_000;
const FORGIVEN = 60_000;

/** That another size was refused `at` that moment (ms), and how long is waited after it. */
export interface Refused {
  at: number;
  wait: number;
}
export const nextRefused = (last: Refused | undefined, now: number): Refused => ({
  at: now,
  wait: last && now - last.at < FORGIVEN ? Math.min(last.wait * 2, AGAIN_MOST) : AGAIN,
});

/**
 * What to say of a picture that is `shown`, one of `layers`, where its place has use for `fits` and
 * `asked` was asked for `since` ms ago.
 */
export function whyNot(of: { shown: Layer; layers: readonly Layer[]; choice: Choice; fits: Layer; asked: Layer; since: number }): Why | null {
  const { shown, layers, choice, asked } = of;
  if (layers.length < 2) return null;
  const late = of.since >= COMES_WITHIN;
  // What there is of a size: it, or the next larger.
  const there = (l: Layer) => layers.find((x) => rank(x) >= rank(l)) ?? shown;
  // Less was asked for than its place has use for, and more comes: the sender's line has no room for
  // both, say. A small tile is no such wish.
  const less = choice === 'small' || (choice === 'auto' && rank(asked) < rank(of.fits));
  if (less && rank(shown) > rank(there(asked))) return late ? 'large' : null;
  if (choice === 'small') return null;
  if (rank(shown) >= rank(there(choice === 'large' ? 'h' : of.fits))) return null;
  if (less) return 'line';
  return late ? 'sender' : null;
}

// --- what we send ---------------------------------------------------------------------------------

/** What the small layers may take, in bits a second. */
export const SMALL_SCREEN = 500_000;
export const SMALL_SCREEN_FPS = 15;
const SMALL_CAMERA = { l: 150_000, m: 400_000 } as const;
/** And of all that the server passes on of a picture: where that is little, the large one still gets half of it. */
const PART = { l: 0.15, m: 0.3 } as const;
const PART_SCREEN = 0.3;

/** What a layer below the large one takes, of a picture of which the server passes on `room`. */
function small(kind: Picture, layer: Layer, room: number): number {
  if (layer === 'h') return 0;
  return Math.round(kind === 'screen' ? Math.min(SMALL_SCREEN, room * PART_SCREEN) : Math.min(SMALL_CAMERA[layer], room * PART[layer]));
}

/** What of it is left for the large one beside `sent`. */
const large = (kind: Picture, sent: readonly Layer[], of: { most: number; room: number }): number =>
  Math.round(Math.min(of.most, of.room - sent.reduce((sum, l) => sum + small(kind, l, of.room), 0)));
/** How many lines a camera's small layers have. */
const CAMERA_LINES = { l: 180, m: 360 } as const;

/** The layers a picture `side` lines high (its shorter side) is worth sending in; none: as it is. */
export function layersOf(kind: Picture, side: number): Layer[] {
  if (kind === 'screen') return side > 480 ? ['l', 'h'] : [];
  return side > 480 ? ['l', 'm', 'h'] : side > 240 ? ['l', 'h'] : [];
}

/** How one layer is sent. */
export interface Encoding {
  active: boolean;
  maxBitrate: number;
  maxFramerate: number;
  scaleResolutionDownBy: number;
}

/**
 * How the layer `layer` of a picture `side` lines high is sent. `most` and `fps` are what the whole
 * picture may take; `room` is what the server passes on of all layers together, so the high one
 * makes way for those that are sent beside it. `wanted`: the ones anyone looks at.
 */
export function encodingOf(
  kind: Picture,
  layer: Layer,
  layers: readonly Layer[],
  wanted: readonly Layer[],
  of: { side: number; most: number; fps: number; room: number; scale?: number },
): Encoding {
  const active = sentLayers(layers, wanted).includes(layer);
  const scale = of.scale ?? 1;
  if (layer === 'h') {
    return { active, maxBitrate: large(kind, sentLayers(layers, wanted), of), maxFramerate: of.fps, scaleResolutionDownBy: scale };
  }
  const down = kind === 'screen' ? 2 : Math.max(1, of.side / CAMERA_LINES[layer]);
  return {
    active,
    maxBitrate: small(kind, layer, of.room),
    maxFramerate: kind === 'screen' ? Math.min(of.fps, SMALL_SCREEN_FPS) : of.fps,
    // Where the large one is held smaller, this one stays as it is.
    scaleResolutionDownBy: Math.max(scale, down),
  };
}

/**
 * Of the layers we have, those to send: each that is looked at, or the next larger for one we do
 * not have. Never none: whoever comes next is to find a picture.
 */
export function sentLayers(layers: readonly Layer[], wanted: readonly Layer[]): Layer[] {
  const sent = new Set<Layer>();
  for (const want of wanted) {
    const there = layers.find((l) => rank(l) >= rank(want));
    if (there) sent.add(there);
  }
  if (!sent.size) sent.add('h');
  return LAYERS.filter((l) => sent.has(l));
}

/** Whether the small ones are sent beside the large one, since when, and how long before they are tried again. */
export interface Room {
  small: boolean;
  at: number;
  wait: number;
}
const SOON_AGAIN = 4000;
const TRY_AGAIN = 10_000;
const TRY_AGAIN_MOST = 240_000;
export const newRoom = (): Room => ({ small: true, at: -Infinity, wait: SOON_AGAIN });

/**
 * What a line of ours has to carry for the large one to be made beside small ones, in bits a second.
 * Chromium serves the smallest first and leaves the large one out where less than a least bitrate
 * remains for it (by its own table; a fifth more to begin with). Then one person's thumbnail would
 * take the sharp picture from everyone else.
 */
export function needed(kind: Picture, sent: readonly Layer[], of: { side: number; most: number; room: number }): number {
  const beside = sent.reduce((sum, l) => sum + small(kind, l, of.room), 0);
  const least = of.side > 720 ? 800_000 : of.side > 540 ? 600_000 : 350_000;
  return Math.round(beside + 1.2 * Math.min(large(kind, sent, of), least));
}

/**
 * After one more look at our line at `now` (ms): on one that does not carry both (`estimate` in bits a
 * second, null for unknown), or where the large one was seen not to be made (`starved`), the small
 * ones make way, and who asked for one is passed the large one, as without sizes. They come back with
 * a quarter of room to spare.
 */
export function nextRoom(room: Room, now: number, seen: { need: number; estimate: number | null; starved: boolean }): Room {
  const { need, estimate, starved } = seen;
  if (room.small) {
    if (!starved && (estimate === null || estimate >= need)) return room;
    // The estimate grows as soon as the large one is sent. Where that said there was room and there
    // was none, not so soon again; and later each time that was too early.
    const wait = !starved ? SOON_AGAIN : now - room.at < 2 * room.wait ? Math.min(Math.max(room.wait * 2, TRY_AGAIN), TRY_AGAIN_MOST) : TRY_AGAIN;
    return { small: false, at: now, wait };
  }
  if (now - room.at >= room.wait && (estimate === null || estimate >= need * 1.25)) return { ...room, small: true, at: now };
  return room;
}
