// A camera's still: the small picture everyone in the call sees while they do not watch. It is
// taken from the capture that runs, sent as a JPEG, and shown as nothing but a JPEG.

/** Sides (the longer one) and bytes a still has at most: `proto::MAX_STILL_SIDE`, `MAX_STILL_LEN`. */
export const MAX_STILL_SIDE = 320;
export const MAX_STILL_LEN = 32 * 1024;
/** Its characters in base64. */
export const MAX_STILL_TEXT = Math.ceil(MAX_STILL_LEN / 3) * 4;

/** The size a JPEG states: walks its segments up to the first frame header (`proto::jpeg_size`). */
export function jpegSize(b: Uint8Array): { width: number; height: number } | null {
  const u16 = (at: number) => (b[at] << 8) | b[at + 1];
  let at = 2;
  while (at + 1 < b.length) {
    if (b[at] !== 0xff) return null;
    const marker = b[at + 1];
    if (marker === 0xff) at += 1;
    else if (marker === 0x01 || (marker >= 0xd0 && marker <= 0xd8)) at += 2;
    else if (marker < 0xc0 || marker === 0xda || marker === 0xd9) return null;
    else if (marker <= 0xcf && marker !== 0xc4 && marker !== 0xc8 && marker !== 0xcc) {
      return at + 9 <= b.length ? { width: u16(at + 7), height: u16(at + 5) } : null;
    } else {
      if (at + 4 > b.length) return null;
      at += 2 + Math.max(2, u16(at + 2));
    }
  }
  return null;
}

/**
 * The bytes of a still a server passed on, if it is one (`proto::still_ok`): a JPEG, small, that
 * does not unpack into a large picture. Anything else is not shown.
 */
export function readStill(data: string): Uint8Array<ArrayBuffer> | null {
  if (data.length > MAX_STILL_TEXT) return null;
  let bytes: Uint8Array<ArrayBuffer>;
  try {
    bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
  } catch {
    return null;
  }
  if (bytes.length > MAX_STILL_LEN || bytes[0] !== 0xff || bytes[1] !== 0xd8 || bytes[2] !== 0xff) return null;
  const size = jpegSize(bytes);
  const fine = (n: number) => n >= 1 && n <= MAX_STILL_SIDE;
  return size && fine(size.width) && fine(size.height) ? bytes : null;
}

/** `width` by `height` made to fit into `most`, its shape kept; whole pixels. */
export function fitted(width: number, height: number, most: { width: number; height: number }): { width: number; height: number } {
  const part = Math.min(1, most.width / width, most.height / height);
  return { width: Math.max(1, Math.round(width * part)), height: Math.max(1, Math.round(height * part)) };
}

/** Plays a capture just long enough to copy one picture of it onto `to`; false when it gave none. */
export async function drawFrame(to: HTMLCanvasElement, from: MediaStream, most: { width: number; height: number }): Promise<boolean> {
  const el = document.createElement('video');
  el.muted = true;
  el.playsInline = true;
  el.srcObject = from;
  try {
    await el.play();
    if (!el.videoWidth) return false;
    const { width, height } = fitted(el.videoWidth, el.videoHeight, most);
    to.width = width;
    to.height = height;
    to.getContext('2d')?.drawImage(el, 0, 0, width, height);
    return true;
  } catch {
    // The capture ended meanwhile.
    return false;
  } finally {
    el.srcObject = null;
  }
}

/** A still of `from` as it is sent, in base64; null where there is no picture to take. */
export async function takeStill(from: MediaStream): Promise<string | null> {
  const canvas = document.createElement('canvas');
  // At most 320 × 180, upright 180 × 320.
  const s = from.getVideoTracks()[0]?.getSettings();
  const upright = !!s?.width && !!s.height && s.height > s.width;
  const [width, height] = upright ? [180, MAX_STILL_SIDE] : [MAX_STILL_SIDE, 180];
  if (!(await drawFrame(canvas, from, { width, height }))) return null;
  for (const quality of [0.75, 0.5, 0.25]) {
    const url = canvas.toDataURL('image/jpeg', quality);
    const data = url.startsWith('data:image/jpeg;base64,') ? url.slice(url.indexOf(',') + 1) : '';
    if (data && data.length <= MAX_STILL_TEXT && readStill(data)) return data;
  }
  return null;
}
