// The arithmetic of the picture viewer: how large a picture is shown and where, kept apart from the
// DOM so that Node can check it (scripts/zoom.check.mjs).
//
// A view places a picture of natural size `w` by `h` in a stage of `sw` by `sh`: drawn `scale`
// times its size with its top left corner at (`x`, `y`) of the stage.

export interface View {
  scale: number;
  x: number;
  y: number;
}

export interface Box {
  /** The picture's natural size. */
  w: number;
  h: number;
  /** The stage's size. */
  sw: number;
  sh: number;
}

/** The most a picture is enlarged: eight times its own pixels. */
export const MAX_SCALE = 8;
/** One step of the buttons and keys. */
export const STEP = 1.25;

const finite = (n: number, or: number) => (Number.isFinite(n) ? n : or);
const usable = (b: Box) => b.w > 0 && b.h > 0 && b.sw > 0 && b.sh > 0;

/** The scale at which the whole picture fits the stage; a small picture is not blown up. */
export function fitScale(b: Box): number {
  if (!usable(b)) return 1;
  return Math.min(1, b.sw / b.w, b.sh / b.h);
}

/** The smallest and largest scale for a picture. */
export function limits(b: Box): [number, number] {
  return [fitScale(b), MAX_SCALE];
}

export function clampScale(scale: number, b: Box): number {
  const [lo, hi] = limits(b);
  return Math.min(hi, Math.max(lo, finite(scale, lo)));
}

/**
 * Keeps the picture where it can be found: a side smaller than the stage is centred, a larger one
 * covers the stage edge to edge and cannot be pulled away from it.
 */
export function clampView(v: View, b: Box): View {
  const scale = clampScale(v.scale, b);
  const axis = (at: number, size: number, stage: number) => {
    const drawn = size * scale;
    if (drawn <= stage) return (stage - drawn) / 2;
    return Math.min(0, Math.max(stage - drawn, finite(at, 0)));
  };
  return { scale, x: axis(v.x, b.w, b.sw), y: axis(v.y, b.h, b.sh) };
}

/** The whole picture, centred. */
export function fitView(b: Box): View {
  return clampView({ scale: fitScale(b), x: 0, y: 0 }, b);
}

/** Scaled to `scale`, with the point of the stage at (`px`, `py`) staying over the same spot of the picture. */
export function zoomTo(v: View, scale: number, px: number, py: number, b: Box): View {
  const next = clampScale(scale, b);
  const k = next / (v.scale > 0 ? v.scale : next);
  return clampView({ scale: next, x: px - (px - v.x) * k, y: py - (py - v.y) * k }, b);
}

/** Scaled by `factor` around the point (`px`, `py`) of the stage. */
export function zoomBy(v: View, factor: number, px: number, py: number, b: Box): View {
  return zoomTo(v, v.scale * finite(factor, 1), px, py, b);
}

/** Moved by (`dx`, `dy`), as far as the picture can go. */
export function panBy(v: View, dx: number, dy: number, b: Box): View {
  return clampView({ scale: v.scale, x: v.x + finite(dx, 0), y: v.y + finite(dy, 0) }, b);
}

/** Whether the picture is larger than its fit, so that it can be moved. */
export function zoomedIn(v: View, b: Box): boolean {
  return v.scale > fitScale(b) * 1.001;
}

/**
 * A double click: from the fit to the picture's own pixels (twice that for a picture that already
 * fits at its own size), around the point clicked; from anything larger back to the fit.
 */
export function toggleAt(v: View, px: number, py: number, b: Box): View {
  if (zoomedIn(v, b)) return fitView(b);
  const fit = fitScale(b);
  return zoomTo(v, fit < 0.999 ? 1 : fit * 2, px, py, b);
}

/** How much one wheel event scales: a pinch on a trackpad arrives as a wheel with Ctrl, in finer steps. */
export function wheelFactor(deltaY: number, deltaMode: number, pinch: boolean): number {
  const pixels = deltaY * (deltaMode === 1 ? 16 : deltaMode === 2 ? 400 : 1);
  const d = Math.max(-400, Math.min(400, finite(pixels, 0)));
  return Math.exp(-d * (pinch ? 0.01 : 0.002));
}
