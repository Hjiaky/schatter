// Identity files: the form every client reads and writes, in docs/ARCHITECTURE.md, "Identity files".
// The Rust side is core/src/idfile.rs, and core/tests/identity-files.json holds both to the same
// bytes. Kept apart from identity.ts, and free of the app, so that the tests and the worker that
// does the slow part (idfile.worker.ts) can load it.
import { xchacha20poly1305 } from '@noble/ciphers/chacha.js';
import { argon2id } from '@noble/hashes/argon2.js';

const TYPE = 'schatter-identity';
/** Longest identity file read, in bytes: far more than one ever has. */
const FILE_MOST = 4096;

/**
 * A password's length in characters, after normalization. The upper end is refused and never cut
 * to: a password cut on the way in would open nothing on a client that does not cut.
 */
export const MIN_PASSWORD = 8;
export const MAX_PASSWORD = 256;

/** How much work Argon2id is (`m` in KiB). */
export interface Cost {
  m: number;
  t: number;
  p: number;
}
/** What a new file costs to open: a second in a browser, a tenth of that in the other clients. */
export const COST: Cost = { m: 64 * 1024, t: 3, p: 1 };

/** A file, or a password for one, that is not taken: `key` names the words for why. */
export class IdFileError extends Error {
  readonly key: string;
  constructor(key: string) {
    super(key);
    this.key = key;
  }
}
const no = (what: string) => new IdFileError(`core.identity.${what}`);

type Kdf = ({ alg: 'argon2id'; salt: string } & Cost) | { alg: 'keyring'; service: string; entry: string };

/** An identity in a box, as far as it reads without the key. Plain data: it goes to the worker as it is. */
export interface Locked {
  kdf: Kdf;
  /** Whose the file says it is; empty where it does not say. */
  pub: string;
  /** As the file has it: to be cleaned before it is shown. */
  name: string;
  nonce: string;
  box: string;
}
export type IdFile = { secret: string; name: string } | { locked: Locked };

const hex = (v: unknown, bytes: number): v is string => typeof v === 'string' && v.length === bytes * 2 && /^[0-9a-f]*$/.test(v);
const whole = (v: unknown, from: number, to: number): v is number => typeof v === 'number' && Number.isInteger(v) && v >= from && v <= to;
const plain = (v: unknown, most: number): v is string => typeof v === 'string' && v.length <= most && /^[a-z0-9-]+$/.test(v);
const bytesOf = (text: string) => Uint8Array.from(text.match(/../g) ?? [], (b) => parseInt(b, 16));
const hexOf = (bytes: Uint8Array) => Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
const utf8 = (text: string) => new TextEncoder().encode(text);

/** Reads a file's text. Nothing is worked out yet: whatever it says, this is quick. */
export function readIdFile(text: string): IdFile {
  let data: Record<string, unknown>;
  try {
    data = utf8(text).length <= FILE_MOST ? JSON.parse(text) : null;
  } catch {
    throw no('notFile');
  }
  if (!data || typeof data !== 'object' || data.type !== TYPE || !whole(data.v, 1, Infinity)) throw no('notFile');
  if (data.v > 2) throw no('newer');
  if (data.v === 1) {
    if (typeof data.secret !== 'string') throw no('notFile');
    const secret = data.secret.toLowerCase();
    if (!hex(secret, 32)) throw no('damaged');
    return { secret, name: typeof data.name === 'string' ? data.name : '' };
  }
  const { name = '', pub = '', nonce, box } = data;
  if (typeof name !== 'string' || (pub !== '' && !hex(pub, 32)) || !hex(nonce, 24) || !hex(box, 48)) throw no('damaged');
  // Half of a character has no bytes of its own: the other clients refuse it as no text.
  if (/\p{Surrogate}/u.test(name)) throw no('damaged');
  const kdf = takeKdf(data.kdf);
  if (!kdf) throw no('damaged');
  return { locked: { kdf, pub, name, nonce, box } };
}

/**
 * What a file says of its key. It comes from anywhere: it may not take this machine's memory or
 * its minutes, and none weaker than the lower ends was ever written.
 */
function takeKdf(given: unknown): Kdf | null {
  if (!given || typeof given !== 'object') return null;
  const { alg, m, t, p, salt, service, entry } = given as Record<string, unknown>;
  if (alg === 'argon2id' && whole(m, 19 * 1024, 256 * 1024) && whole(t, 2, 10) && whole(p, 1, 4) && hex(salt, 16)) return { alg, m, t, p, salt };
  if (alg === 'keyring' && plain(service, 32) && plain(entry, 2048)) return { alg, service, entry };
  return null;
}

/**
 * What the box is bound to: a line for each field, the name last. Nothing before the name can hold
 * a line's end, so two files never give the same bytes.
 */
function headOf({ kdf, pub, name }: Locked): Uint8Array {
  const key = kdf.alg === 'argon2id' ? `argon2id\n${kdf.m}\n${kdf.t}\n${kdf.p}\n${kdf.salt}` : `keyring\n${kdf.service}\n${kdf.entry}`;
  return utf8(`${TYPE}-v2\n${key}\n${pub}\n${name}`);
}

/**
 * A password as the key is made from it: NFKC, so that a letter typed on one keyboard as one
 * character and on another as two is the same letter. Null for one longer than any that locks a file.
 */
function normal(password: string): string | null {
  if (utf8(password).length > MAX_PASSWORD * 4 * 18) return null;
  const text = password.normalize('NFKC');
  return [...text].length <= MAX_PASSWORD ? text : null;
}

/** Why a password may not lock a new file: a key of the words; null where it may. */
export function passwordProblem(password: string): string | null {
  const text = normal(password);
  if (text === null) return 'core.identity.passwordLong';
  return [...text].length < MIN_PASSWORD ? 'core.identity.passwordShort' : null;
}

function derive(password: string, { m, t, p }: Cost, salt: string): Uint8Array {
  try {
    return argon2id(utf8(password), bytesOf(salt), { m, t, p, dkLen: 32 });
  } catch {
    // Every other reason for it to fail was looked at when the file was read.
    throw no('memory');
  }
}

/** The secret in a box, in hex. Takes about a second, a hostile file some twenty: for the worker. */
export function openLocked(locked: Locked, password: string): string {
  if (locked.kdf.alg !== 'argon2id') throw no('elsewhere');
  const text = normal(password);
  if (text === null) throw no('wrongPassword');
  const key = derive(text, locked.kdf, locked.kdf.salt);
  try {
    return hexOf(xchacha20poly1305(key, bytesOf(locked.nonce), headOf(locked)).decrypt(bytesOf(locked.box)));
  } catch {
    throw no('wrongPassword');
  } finally {
    key.fill(0);
  }
}

/**
 * A file that `password` opens, in every client. Takes as long as opening it. `made` is for the
 * test vectors only: a salt or a nonce used twice is no secret kept.
 */
export function lockIdFile(
  own: { secret: string; pub: string; name: string },
  password: string,
  made: { cost?: Cost; salt?: string; nonce?: string } = {},
): string {
  const text = normal(password);
  if (text === null) throw no('passwordLong');
  const cost = made.cost ?? COST;
  const salt = made.salt ?? hexOf(crypto.getRandomValues(new Uint8Array(16)));
  const nonce = made.nonce ?? hexOf(crypto.getRandomValues(new Uint8Array(24)));
  const kdf: Kdf = { alg: 'argon2id', m: cost.m, t: cost.t, p: cost.p, salt };
  const head = { kdf, pub: own.pub, name: own.name, nonce, box: '' };
  const key = derive(text, cost, salt);
  const box = hexOf(xchacha20poly1305(key, bytesOf(nonce), headOf(head)).encrypt(bytesOf(own.secret)));
  key.fill(0);
  return JSON.stringify({ type: TYPE, v: 2, name: own.name, pub: own.pub, kdf, nonce, box }, null, 2);
}

/**
 * Whether a text holds a private key of an identity: JSON that says it is one (`type`, as both
 * clients write it) or carries a secret by the names identity files use. Told by what is in it,
 * never by a file's name, as the native client tells it: such a file is never sent anywhere.
 */
export function looksLikeIdentity(text: string): boolean {
  let data: unknown;
  try {
    data = JSON.parse(text);
  } catch {
    return false;
  }
  if (!data || typeof data !== 'object' || Array.isArray(data)) return false;
  const o = data as Record<string, unknown>;
  return o.type === TYPE || 'secret' in o || 'secretKey' in o;
}
