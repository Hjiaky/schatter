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
