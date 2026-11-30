// How small a share for games may get. Kept apart from the call (voice.svelte.ts) so that
// `scripts/floor.check.mjs` can run it without a browser.
//
// A share that is told to stay smooth gives up its size when the connection or the processor is
// short, and a browser knows no end to that above 320 × 180: a game on a weak uplink arrives as
// a smear at sixty pictures a second. (Measured, 1920 × 1080 asked for: 640 × 360 on 2.5 Mbit/s,
// 320 × 180 on 1 Mbit/s, and still that size half a minute later.) So the share is watched, and
// one that fell below the floor is held there: at two thirds of its width and height, with half
// the pictures at most, giving up pictures from then on and not sharpness. It is let go again
// once the connection has carried half of what the share may use for a while.

/** By how much width and height are divided while a share is held. */
export const FLOOR_SCALE = 1.5;
/** Pictures a second a held share sends at most. */
export const FLOOR_FPS = 30;
/**
 * A share is below the floor when it sends less than this much of its height. The browser's steps
 * are two thirds and a half: the first is the floor itself, the second is below it.
 */
export const FLOOR_BELOW = 0.6;
/**
 * How much of the share's upper bitrate the connection has to carry before a share is let go.
 * (Measured: with 7 of 12 Mbit/s a share left to itself stays at the floor's size, at fifty
 * pictures a second; with 2.5 it sinks below. A browser's estimate seldom reaches the whole.)
 */
export const FLOOR_ENOUGH = 0.5;
/** For how long it has to carry that. */
export const FLOOR_GOOD_MS = 10_000;
/** How long a share is held at least; twice as long each time it fell again, up to the longest. */
export const FLOOR_HOLD_MS = 30_000;
export const FLOOR_HOLD_MOST_MS = 240_000;

export interface Floor {
  held: boolean;
  /** When it was held last. */
  since: number;
  /** How often this share was held so far. */
  holds: number;
  /** Since when the connection has carried enough without a break; null when it does not. */
  goodSince: number | null;
}

export interface FloorReading {
  /** The height of what is captured, and of what is sent. */
  asked: number;
  sent: number;
  /** What the browser thinks the connection carries upwards, in bits a second; null where it does not say. */
  estimate: number | null;
  /** The share's upper bitrate. */
  ceiling: number;
}

export const noFloor = (): Floor => ({ held: false, since: 0, holds: 0, goodSince: null });

const real = (n: unknown): n is number => typeof n === 'number' && Number.isFinite(n) && n > 0;

/** How long a share held for the `holds`th time stays held at least. */
export function floorHold(holds: number): number {
  const step = Number.isFinite(holds) ? Math.min(16, Math.max(0, Math.floor(holds) - 1)) : 16;
  return Math.min(FLOOR_HOLD_MOST_MS, FLOOR_HOLD_MS * 2 ** step);
}

/**
 * The floor after one more reading at `now` (milliseconds). The same object when nothing changed.
 * A reading that says nothing (a size of nothing, a number that is none) changes nothing, except
 * that a connection that does not say what it carries is not taken to carry enough.
 */
export function nextFloor(floor: Floor, reading: FloorReading, now: number): Floor {
  if (!Number.isFinite(now)) return floor;
  if (!floor.held) {
    if (!real(reading.asked) || !real(reading.sent) || reading.sent >= reading.asked * FLOOR_BELOW) return floor;
    return { held: true, since: now, holds: floor.holds + 1, goodSince: null };
  }
  const enough = real(reading.estimate) && real(reading.ceiling) && reading.estimate >= reading.ceiling * FLOOR_ENOUGH;
  if (!enough) return floor.goodSince === null ? floor : { ...floor, goodSince: null };
  const goodSince = floor.goodSince ?? now;
  if (now - floor.since >= floorHold(floor.holds) && now - goodSince >= FLOOR_GOOD_MS) {
    return { held: false, since: floor.since, holds: floor.holds, goodSince: null };
  }
  return floor.goodSince === null ? { ...floor, goodSince } : floor;
}
