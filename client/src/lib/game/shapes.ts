// The list of shapes a game draws a frame with, read as hostile, as the
// native host reads it (`native/crates/game/src/shapes.rs`).
//
// Each shape is a kind and then its fields, every one a little-endian 32-bit
// word; coordinates and sizes are signed, in the game's own units, colours
// 0xAARRGGBB:
//
//   1 clear     colour
//   2 rectangle x, y, w, h, colour, corner radius, outline width (0: filled)
//   3 circle    x, y, r, colour, outline width (0: filled)
//   4 line      x1, y1, x2, y2, width, colour
//   5 polygon   colour, n (≤ 64), then n pairs x, y
//   6 text      x, y, size, colour, n (bytes, ≤ 512, at most 128 characters),
//               then n bytes of UTF-8, padded to a word
//
// A list that does not read as this to its last byte is refused whole.
// Numbers are held to a range rather than refused.

/** Coordinates are held to this far outside the view either way. */
export const REACH = 1 << 14;
/** Sizes (widths, radii, text) are held to this. */
export const MAX_SIZE = 1 << 13;
export const MAX_POINTS = 64;
export const MAX_TEXT_BYTES = 512;
export const MAX_TEXT_CHARS = 128;

export type Shape =
  | { k: 'clear'; colour: number }
  | { k: 'rect'; x: number; y: number; w: number; h: number; colour: number; radius: number; outline: number }
  | { k: 'circle'; x: number; y: number; r: number; colour: number; outline: number }
  | { k: 'line'; x1: number; y1: number; x2: number; y2: number; width: number; colour: number }
  | { k: 'polygon'; colour: number; points: [number, number][] }
  | { k: 'text'; x: number; y: number; size: number; colour: number; text: string };

const decoder = new TextDecoder('utf-8', { fatal: true });

class Short extends Error {}

/**
 * Reads `bytes` into shapes, at most `room` of them. Throws with a short
 * reason when the list does not read; then nothing of it is taken.
 */
export function readShapes(bytes: Uint8Array, room: number): Shape[] {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let at = 0;
  const word = (): number => {
    if (at + 4 > bytes.length) throw new Short('a shape cut off');
    const w = view.getUint32(at, true);
    at += 4;
    return w;
  };
  const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));
  const coord = () => clamp(word() | 0, -REACH, REACH);
  const size = () => clamp(word() | 0, 0, MAX_SIZE);
  const out: Shape[] = [];
  while (at < bytes.length) {
    if (out.length >= room) throw new Error('too many shapes');
    const kind = word();
    switch (kind) {
      case 1:
        out.push({ k: 'clear', colour: word() });
        break;
      case 2:
        out.push({ k: 'rect', x: coord(), y: coord(), w: size(), h: size(), colour: word(), radius: size(), outline: size() });
        break;
      case 3:
        out.push({ k: 'circle', x: coord(), y: coord(), r: size(), colour: word(), outline: size() });
        break;
      case 4:
        out.push({ k: 'line', x1: coord(), y1: coord(), x2: coord(), y2: coord(), width: size(), colour: word() });
        break;
      case 5: {
        const colour = word();
        const n = word();
        if (n > MAX_POINTS) throw new Error(`a polygon of more than ${MAX_POINTS} points`);
        const points: [number, number][] = [];
        for (let i = 0; i < n; i++) points.push([coord(), coord()]);
        out.push({ k: 'polygon', colour, points });
        break;
      }
      case 6: {
        const x = coord();
        const y = coord();
        const sz = size();
        const colour = word();
        const n = word();
        if (n > MAX_TEXT_BYTES) throw new Error(`a text of more than ${MAX_TEXT_CHARS} characters`);
        const padded = Math.ceil(n / 4) * 4;
        if (at + padded > bytes.length) throw new Short('a shape cut off');
        let text: string;
        try {
          text = decoder.decode(bytes.subarray(at, at + n));
        } catch {
          throw new Error('a text that is not UTF-8');
        }
        if ([...text].length > MAX_TEXT_CHARS) throw new Error(`a text of more than ${MAX_TEXT_CHARS} characters`);
        at += padded;
        // Control characters are drawn as nothing.
        // eslint-disable-next-line no-control-regex
        out.push({ k: 'text', x, y, size: sz, colour, text: text.replace(/[\u0000-\u001f\u007f-\u009f]/g, '') });
        break;
      }
      default:
        throw new Error(`a shape of no known kind (${kind})`);
    }
  }
  return out;
}

/** A colour 0xAARRGGBB as CSS. */
export function css(colour: number): string {
  const a = ((colour >>> 24) & 255) / 255;
  return `rgba(${(colour >>> 16) & 255}, ${(colour >>> 8) & 255}, ${colour & 255}, ${a.toFixed(3)})`;
}

/**
 * Draws `shapes` into `ctx`, the game's view of `view` units scaled to fit
 * `width` × `height` pixels and centred. Returns where the view lies, for
 * turning the pointer into the game's units.
 */
export function paint(
  ctx: CanvasRenderingContext2D,
  shapes: Shape[],
  view: [number, number],
  width: number,
  height: number,
): { ox: number; oy: number; scale: number } {
  const [vw, vh] = [Math.max(1, view[0]), Math.max(1, view[1])];
  const scale = Math.min(width / vw, height / vh);
  const ox = (width - vw * scale) / 2;
  const oy = (height - vh * scale) / 2;
  ctx.save();
  ctx.clearRect(0, 0, width, height);
  ctx.translate(ox, oy);
  ctx.scale(scale, scale);
  ctx.beginPath();
  ctx.rect(0, 0, vw, vh);
  ctx.clip();
  for (const s of shapes) {
    switch (s.k) {
      case 'clear':
        ctx.fillStyle = css(s.colour);
        ctx.fillRect(0, 0, vw, vh);
        break;
      case 'rect': {
        ctx.beginPath();
        ctx.roundRect(s.x, s.y, s.w, s.h, Math.min(s.radius, s.w / 2, s.h / 2));
        if (s.outline === 0) {
          ctx.fillStyle = css(s.colour);
          ctx.fill();
        } else {
          ctx.strokeStyle = css(s.colour);
          ctx.lineWidth = Math.max(s.outline, 1 / scale);
          ctx.stroke();
        }
        break;
      }
      case 'circle':
        ctx.beginPath();
        ctx.arc(s.x, s.y, s.r, 0, Math.PI * 2);
        if (s.outline === 0) {
          ctx.fillStyle = css(s.colour);
          ctx.fill();
        } else {
          ctx.strokeStyle = css(s.colour);
          ctx.lineWidth = Math.max(s.outline, 1 / scale);
          ctx.stroke();
        }
        break;
      case 'line':
        ctx.beginPath();
        ctx.moveTo(s.x1, s.y1);
        ctx.lineTo(s.x2, s.y2);
        ctx.strokeStyle = css(s.colour);
        ctx.lineWidth = Math.max(s.width, 1 / scale);
        ctx.lineCap = 'butt';
        ctx.stroke();
        break;
      case 'polygon':
        if (s.points.length < 3) break;
        ctx.beginPath();
        ctx.moveTo(s.points[0][0], s.points[0][1]);
        for (const [x, y] of s.points.slice(1)) ctx.lineTo(x, y);
        ctx.closePath();
        ctx.fillStyle = css(s.colour);
        ctx.fill();
        break;
      case 'text':
        if (!s.text || s.size === 0) break;
        ctx.fillStyle = css(s.colour);
        ctx.font = `${s.size}px system-ui, sans-serif`;
        // From its top left, the middle of a line 1.2 sizes high, as the
        // native host draws it.
        ctx.textBaseline = 'middle';
        ctx.fillText(s.text, s.x, s.y + s.size * 0.6);
        break;
    }
  }
  ctx.restore();
  return { ox, oy, scale };
}
