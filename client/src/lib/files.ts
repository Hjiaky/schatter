// File helpers that need no connection. Only `thumbnail` touches the DOM, and only when called,
// so Node can import this file.

import type { MetaFile } from './protocol';

const JPEG_DROP = new Set([0xe1, 0xed]); // APP1 (Exif, XMP), APP13 (Photoshop)
const PNG_DROP = new Set(['tEXt', 'iTXt', 'zTXt', 'eXIf']);

function join(parts: Uint8Array[]): Uint8Array {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}

const EXIF = [0x45, 0x78, 0x69, 0x66, 0, 0];

/** The Orientation tag of an Exif APP1 segment's payload (after the length), or 1 when absent or malformed. */
function orientation(p: Uint8Array): number {
  if (p.length < 22 || EXIF.some((x, i) => p[i] !== x)) return 1;
  const le = p[6] === 0x49 && p[7] === 0x49;
  if (!le && !(p[6] === 0x4d && p[7] === 0x4d)) return 1;
  const v = new DataView(p.buffer, p.byteOffset + 6, p.length - 6);
  const at = v.getUint32(4, le);
  if (at < 8 || at + 2 > v.byteLength) return 1;
  const n = v.getUint16(at, le);
  for (let i = 0; i < n; i++) {
    const e = at + 2 + i * 12;
    if (e + 12 > v.byteLength) return 1;
    if (v.getUint16(e, le) === 0x0112 && v.getUint16(e + 2, le) === 3) {
      const o = v.getUint16(e + 8, le);
      return o >= 2 && o <= 8 ? o : 1;
    }
  }
  return 1;
}

/** An Exif APP1 holding the orientation and nothing else: without it a phone photo shows sideways. */
function orientationSegment(o: number): Uint8Array {
  const body = [
    ...EXIF, 0x49, 0x49, 0x2a, 0, 8, 0, 0, 0, // little-endian TIFF header, IFD0 at 8
    1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, o, 0, 0, 0, // one entry: Orientation, SHORT, 1, value
    0, 0, 0, 0, // no next IFD
  ];
  return Uint8Array.from([0xff, 0xe1, 0, body.length + 2, ...body]);
}

function stripJpeg(b: Uint8Array): Uint8Array | null {
  const parts = [b.subarray(0, 2)];
  let turned = false; // the orientation is written back once, where the first Exif segment stood
  // Damaged from the picture's data on, it is what came before.
  let shown = false;
  const broken = () => (shown ? join(parts) : null);
  let i = 2;
  while (i < b.length) {
    if (b[i] !== 0xff) return broken();
    while (b[i + 1] === 0xff) i++; // fill
    const marker = b[i + 1];
    if (marker === 0xd9) {
      // It ends where the picture does: behind it a phone may put a film of the moment or
      // pictures of its own, which say where they were taken again.
      parts.push(b.subarray(i, i + 2));
      return join(parts);
    }
    shown ||= marker === 0xda;
    const end = i + 2 + ((b[i + 2] << 8) | b[i + 3]);
    if (i + 4 > b.length || end > b.length || end < i + 4) return broken();
    // APP2 also holds colours; as `MPF` it lists the pictures behind this one.
    const mpf = marker === 0xe2 && [0x4d, 0x50, 0x46, 0].every((x, n) => b[i + 4 + n] === x);
    if (!JPEG_DROP.has(marker) && !mpf) parts.push(b.subarray(i, end));
    else if (marker === 0xe1 && !turned) {
      const o = orientation(b.subarray(i + 4, end));
      if (o > 1) {
        turned = true;
        parts.push(orientationSegment(o));
      }
    }
    i = end;
    if (marker === 0xda) {
      // The picture's data, up to the marker after it.
      while (i < b.length && !(b[i] === 0xff && i + 1 < b.length && b[i + 1] !== 0 && b[i + 1] !== 0xff && (b[i + 1] < 0xd0 || b[i + 1] > 0xd7))) i++;
      parts.push(b.subarray(end, i));
    }
  }
  return broken(); // no scan data: not a picture we understand
}

function stripPng(b: Uint8Array): Uint8Array | null {
  const parts = [b.subarray(0, 8)];
  let i = 8;
  while (i < b.length) {
    if (i + 12 > b.length) return null;
    const len = ((b[i] << 24) | (b[i + 1] << 16) | (b[i + 2] << 8) | b[i + 3]) >>> 0;
    const end = i + 12 + len;
    if (end > b.length) return null;
    const type = String.fromCharCode(b[i + 4], b[i + 5], b[i + 6], b[i + 7]);
    if (!PNG_DROP.has(type)) parts.push(b.subarray(i, end));
    i = end;
    if (type === 'IEND') break; // and nothing behind it
  }
  return join(parts);
}

/**
 * A name the server accepts: no slashes or control characters, nothing that turns the text
 * around (direction overrides and isolates, line separators), at most 255 bytes, cut between
 * characters.
 */
export function safeFileName(raw: string): string {
  let n = raw.trim().replace(/[/\\\p{Cc}\u202A-\u202E\u2066-\u2069\u2028\u2029]/gu, '_');
  const enc = new TextEncoder();
  const chars = [...n];
  while (enc.encode(chars.join('')).length > 255) chars.pop();
  n = chars.join('').trim();
  return n && n !== '.' && n !== '..' ? n : 'file';
}

/** The picture without the places it remembers: JPEG loses APP1 and APP13, PNG its text and Exif chunks, both what lies behind the picture. */
export function stripMetadata(bytes: Uint8Array): Uint8Array {
  if (bytes[0] === 0xff && bytes[1] === 0xd8) return stripJpeg(bytes) ?? bytes;
  if (bytes.length > 8 && bytes[0] === 0x89 && bytes[1] === 0x50 && bytes[2] === 0x4e && bytes[3] === 0x47) {
    return stripPng(bytes) ?? bytes;
  }
  return bytes;
}

export async function sha256Hex(bytes: BufferSource): Promise<string> {
  const d = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes));
  return Array.from(d, (x) => x.toString(16).padStart(2, '0')).join('');
}

const bytesOf = (s: string) => new TextEncoder().encode(s).length;
const plain = (s: string, max: number) =>
  bytesOf(s) >= 1 && bytesOf(s) <= max && s !== '.' && s !== '..' && !/[/\\\p{Cc}\p{Cs}]/u.test(s);

/** The server's rule for a file name: 1 to 255 bytes, no `/`, `\` or control characters. */
export const validFileName = (s: string): boolean => plain(s, 255);

/** `/`, or one to eight names of at most 64 bytes after a leading `/`. */
export function validFolder(s: string): boolean {
  if (!s.startsWith('/')) return false;
  if (s === '/') return true;
  const names = s.slice(1).split('/');
  return names.length <= 8 && names.every((n) => plain(n, 64));
}

const isHash = (x: unknown): x is string => typeof x === 'string' && /^[0-9a-f]{64}$/.test(x);
const isSide = (x: unknown): x is number => Number.isInteger(x) && (x as number) >= 1 && (x as number) <= 65535;

/**
 * The files a message's signed `meta` lists, in a shape that is safe to show. Any member can sign
 * anything, so whatever does not fit is dropped: a size goes into CSS, a hash into a keyed list.
 */
/** How long the files of a message are kept where its author wants them gone again, in seconds; what a server takes. */
export function parseTtl(raw: unknown): number | undefined {
  return Number.isSafeInteger(raw) && (raw as number) >= 60 && (raw as number) <= 30 * 86_400 ? (raw as number) : undefined;
}

export function parseMetaFiles(raw: unknown): MetaFile[] {
  if (!Array.isArray(raw)) return [];
  const out: MetaFile[] = [];
  for (const f of raw as Record<string, unknown>[]) {
    if (out.length >= 10) break;
    if (typeof f !== 'object' || f === null) continue;
    const { h, n, s, m, w, ht, t } = f;
    if (!isHash(h) || typeof n !== 'string' || !validFileName(n)) continue;
    if (!Number.isSafeInteger(s) || (s as number) < 1 || out.some((x) => x.h === h)) continue;
    const file: MetaFile = { h, n, s: s as number, m: typeof m === 'string' ? m.slice(0, 100) : 'application/octet-stream' };
    if (isSide(w) && isSide(ht)) Object.assign(file, { w, ht });
    if (isHash(t)) file.t = t;
    if (f.sp === true) file.sp = true;
    out.push(file);
  }
  return out;
}

/** Bytes of the files of one ephemeral message (`ephemeral::MAX_BYTES` in the core). */
const EPH_FILES_BYTES = 8 * 1024 * 1024;

/**
 * The files an ephemeral message's `meta`, read, lists; null when it is anything but
 * `{"files":[…]}` of valid files with nothing else about them, as `ephemeral::files` in the core has it.
 */
export function ephFiles(meta: Record<string, unknown> | null): MetaFile[] | null {
  const raw = meta?.files;
  if (!meta || !Array.isArray(raw) || Object.keys(meta).some((k) => k !== 'files')) return null;
  const sound = (raw as unknown[]).every((f) => {
    if (typeof f !== 'object' || f === null || Object.keys(f).some((k) => !['n', 's', 'h', 'm', 'sp'].includes(k))) return false;
    const { n, m, sp } = f as Record<string, unknown>;
    // Nothing that turns the text around: a name would show another ending than it has.
    if (typeof n !== 'string' || /[\u202A-\u202E\u2066-\u2069\u2028\u2029]/u.test(n)) return false;
    const bytes = typeof m === 'string' ? new TextEncoder().encode(m).length : 0;
    return bytes >= 1 && bytes <= 100 && (sp === undefined || sp === true);
  });
  const files = parseMetaFiles(raw);
  const whole = files.length > 0 && files.length === raw.length && files.reduce((a, f) => a + f.s, 0) <= EPH_FILES_BYTES;
  return sound && whole ? files : null;
}

/**
 * A message's files as one line, where its text would stand and it has none: "📎 holiday.jpg", "📎 3 files".
 * `many` gives the counted text; the English default keeps this file free of the interface's words.
 */
export function filesLabel(meta: string | undefined, many: (count: number) => string = (count) => `${count} files`): string {
  let files: MetaFile[] = [];
  try {
    files = parseMetaFiles(JSON.parse(meta ?? '{}')?.files);
  } catch {
    // Not JSON: no files to name.
  }
  if (files.length === 0) return '';
  return files.length === 1 ? `📎 ${files[0].n}` : `📎 ${many(files.length)}`;
}

/** The type a checked picture is shown as, from its own first bytes: one of five picture types, else an opaque file. */
export function pictureType(b: Uint8Array): string {
  const at = (i: number, text: string) => [...text].every((c, j) => b[i + j] === c.charCodeAt(0));
  if (at(0, '\x89PNG')) return 'image/png';
  if (b[0] === 0xff && b[1] === 0xd8 && b[2] === 0xff) return 'image/jpeg';
  if (at(0, 'GIF8')) return 'image/gif';
  if (at(0, 'RIFF') && at(8, 'WEBP')) return 'image/webp';
  if (at(4, 'ftypavif') || at(4, 'ftypavis')) return 'image/avif';
  return 'application/octet-stream';
}

/**
 * The largest file that is fetched whole and held against its signed hash before it is saved or
 * played. It is in memory for that, for a moment twice; a server takes 25 MB an upload unless
 * its operator says otherwise. A larger file can only be had from the server as it sends it,
 * and is marked as not checked.
 */
export const CHECKED_MAX = 64 * 1024 * 1024;
/** The same for a thumbnail, which this app makes at 64 kB and a server holds to that. */
export const THUMB_MAX = 1024 * 1024;
/** How often a file the server is slowing down (429) is asked for again before it counts as not loaded. */
export const SLOWED = 8;

/**
 * The bytes of an answer, or null once there are more than `max`. Read piece by piece and given
 * up at the bound: what the answer says of its own length is the server's word, and one that
 * says nothing and never ends would otherwise be read for as long as it sends.
 */
export async function bodyUpTo(res: Response, max: number): Promise<Uint8Array | null> {
  const reader = res.body?.getReader();
  if (!reader) return new Uint8Array(0);
  const told = Number(res.headers.get('content-length') ?? 0);
  const parts: Uint8Array[] = [];
  let total = 0;
  for (;;) {
    if (told > max || total > max) {
      void reader.cancel().catch(() => {});
      return null;
    }
    const { done, value } = await reader.read();
    if (done) break;
    parts.push(value);
    total += value.length;
  }
  const bytes = new Uint8Array(total);
  let at = 0;
  for (const p of parts) {
    bytes.set(p, at);
    at += p.length;
  }
  return bytes;
}

/**
 * The type a checked file is played under: what its sender signed, if that is a kind of sound or
 * film and nothing else. Whatever it says, such a type is played or not; it is never a page.
 */
export function mediaType(m: unknown): string | null {
  return typeof m === 'string' && /^(?:audio|video)\/[a-z0-9.+-]{1,60}$/i.test(m) ? m.toLowerCase() : null;
}

const SOUNDS = new Map([
  ['mp3', 'audio/mpeg'],
  ['m4a', 'audio/mp4'],
  ['m4b', 'audio/mp4'],
  ['aac', 'audio/aac'],
  ['ogg', 'audio/ogg'],
  ['oga', 'audio/ogg'],
  ['opus', 'audio/ogg'],
  ['flac', 'audio/flac'],
  ['wav', 'audio/wav'],
  ['weba', 'audio/webm'],
  ['mka', 'audio/x-matroska'],
]);
const FILMS = new Map([
  ['mp4', 'video/mp4'],
  ['m4v', 'video/mp4'],
  ['mov', 'video/quicktime'],
  ['mkv', 'video/x-matroska'],
  ['webm', 'video/webm'],
]);
/** Types that say nothing of what a file is. */
const VAGUE = ['', 'application/octet-stream', 'application/ogg'];

/**
 * The type a file is played as, if it is a sound or a film: what its sender signed, or by the
 * ending of its name (signed as well) where the type says nothing, as when a system does not know
 * the ending. A sound's ending wins over a film's type: `.m4a` and `.mka` are sounds in a film's
 * container. `played_type` in `native/src/fetch.rs`, case for case.
 */
export function playedType(m: unknown, name: string): string | null {
  const ending = name.slice(name.lastIndexOf('.') + 1 || name.length).toLowerCase();
  const sound = SOUNDS.get(ending);
  const said = mediaType(m);
  if (said) return (said.startsWith('video/') && sound) || said;
  if (typeof m !== 'string' || !VAGUE.includes(m.toLowerCase())) return null;
  return sound ?? FILMS.get(ending) ?? null;
}

/**
 * The type a file held whole is shown or played as: a picture by its own first bytes, a sound or
 * film as in any message, all else an opaque file. Never a page.
 */
export function heldType(bytes: Uint8Array, f: { m: string; n: string }): string {
  const picture = pictureType(bytes);
  return picture.startsWith('image/') ? picture : (playedType(f.m, f.n) ?? picture);
}

/** The type a file is sent under: the browser's word for it, else by its name, else none in particular. */
export function sentType(file: { type: string; name: string }): string {
  return (file.type || playedType('', file.name) || 'application/octet-stream').slice(0, 100);
}

/**
 * The name the server has a message's file under, where that is another than its author signed
 * and can be shown as a name. A file can be renamed in the file browser, so the two may differ
 * honestly; which of them the author's is must not be the server's to choose.
 */
export function filedAs(signed: string, served: unknown): string | undefined {
  return typeof served === 'string' && served !== signed && validFileName(served) && safeFileName(served) === served ? served : undefined;
}

const THUMB_EDGE = 480;
const THUMB_BYTES = 64 * 1024;

/** A small picture of `file`, or null when the browser cannot decode it. `w` and `h` are the original's as displayed: with 'from-image' the bitmap is already turned upright. */
export async function thumbnail(file: Blob): Promise<{ blob: Blob; w: number; h: number } | null> {
  const bmp = await createImageBitmap(file, { imageOrientation: 'from-image' }).catch(() => null);
  if (!bmp) return null;
  try {
    const { width: w, height: h } = bmp;
    if (!w || !h || w > 65535 || h > 65535) return null;
    const scale = Math.min(1, THUMB_EDGE / Math.max(w, h));
    const canvas = document.createElement('canvas');
    canvas.width = Math.max(1, Math.round(w * scale));
    canvas.height = Math.max(1, Math.round(h * scale));
    canvas.getContext('2d')?.drawImage(bmp, 0, 0, canvas.width, canvas.height);
    const toBlob = (type: string, q: number) => new Promise<Blob | null>((ok) => canvas.toBlob(ok, type, q));
    for (const type of ['image/webp', 'image/jpeg']) {
      for (const q of [0.85, 0.7, 0.5, 0.3]) {
        const blob = await toBlob(type, q);
        // A browser that cannot encode webp hands back png: try the next type.
        if (blob && blob.type === type && blob.size <= THUMB_BYTES) return { blob, w, h };
      }
    }
    return null;
  } finally {
    bmp.close();
  }
}

/** Every folder of a channel, each straight after its parent: a folder implies the ones above it. */
export function folderTree(folders: string[]): string[] {
  const all = new Set(['/']);
  for (const f of folders) {
    for (let at = f; at !== '/'; at = at.slice(0, at.lastIndexOf('/')) || '/') all.add(at);
  }
  // Compared name by name: sorting the whole string would put `/a-b` between `/a` and `/a/b`.
  const parts = (f: string) => (f === '/' ? [] : f.slice(1).split('/'));
  return [...all].sort((a, b) => {
    const x = parts(a);
    const y = parts(b);
    for (let i = 0; i < Math.min(x.length, y.length); i++) if (x[i] !== y[i]) return x[i] < y[i] ? -1 : 1;
    return x.length - y.length;
  });
}
