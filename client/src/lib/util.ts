import { dateFormat, formatNumber, t } from './i18n.svelte';
import { CARD_WIDE, cardCut, fitsCard } from './look';
import { nameProblem } from './protocol';

/** One place after the point, or after the comma where the language writes one. */
export const ONE_DECIMAL = { minimumFractionDigits: 1, maximumFractionDigits: 1 };

const HEX = '0123456789abcdef';

export function toHex(bytes: Uint8Array): string {
  let out = '';
  for (let i = 0; i < bytes.length; i++) {
    out += HEX[bytes[i] >> 4] + HEX[bytes[i] & 15];
  }
  return out;
}

export function fromHex(hex: string): Uint8Array {
  if (hex.length % 2 !== 0 || !/^[0-9a-fA-F]*$/.test(hex)) throw new Error('invalid hex');
  const out = new Uint8Array(hex.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  return out;
}

export function randomBytes(n: number): Uint8Array {
  const b = new Uint8Array(n);
  crypto.getRandomValues(b);
  return b;
}

export const randomHex = (n: number) => toHex(randomBytes(n));

const utf8 = new TextEncoder();
export const utf8Bytes = (s: string) => utf8.encode(s);

const CROCKFORD = '0123456789ABCDEFGHJKMNPQRSTVWXYZ';

/** ULID: 48-bit ms timestamp + 80 random bits, Crockford base32 (26 chars). */
export function ulid(now = Date.now()): string {
  let out = '';
  let t = now;
  for (let i = 0; i < 10; i++) {
    out = CROCKFORD[t % 32] + out;
    t = Math.floor(t / 32);
  }
  const rnd = randomBytes(16);
  for (let i = 0; i < 16; i++) out += CROCKFORD[rnd[i] & 31];
  return out;
}

export function loadJson<T>(key: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(key);
    if (raw == null) return fallback;
    return JSON.parse(raw) as T;
  } catch {
    return fallback;
  }
}

/** Whether it was stored. */
/** Whether anything was ever kept under `key`, a kept "nothing" included. */
export function hasStored(key: string): boolean {
  try {
    return localStorage.getItem(key) !== null;
  } catch {
    return false;
  }
}

export function saveJson(key: string, value: unknown): boolean {
  try {
    localStorage.setItem(key, JSON.stringify(value));
    return true;
  } catch {
    // Storage full or blocked: the app keeps working for this session.
    return false;
  }
}

/** Whether anything can be stored here at all: a full storage can, a blocked one cannot. */
export function canStore(): boolean {
  try {
    if (localStorage.length > 0) return true;
    localStorage.setItem('schatter.try', '1');
    localStorage.removeItem('schatter.try');
    return true;
  } catch {
    return false;
  }
}

/** Lets go of something kept under a key that is no longer used. */
export function forgetJson(key: string): void {
  try {
    localStorage.removeItem(key);
  } catch {
    // Storage blocked: there is nothing to let go of.
  }
}

/** Stable hue (0-359) derived from an id, used for avatar colors. */
export function hueOf(id: string): number {
  let h = 2166136261;
  for (let i = 0; i < id.length; i++) {
    h ^= id.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return (h >>> 0) % 360;
}

/** Eyes for the faces of people without a picture; which pair is theirs follows from their key. */
const EYES: [string, string][] = [
  ['*', '*'],
  ['^', '^'],
  ['•', '•'],
  ['o', 'o'],
  ['°', '°'],
  ['-', '-'],
  ['>', '<'],
  ['=', '='],
  ["'", "'"],
  ['¬', '¬'],
];
/** Mouths in the order a talking face goes through them; closed is `_`. */
export const TALKING = ['o', 'O', 'u', 'o', '.', 'O', 'u', '_'];

/** A face like `*_*` for the person with this key, with the given mouth. */
export function faceOf(id: string, mouth = '_'): string {
  const [left, right] = EYES[hueOf(id) % EYES.length];
  return left + mouth + right;
}

/** An eye of a bot's face, on a face 36 wide. */
export interface BotEye {
  x: number;
  y: number;
  w: number;
  h: number;
  hollow?: boolean;
}
const BOT_EYES: [BotEye, BotEye][] = [
  [{ x: 9, y: 11.5, w: 6, h: 6 }, { x: 21, y: 11.5, w: 6, h: 6 }],
  [{ x: 9, y: 11.5, w: 6, h: 6, hollow: true }, { x: 21, y: 11.5, w: 6, h: 6, hollow: true }],
  [{ x: 8, y: 13, w: 8, h: 4 }, { x: 20, y: 13, w: 8, h: 4 }],
  [{ x: 9.5, y: 10.5, w: 4, h: 8 }, { x: 22.5, y: 10.5, w: 4, h: 8 }],
  [{ x: 9, y: 11.5, w: 6, h: 6, hollow: true }, { x: 21, y: 13, w: 6, h: 3 }],
];
/** How far a bot's mouth is open for each mouth of `TALKING`. */
export const BOT_MOUTH: Record<string, number> = { _: 2, '.': 2, u: 3, o: 4, O: 6 };

/** The square eyes of the bot with this key: the same for everyone, like `faceOf`. */
export const botEyes = (id: string): [BotEye, BotEye] => BOT_EYES[hueOf(id) % BOT_EYES.length];

export function initials(name: string): string {
  const parts = name.trim().split(/\s+/).filter(Boolean);
  if (parts.length === 0) return '?';
  const first = [...parts[0]][0] ?? '?';
  const second = parts.length > 1 ? ([...parts[parts.length - 1]][0] ?? '') : '';
  return (first + second).toUpperCase();
}

export const shortId = (id: string) => `${id.slice(0, 4)}·${id.slice(4, 8)}`;

/**
 * A person's key as it is shown to be compared: 16 hex in four groups, as the native client shows
 * it. Eight could be ground out by someone who wants a key that looks like another's.
 */
export const fingerprint = (id: string) => (id.slice(0, 16).match(/.{1,4}/g) ?? []).join(' ');

/**
 * A checkbox or a select shows what was just clicked, which is not yet what is so: the server
 * may refuse (a budget, a limit, a rule). Once it had time to answer, the control is set to what
 * is known, so a change that was not made does not go on looking made.
 */
export function settle(control: HTMLInputElement | HTMLSelectElement, known: () => boolean | string): void {
  setTimeout(() => {
    if (!control.isConnected) return;
    const now = known();
    if (control instanceof HTMLInputElement && typeof now === 'boolean') control.checked = now;
    else if (typeof now === 'string') control.value = now;
  }, 1500);
}

/** A name as it is sent: line breaks and other control characters become spaces, a run of spaces one, none at the ends. */
export function cleanName(raw: string): string {
  // eslint-disable-next-line no-control-regex
  return raw.replace(/[\x00-\x1f\x7f-\x9f]/g, ' ').replace(/\s+/g, ' ').trim();
}

/** What to tell someone whose name a server that allows `max` characters would refuse, or null where it takes it. */
export function nameError(name: string, max: number): string | null {
  switch (nameProblem(name, max)) {
    case 'empty':
      return t('core.name.empty');
    case 'long':
      return t('core.name.long', { max });
    case 'invisible':
      return t('core.name.invisible');
    default:
      return null;
  }
}

// Dates are written the way the chosen language writes them, not the way the browser's does.
const timeFmt = () => dateFormat('time', { hour: '2-digit', minute: '2-digit' });
const dayFmt = () => dateFormat('day', { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
const shortDayFmt = () => dateFormat('shortDay', { day: 'numeric', month: 'short', year: 'numeric' });
const fullFmt = () => dateFormat('full', { dateStyle: 'medium', timeStyle: 'medium' });

export const formatTime = (ms: number) => timeFmt().format(ms);

/** A length of time in the two largest units that matter: `2 h 5 min`, `40 s`. */
export function formatSpan(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m} min`;
  const h = Math.floor(m / 60);
  if (h < 48) return m % 60 ? `${h} h ${m % 60} min` : `${h} h`;
  return `${Math.floor(h / 24)} d ${h % 24} h`;
}

export function formatBytes(n: number): string {
  if (n < 1024) return `${Math.round(n)} B`;
  if (n < 1024 * 1024) return `${formatNumber(n / 1024, ONE_DECIMAL)} KB`;
  return `${formatNumber(n / 1024 / 1024, ONE_DECIMAL)} MB`;
}

const PICTURE_SIDE = 256;
/** Longer side of a picture that keeps its shape (a server's). */
const WIDE_SIDE = 640;

/**
 * Turns a chosen file into the picture that is uploaded, as a `data:` URL.
 * PNG and JPEG are scaled down, and cut to a square unless `shape` is
 * `keep`. A GIF is sent as it is, because redrawing it would stop it moving,
 * so it has to fit by itself.
 */
export async function preparePicture(
  file: File,
  maxBytes: number,
  maxSide: number,
  shape: 'square' | 'keep' = 'square',
): Promise<string> {
  if (!['image/png', 'image/jpeg', 'image/gif'].includes(file.type)) {
    throw new Error(t('core.picture.type'));
  }
  const url = URL.createObjectURL(file);
  try {
    const img = new Image();
    img.src = url;
    await img.decode().catch(() => {
      throw new Error(t('core.picture.unreadableFile'));
    });
    let blob: Blob = file;
    if (file.type === 'image/gif') {
      if (img.naturalWidth > maxSide || img.naturalHeight > maxSide) {
        throw new Error(t('core.picture.gifSize', { pixels: maxSide }));
      }
    } else {
      const { naturalWidth: w, naturalHeight: h } = img;
      const canvas = document.createElement('canvas');
      const draw = canvas.getContext('2d');
      if (shape === 'keep') {
        const scale = Math.min(1, Math.min(WIDE_SIDE, maxSide) / Math.max(w, h));
        canvas.width = Math.max(1, Math.round(w * scale));
        canvas.height = Math.max(1, Math.round(h * scale));
        draw?.drawImage(img, 0, 0, canvas.width, canvas.height);
      } else {
        const side = Math.min(PICTURE_SIDE, w, h);
        const cut = Math.min(w, h);
        canvas.width = canvas.height = side;
        draw?.drawImage(img, (w - cut) / 2, (h - cut) / 2, cut, cut, 0, 0, side, side);
      }
      const made = await new Promise<Blob | null>((done) => canvas.toBlob(done, file.type, 0.9));
      if (!made) throw new Error(t('core.picture.notPrepared'));
      blob = made;
    }
    if (blob.size > maxBytes) {
      throw new Error(t('core.picture.tooLarge', { size: Math.floor(maxBytes / 1024) }));
    }
    return await new Promise<string>((done, fail) => {
      const reader = new FileReader();
      reader.onload = () => done(String(reader.result));
      reader.onerror = () => fail(new Error(t('core.picture.notRead')));
      reader.readAsDataURL(blob);
    });
  } finally {
    URL.revokeObjectURL(url);
  }
}

/**
 * Turns a chosen file into the picture behind a card, as a `data:` URL: a wide band, at least
 * twice and at most four times as wide as high, within `maxW` by `maxH` pixels and `maxBytes`.
 * PNG and JPEG are cut about their middle as far as the shape asks, and made smaller until
 * they fit. A GIF is sent as it is, as with `preparePicture`, so it has to fit by itself.
 */
export async function prepareCard(file: File, maxBytes: number, maxW: number, maxH: number): Promise<string> {
  if (!['image/png', 'image/jpeg', 'image/gif'].includes(file.type)) {
    throw new Error(t('core.picture.type'));
  }
  const url = URL.createObjectURL(file);
  try {
    const img = new Image();
    img.src = url;
    await img.decode().catch(() => {
      throw new Error(t('core.picture.unreadableFile'));
    });
    const { naturalWidth: w, naturalHeight: h } = img;
    let blob: Blob | null = null;
    if (file.type === 'image/gif') {
      if (!fitsCard(w, h, maxW, maxH)) throw new Error(t('core.card.gifShape', { width: maxW, height: maxH }));
      blob = file;
    } else {
      // Smaller, and at last as a JPEG, until it is no heavier than the server takes.
      const tries: [wide: number, type: string, quality: number][] = [
        [CARD_WIDE, file.type, 0.9],
        [640, file.type, 0.85],
        [CARD_WIDE, 'image/jpeg', 0.85],
        [640, 'image/jpeg', 0.8],
        [480, 'image/jpeg', 0.7],
      ];
      for (const [wide, type, quality] of tries) {
        const cut = cardCut(w, h, maxW, maxH, wide);
        if (!cut) throw new Error(t('core.card.shape'));
        const canvas = document.createElement('canvas');
        canvas.width = cut.dw;
        canvas.height = cut.dh;
        canvas.getContext('2d')?.drawImage(img, cut.sx, cut.sy, cut.sw, cut.sh, 0, 0, cut.dw, cut.dh);
        const made = await new Promise<Blob | null>((done) => canvas.toBlob(done, type, quality));
        if (!made) throw new Error(t('core.picture.notPrepared'));
        blob = made;
        if (made.size <= maxBytes) break;
      }
    }
    if (!blob || blob.size > maxBytes) {
      throw new Error(t('core.picture.tooLarge', { size: Math.floor(maxBytes / 1024) }));
    }
    const ready = blob;
    return await new Promise<string>((done, fail) => {
      const reader = new FileReader();
      reader.onload = () => done(String(reader.result));
      reader.onerror = () => fail(new Error(t('core.picture.notRead')));
      reader.readAsDataURL(ready);
    });
  } finally {
    URL.revokeObjectURL(url);
  }
}
export const formatFull = (ms: number) => fullFmt().format(ms);

export function dayKey(ms: number): string {
  const d = new Date(ms);
  return `${d.getFullYear()}-${d.getMonth()}-${d.getDate()}`;
}

export function formatDay(ms: number, short = false): string {
  const today = new Date();
  const key = dayKey(ms);
  if (key === dayKey(today.getTime())) return t('core.day.today');
  if (key === dayKey(today.getTime() - 86400000)) return t('core.day.yesterday');
  return (short ? shortDayFmt() : dayFmt()).format(ms);
}

/** The day in few letters, for where there is one line: `17. Nov. 2026`. */
export const formatDayShort = (ms: number) => formatDay(ms, true);
/** The day written out, whichever day it is. */
export const formatDate = (ms: number) => dayFmt().format(ms);

export { parseHashParams, parseServerAddress, plainHttpRefused, privateHost, refusedHere, type ParsedAddress } from './address';

/** Accepts a bare invite code or a full invite link and returns the code. */
export function extractInviteCode(input: string): string {
  const raw = input.trim();
  const idx = raw.indexOf('invite=');
  if (idx >= 0) return raw.slice(idx + 7).split(/[&#\s]/)[0];
  return raw;
}

export async function copyText(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    /* fall through */
  }
  try {
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.style.position = 'fixed';
    ta.style.opacity = '0';
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand('copy');
    ta.remove();
    return ok;
  } catch {
    return false;
  }
}
