// Conversations sealed between their two people (feature `dm_enc`), as docs/design/dm-encryption.md
// lays down. The Rust side is core/src/dm.rs, and core/tests/dm-vectors.json holds both to the same
// bytes. No cryptography is made here: X25519, HKDF and XChaCha20-Poly1305 are noble's. Free of the
// app, so that the tests can load it.
import { xchacha20poly1305 } from '@noble/ciphers/chacha.js';
import { ed25519, x25519 } from '@noble/curves/ed25519.js';
import { hkdf } from '@noble/hashes/hkdf.js';
import { sha256 } from '@noble/hashes/sha2.js';

/** The newest form of sealed text this client reads (`enc` in a message's `meta`): `proto::DM_ENC`. */
export const DM_ENC = 1;
/** What a text is filled up to before it is sealed, in bytes: all that shows of its length. */
export const SEALED_SIZES = [128, 256, 512, 1024, 2048, 4096, 8192, 16_384, 24_576];
const NONCE = 24;
/** Bytes a seal adds: its nonce before, its tag after. */
const SEAL_LEN = NONCE + 16;
/** Characters of the longest sealed text, in base64. */
export const MAX_SEALED_LEN = 4 * Math.ceil((SEALED_SIZES[SEALED_SIZES.length - 1] + SEAL_LEN) / 3);
/** A file is filled up to a multiple of this before it is sealed. */
const FILE_STEP = 16 * 1024;
/** Bytes of the `meta` inside, as a server allows outside. */
const MAX_INNER_META = 4096;
/** Characters of a text, as a server allows in the clear: of a sealed one it cannot count them. */
export const MAX_CHARS = 4000;
/** Bytes of the files of one ephemeral message, as they go over the wire: `ephemeral::MAX_BYTES`. */
const MAX_FILES_BYTES = 8 * 1024 * 1024;
/** What of a message's `meta` is content and goes inside: a bot's commands, an invitation to a game. */
const INNER = ['cmds', 'game'];

const USER_ID = /^[0-9a-f]{64}$/;
const HASH = USER_ID;
const utf8 = (s: string) => new TextEncoder().encode(s);

export function toBase64(bytes: Uint8Array): string {
  let s = '';
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

/** Throws on what is not base64. */
export function fromBase64(text: string): Uint8Array<ArrayBuffer> {
  const s = atob(text);
  const out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i);
  return out;
}

const bytesOf = (hex: string) => Uint8Array.from(hex.match(/../g) ?? [], (b) => parseInt(b, 16));

/** The id of the conversation of two members, as the server derives it. */
export function dmChannelId(serverId: string, a: string, b: string): string {
  const [low, high] = a <= b ? [a, b] : [b, a];
  const digest = sha256(utf8(`schatter-dm-v1\n${serverId}\n${low}\n${high}`));
  return Array.from(digest.subarray(0, 12), (x) => x.toString(16).padStart(2, '0')).join('');
}

/** How a message came: sealed and opened, or sealed and not to be opened here. In the clear: neither. */
export type Seal = 'open' | 'shut';

/** What a seal is for. It is bound to it, so that nothing sealed as one opens as another. */
export type Purpose = 'msg' | 'edit' | 'eph';

/** Whether a text has more characters than one can. An emoji is one, as the server counts. */
const tooLong = (text: string) => text.length > MAX_CHARS && [...text].length > MAX_CHARS;

/** Whether `text` says nothing: white space alone, by what either client takes for it (Rust has U+0085 for some). */
export const blank = (text: string): boolean => /^[\s\u0085\ufeff]*$/.test(text);

/** The bytes a file of `size` takes once it is sealed. */
export const sealedFileLen = (size: number): number => Math.ceil(size / FILE_STEP) * FILE_STEP + SEAL_LEN;

/** The bytes without the zeros they were filled up with; null where they are not zeros. */
function unpad(plain: Uint8Array<ArrayBuffer>, from: number, len: number): Uint8Array<ArrayBuffer> | null {
  if (from + len > plain.length) return null;
  for (let i = from + len; i < plain.length; i++) if (plain[i] !== 0) return null;
  return plain.subarray(from, from + len);
}

/** Whether a text can be sealed, and so be opened: the same for both, or what went out would open for nobody. */
const fits = (meta: string, text: string): boolean => utf8(meta).length <= MAX_INNER_META && !text.includes('\0') && !tooLong(text);

/** What two people seal with: one key for each pair on each server. */
export class Conversation {
  readonly #key: Uint8Array;
  readonly #server: string;
  readonly channel: string;

  private constructor(key: Uint8Array, server: string, channel: string) {
    this.#key = key;
    this.#server = server;
    this.channel = channel;
  }

  /**
   * The conversation of the identity with `secret` (its seed, in hex) and id `me` with `peer`. Null
   * where the two have no secret: `peer` is no key, or one of small order, with which everyone
   * comes to the same.
   */
  static of(secret: string, me: string, server: string, peer: string): Conversation | null {
    if (!USER_ID.test(peer) || !USER_ID.test(me) || peer === me || /[\n\r]/.test(server)) return null;
    try {
      // In the one spelling a point has, as a signature's key is held to (verify.ts).
      const theirs = ed25519.Point.fromBytes(bytesOf(peer), false);
      if (theirs.isSmallOrder()) return null;
      const mine = ed25519.utils.toMontgomerySecret(bytesOf(secret));
      // noble refuses a result of all zeros.
      const shared = x25519.getSharedSecret(mine, ed25519.utils.toMontgomery(theirs.toBytes()));
      const channel = dmChannelId(server, me, peer);
      const [low, high] = me <= peer ? [me, peer] : [peer, me];
      const key = hkdf(sha256, shared, utf8('schatter-dm-v1'), utf8(`schatter-dm-key-v1\n${server}\n${channel}\n${low}\n${high}`), 32);
      shared.fill(0);
      mine.fill(0);
      return new Conversation(key, server, channel);
    } catch {
      return null;
    }
  }

  #bound(what: string, author: string, id: string): Uint8Array {
    return utf8(`schatter-dm-${what}\n${this.#server}\n${this.channel}\n${author}\n${id}`);
  }

  #put(bound: Uint8Array, plain: Uint8Array, nonce: Uint8Array): Uint8Array<ArrayBuffer> {
    const sealed = xchacha20poly1305(this.#key, nonce, bound).encrypt(plain);
    const out = new Uint8Array(NONCE + sealed.length);
    out.set(nonce);
    out.set(sealed, NONCE);
    return out;
  }

  #take(bound: Uint8Array, sealed: Uint8Array): Uint8Array<ArrayBuffer> {
    return xchacha20poly1305(this.#key, sealed.subarray(0, NONCE), bound).decrypt(sealed.subarray(NONCE)) as Uint8Array<ArrayBuffer>;
  }

  /**
   * A text of `author`, one of the two, with the part of its `meta` that is nobody else's; null for
   * more than fits. `nonce` is chance, and given by the tests alone.
   */
  seal(what: Purpose, author: string, id: string, meta: string, text: string, nonce = crypto.getRandomValues(new Uint8Array(NONCE))): string | null {
    if (/[\n\r]/.test(meta) || !fits(meta, text)) return null;
    const inside = utf8(`${meta}\n${text}`);
    const size = SEALED_SIZES.find((s) => inside.length + 2 <= s);
    if (size === undefined) return null;
    const plain = new Uint8Array(size);
    plain[0] = inside.length >> 8;
    plain[1] = inside.length & 255;
    plain.set(inside, 2);
    return toBase64(this.#put(this.#bound(`${what}-v1`, author, id), plain, nonce));
  }

  /**
   * The `meta` and the text inside, or null for whatever is not a text that `author` sealed as this,
   * under this id. What is inside is held to what a server holds a sender to: nobody else could.
   */
  open(what: Purpose, author: string, id: string, content: string): { meta: string; text: string } | null {
    if (content.length > MAX_SEALED_LEN) return null;
    try {
      const sealed = fromBase64(content);
      if (!SEALED_SIZES.includes(sealed.length - SEAL_LEN) || toBase64(sealed) !== content) return null;
      const plain = this.#take(this.#bound(`${what}-v1`, author, id), sealed);
      const bytes = unpad(plain, 2, (plain[0] << 8) | plain[1]);
      if (!bytes) return null;
      const inside = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes);
      const at = inside.indexOf('\n');
      const meta = inside.slice(0, at);
      const text = inside.slice(at + 1);
      if (at < 0 || meta.includes('\r') || !fits(meta, text)) return null;
      return { meta, text };
    } catch {
      return null;
    }
  }

  /** A file of an ephemeral message, the `at`th of its list, as it goes out. */
  sealFile(author: string, id: string, at: number, data: Uint8Array, nonce = crypto.getRandomValues(new Uint8Array(NONCE))): Uint8Array<ArrayBuffer> {
    const plain = new Uint8Array(sealedFileLen(data.length) - SEAL_LEN);
    plain.set(data);
    return this.#put(this.#bound('file-v1', author, `${id}\n${at}`), plain, nonce);
  }

  /** The file of `size` bytes inside. */
  openFile(author: string, id: string, at: number, size: number, sealed: Uint8Array): Uint8Array<ArrayBuffer> | null {
    if (sealedFileLen(size) !== sealed.length) return null;
    try {
      return unpad(this.#take(this.#bound('file-v1', author, `${id}\n${at}`), sealed), 0, size);
    } catch {
      return null;
    }
  }
}

/** How deep a value may lie, as Rust's reader takes it. */
const MAX_DEPTH = 127;

/** Whether Rust reads this as well: no halves of a character, no number beyond all numbers, not too deep. */
function readable(v: unknown, depth = 1): boolean {
  if (typeof v === 'string') return !/\p{Surrogate}/u.test(v);
  if (typeof v === 'number') return Number.isFinite(v);
  if (typeof v !== 'object' || v === null) return true;
  return depth <= MAX_DEPTH && Object.entries(v).every(([k, x]) => readable(k) && readable(x, depth + 1));
}

/** The object `meta` is, or null: what one client shows, the other does not call damaged. */
export function object(meta: string | undefined): Record<string, unknown> | null {
  if (meta === undefined) return null;
  try {
    const m = JSON.parse(meta) as unknown;
    return typeof m === 'object' && m !== null && !Array.isArray(m) && readable(m) ? (m as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}

/**
 * Whether what carries this `meta` came sealed, in whatever form. One that does not read and has
 * `enc` in it somewhere counts as sealed too: what it carries is not for anyone to read as a text.
 */
export function isSealed(meta: string | undefined): boolean {
  if (meta === undefined) return false;
  const m = object(meta);
  if (m) return Object.hasOwn(m, 'enc');
  // A key can be written with escapes, too.
  return meta.replace(/\\u([0-9a-f]{4})/gi, (_, code: string) => String.fromCharCode(parseInt(code, 16))).includes('enc');
}

/** What is left to be seen of the `meta` of one that is not to be opened: what it answers. */
export function answersOnly(meta: string | undefined): string | undefined {
  const re = object(meta)?.re;
  return typeof re === 'string' ? JSON.stringify({ re }) : undefined;
}

/**
 * A `meta` in two: what the server sees of it, and what goes inside. Whom it mentions is left out:
 * a conversation has one other person. Null where that cannot be done: there is a file in it, which
 * would be left out without a word, or it cannot be read.
 */
export function splitMeta(meta: string | undefined): { outer: string; inner: string } | null {
  const m = meta === undefined ? {} : object(meta);
  if (!m || m.files !== undefined) return null;
  const inner = Object.fromEntries(INNER.filter((k) => m[k] !== undefined).map((k) => [k, m[k]]));
  const outer = typeof m.re === 'string' ? { re: m.re, enc: DM_ENC } : { enc: DM_ENC };
  return { outer: JSON.stringify(outer), inner: Object.keys(inner).length ? JSON.stringify(inner) : '' };
}

/** The two put together again, as a message that was never sealed has them. Null where they do not read. */
export function joinMeta(outer: string | undefined, inner: string): { meta: string | undefined } | null {
  const o = object(outer);
  const i = inner === '' ? {} : object(inner);
  if (o?.enc !== DM_ENC || !i) return null;
  const all = Object.fromEntries(INNER.filter((k) => Object.hasOwn(i, k)).map((k) => [k, i[k]]));
  if (typeof o.re === 'string') all.re = o.re;
  return { meta: Object.keys(all).length ? JSON.stringify(all) : undefined };
}

/** What goes over the wire of a sealed file: its size and its SHA-256. */
export interface SealedFile {
  s: number;
  h: string;
}

/** All a server needs of the files of a sealed ephemeral message. */
export const outerFiles = (files: SealedFile[]): string => JSON.stringify(files.length ? { enc: DM_ENC, files } : { enc: DM_ENC });

/** The same, read; null for anything else. */
export function readOuterFiles(meta: string | undefined): SealedFile[] | null {
  const m = object(meta);
  if (m?.enc !== DM_ENC || Object.keys(m).some((k) => k !== 'enc' && k !== 'files')) return null;
  if (m.files === undefined) return [];
  if (!Array.isArray(m.files) || m.files.length < 1 || m.files.length > 10) return null;
  const out: SealedFile[] = [];
  let total = 0;
  for (const f of m.files as Record<string, unknown>[]) {
    if (!f || !Number.isSafeInteger(f.s) || (f.s as number) < 1 || typeof f.h !== 'string' || !HASH.test(f.h)) return null;
    total += f.s as number;
    if (total > MAX_FILES_BYTES) return null;
    out.push({ s: f.s as number, h: f.h });
  }
  return out;
}

/** Digits of an id that are kept. An id that begins alike counts as remembered too: that leads to a seal. */
const PIN_LEN = 16;
/** People, and conversations, remembered of one server; people as the core has it (`Pins::MOST`). */
export const PINS_MOST = 4096;

/** Where a list is kept: what was written the last time, by this window or another, and how to write it. */
export interface Place {
  read(): unknown;
  write(text: string): void;
}

/** The starts of ids, run together where they are kept. */
class Starts {
  readonly #kept = new Set<string>();
  readonly #place: Place;
  #last: unknown;
  /** Goes up with every id added, here or by another window. */
  changes = 0;

  constructor(place: Place) {
    this.#place = place;
    this.look();
  }

  get full(): boolean {
    return this.#kept.size >= PINS_MOST;
  }

  /** What another window wrote meanwhile. Anything that is no list of ids is passed over. */
  look(): void {
    const text = this.#place.read();
    if (text === this.#last) return;
    this.#last = text;
    if (typeof text !== 'string' || !/^[0-9a-f]*$/.test(text)) return;
    for (let i = 0; i + PIN_LEN <= text.length; i += PIN_LEN) this.#put(text.slice(i, i + PIN_LEN));
  }

  #put(start: string): boolean {
    if (this.full || this.#kept.has(start)) return false;
    this.#kept.add(start);
    this.changes += 1;
    return true;
  }

  has(id: string): boolean {
    return this.#kept.has(id.slice(0, PIN_LEN));
  }

  add(ids: string[]): void {
    if (ids.every((id) => this.has(id))) return;
    // Whom another window has seen meanwhile is not written over.
    this.look();
    let more = false;
    for (const id of ids) more = this.#put(id.slice(0, PIN_LEN)) || more;
    if (!more) return;
    this.#last = [...this.#kept].join('');
    this.#place.write(this.#last as string);
  }
}

const nowhere: Place = { read: () => null, write: () => {} };

/**
 * Whom nothing is written to in the clear any more on one server: those a valid statement or a
 * sealed message was once seen of, and which conversations those are. The person alone is not
 * enough: the id of a conversation is a hash, and a server that leaves the person out and calls it a
 * channel would have it written in like one. By its own id it is known whatever else is said.
 *
 * Before somebody is not among them another window is to be asked (`look`), which reads what is kept:
 * once for whatever is asked together, and not for each.
 *
 * Past `PINS_MOST` people nobody is added and everyone counts as remembered: a server that names
 * people by the thousand gets nobody forgotten.
 */
export class Pins {
  readonly #people: Starts;
  readonly #talks: Starts;

  constructor(people: Place = nowhere, talks: Place = nowhere) {
    this.#people = new Starts(people);
    this.#talks = new Starts(talks);
  }

  get changes(): number {
    return this.#people.changes + this.#talks.changes;
  }

  look(): void {
    this.#people.look();
    this.#talks.look();
  }

  has(peer: string): boolean {
    return this.#people.full || this.names(peer);
  }

  /** Whether `peer` is among those remembered, and does not only count as if because there are too many. */
  names(peer: string): boolean {
    return this.#people.has(peer);
  }

  /** Whether `channel` is a conversation nothing goes into in the clear, by its id alone. */
  hasTalk(channel: string): boolean {
    return this.#talks.has(channel);
  }

  /** Remembers people, each with the conversation there is with them. */
  add(pairs: [peer: string, channel: string][]): void {
    const sound = pairs.filter(([peer]) => USER_ID.test(peer));
    this.#people.add(sound.map(([peer]) => peer));
    this.#talks.add(sound.map(([, channel]) => channel));
  }
}
