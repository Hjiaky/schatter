// Fusing ten items into one, as a picture: where the pieces lie round the crucible, how they
// run together (Crucible.svelte). In which colours is lib/skin.ts (`molten`); when what happens, and how it sounds,
// is lib/unbox.ts. The native client has the same numbers (native/src/fuse.rs).

/** The crucible at a width: its height, where the pieces lie, and the mould in its middle. All in pixels from its centre. */
export interface Rim {
  height: number;
  tile: { w: number; h: number };
  mould: { w: number; h: number };
  seats: { x: number; y: number }[];
}

/** `n` seats round an ellipse, the first at the top right of the middle and on by the clock. */
export function rim(width: number, n: number): Rim {
  const k = Math.min(1, Math.max(0, (width - 280) / 240));
  const mix = (narrow: number, wide: number) => Math.round(narrow + (wide - narrow) * k);
  // More than ten pieces lie closer, so they are smaller.
  const crowd = Math.min(1, 10 / Math.max(1, n));
  const w = Math.round(mix(52, 90) * crowd);
  // Under the picture its tier's colour, 4 high.
  const tile = { w, h: Math.round(w * 0.32) + 4 };
  const rx = Math.min(width / 2 - w / 2 - 6, 226);
  const ry = mix(96, 100);
  const seats = Array.from({ length: n }, (_, i) => {
    const a = ((i + 0.5) / n) * 2 * Math.PI - Math.PI / 2;
    return { x: Math.round(rx * Math.cos(a)), y: Math.round(ry * Math.sin(a)) };
  });
  return { height: 2 * ry + tile.h + 28, tile, mould: { w: mix(122, 224), h: mix(90, 98) }, seats };
}

/** How far in the pieces lean while the server is waited for: a share of the way to the middle. */
export const LEAN = 0.13;

/**
 * Where a piece from `seat` is at `u` (0 to 1) of running together: round the middle and into
 * it, slowly at first. `from` is the share of its distance at which it starts.
 */
export function drawn(seat: { x: number; y: number }, r: Rim, u: number, from = 1 - LEAN): { x: number; y: number } {
  const [rx, ry] = [Math.max(1, ...r.seats.map((s) => Math.abs(s.x))), Math.max(1, ...r.seats.map((s) => Math.abs(s.y)))];
  const turn = 2.3 * Math.pow(u, 1.7);
  const left = from * (1 - Math.pow(u, 2.4));
  const [x, y] = [seat.x / rx, seat.y / ry];
  return {
    x: rx * left * (x * Math.cos(turn) - y * Math.sin(turn)),
    y: ry * left * (x * Math.sin(turn) + y * Math.cos(turn)),
  };
}

/**
 * A drop of colour at `v` (0 to 1) of its own way: the `c`th of the three that piece `i` of `n`
 * melts to, each a little behind the one before it. They do not become one point, but one drop
 * that has all of them in it. `angle` is where it is going (radians), `tail` how much of a tail
 * it draws behind it: none when it begins, and none when it is there.
 */
export function drop(seat: { x: number; y: number }, r: Rim, i: number, n: number, c: number, v: number, from: number) {
  const lag = c * 0.1;
  const edge = ((i * 3 + c) / (n * 3)) * 2 * Math.PI;
  const at = (v: number) => {
    const w = Math.max(0, v - lag) / (1 - lag);
    const p = drawn(seat, r, w, from);
    const out = 13 * Math.pow(w, 3);
    return { w, x: p.x + out * Math.cos(edge + w * 3), y: p.y + 0.7 * out * Math.sin(edge + w * 3) };
  };
  const { w, x, y } = at(v);
  const [a, b] = [at(Math.max(0, v - 0.01)), at(Math.min(1, v + 0.01))];
  return {
    x,
    y,
    angle: Math.atan2(b.y - a.y, b.x - a.x),
    // In a narrow crucible they are smaller, as all in it is.
    size: (0.42 + 0.5 * Math.sin(Math.PI * Math.min(1, w * 0.86))) * (1 - c * 0.1) * (0.5 + (0.5 * r.mould.w) / 224),
    // Their colours stay full until they meet; there each gives way to what all of them become.
    seen: 0.95 * Math.min(1, Math.max(0, (w - 0.08) / 0.3)) * (1 - 0.5 * Math.pow(w, 8)),
    tail: Math.sin(Math.PI * Math.pow(w, 1.4)),
  };
}

/** From here on (a share of the way) the middle grows white: before it, all that is seen is colours. */
export const HOT = 0.74;

/** How long the light over the crucible takes to go out, and to come back, in milliseconds. */
export const DIM = 350;

/**
 * How hard it is struck, by the rank of what came of it. Every tier has the whole of it: the
 * crucible lit in its colour (`light`, how much, and for how many milliseconds: it comes once
 * and only fades), rings, and sparks; and each more than the one before it.
 */
export function strike(rank: number): { light: number; long: number; rings: number; sparks: number } {
  const k = Math.min(4, Math.max(1, rank));
  return { light: [0.66, 0.74, 0.84, 0.96][k - 1], long: [900, 1150, 1500, 2000][k - 1], rings: k, sparks: [18, 26, 36, 52][k - 1] };
}

/**
 * Spark `i` of `n` that fly out of the strike: where to (radians), from where and to where (from
 * the middle, in pixels where the picture is 300 wide), how long it is and how long it takes (a
 * share each).
 */
export function spark(i: number, n: number): { angle: number; near: number; far: number; size: number; long: number } {
  // Spread by the golden ratio, so that no two that are neighbours are alike, and the same each time.
  const [a, b] = [(i * 0.618034) % 1, (i * 0.754878) % 1];
  const angle = ((i + 1.8 * a) / n) * 2 * Math.PI;
  // From the edge of the picture, which is wider than high.
  const edge = 1 / Math.hypot(Math.cos(angle) / 164, Math.sin(angle) / 62);
  return { angle, near: edge * (0.6 + 0.4 * a), far: edge * (1.25 + 0.75 * b) + 40, size: 0.5 + 0.7 * b, long: 0.65 + 0.35 * a };
}
