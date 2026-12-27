import { ed25519 } from '@noble/curves/ed25519.js';
import { fromHex, loadJson, randomBytes, toHex, utf8Bytes, cleanName } from './util';
import { t, type Key } from './i18n.svelte';
import { MAX_NAME_LEN, nameProblem } from './protocol';
import { IdFileError, looksLikeIdentity, passwordProblem, readIdFile, type Locked } from './idfile';
import type { Answer, Asked } from './idfile.worker';
import { IDENTITY_KEY, PREVIOUS_KEY, UNREADABLE_KEY, keyring } from './keyring.svelte';

export { looksLikeIdentity, passwordProblem, type Locked };

// The one check of a signature, for every place in the web client that checks one.
export { verify, verifyBytes } from './verify';

export interface Identity {
  /** Hex Ed25519 secret seed (32 bytes). Never leaves this device unless exported. */
  secret: string;
  /** Hex Ed25519 public key. This is the user id on every server. */
  pub: string;
  name: string;
}

export function createIdentity(name = ''): Identity {
  const secret = randomBytes(32);
  const pub = ed25519.getPublicKey(secret);
  return { secret: toHex(secret), pub: toHex(pub), name };
}

/**
 * Set by `loadIdentity` when the identity stored here could not be read: it was put aside under
 * `UNREADABLE_KEY.<time>` and a new one made, and the person is to be told. Null otherwise.
 */
export let identitySetAside: string | null = null;

export function loadIdentity(): Identity {
  if (keyring.opened) return keyring.opened;
  // Sealed and not opened: main.ts lets nothing come this far. Never a new one in its place.
  if (keyring.shut) throw new Error('the identity is sealed');
  let raw: string | null = null;
  try {
    raw = localStorage.getItem(IDENTITY_KEY);
  } catch {
    raw = null;
  }
  const stored = loadJson<Partial<Identity> | null>(IDENTITY_KEY, null);
  if (stored && typeof stored.secret === 'string' && /^[0-9a-f]{64}$/.test(stored.secret)) {
    try {
      const pub = toHex(ed25519.getPublicKey(fromHex(stored.secret)));
      return { secret: stored.secret, pub, name: typeof stored.name === 'string' ? stored.name : '' };
    } catch {
      /* fall through and create a new one */
    }
  }
  // Something is stored and does not read: it is the person's key, perhaps damaged, perhaps from a
  // later version. It is kept aside, as it was, before anything is written over it.
  if (raw !== null) {
    const aside = `${UNREADABLE_KEY}.${Date.now()}`;
    try {
      localStorage.setItem(aside, raw);
      identitySetAside = aside;
    } catch {
      // Nowhere to keep it: it stays where it is, and this session runs on a key it does not store.
      identitySetAside = IDENTITY_KEY;
      return createIdentity();
    }
  }
  const fresh = createIdentity();
  saveIdentity(fresh);
  return fresh;
}

export function saveIdentity(id: Identity): void {
  keyring.keep(id);
}

export function sign(id: Identity, text: string): string {
  return toHex(ed25519.sign(utf8Bytes(text), fromHex(id.secret)));
}

/** The identity as a file anyone who has it can use. */
export function exportIdentity(id: Identity): string {
  return JSON.stringify({ type: 'schatter-identity', v: 1, secret: id.secret, name: id.name }, null, 2);
}

/** Who a secret out of a file is. A name no server would take is left out: the one in use here stays. */
function identityOf(secret: string, given: string): Identity {
  const name = cleanName(given);
  return { secret, pub: toHex(ed25519.getPublicKey(fromHex(secret))), name: nameProblem(name, MAX_NAME_LEN) ? '' : name };
}

/** What a file holds: an identity, or one that a password opens (`unlockIdentity`). Throws the words for why not. */
export function readIdentity(text: string): Identity | { locked: Locked } {
  try {
    const file = readIdFile(text);
    if (!('locked' in file)) return identityOf(file.secret, file.name);
    // Sealed with a keyring: no password opens that.
    if (file.locked.kdf.alg === 'keyring') throw new IdFileError('core.identity.elsewhere');
    return file;
  } catch (e) {
    throw new Error(t(e instanceof IdFileError ? (e.key as Key) : 'core.identity.notFile'));
  }
}

/** The name a locked file says, as it can be shown: a file may say anything. */
export function lockedName(locked: Locked): string {
  const name = cleanName(locked.name);
  return name && !nameProblem(name, MAX_NAME_LEN) ? name : t('settings.identity.unnamed');
}

/** Something being worked out beside the page. `stop` ends it: nothing comes of it then. */
export interface Work<T> {
  done: Promise<T>;
  stop: () => void;
}

/** The slow part of a password, in a thread of its own. Rejects with the words for what went wrong. */
function atWork(asked: Asked): Work<string> {
  const worker = new Worker(new URL('./idfile.worker.ts', import.meta.url), { type: 'module', name: 'identity-file' });
  const done = new Promise<string>((yes, no) => {
    worker.onmessage = (e: MessageEvent<Answer>) => ('done' in e.data ? yes(e.data.done) : no(new Error(t(e.data.why as Key))));
    // A thread that ends without a word had no room for the work.
    worker.onerror = () => no(new Error(t('core.identity.memory')));
  });
  const stop = () => worker.terminate();
  done.then(stop, stop);
  worker.postMessage(asked);
  return { done, stop };
}

/** The identity in a locked file. */
export function unlockIdentity(locked: Locked, password: string): Work<Identity> {
  // Taken apart first: what a component holds is a proxy, and none goes to a worker.
  const work = atWork({ open: { ...locked, kdf: { ...locked.kdf } }, password });
  const done = work.done.then((secret) => {
    const id = identityOf(secret, locked.name);
    // Whoever made it said it is someone's it is not.
    if (locked.pub && locked.pub !== id.pub) throw new Error(t('core.identity.damaged'));
    return id;
  });
  return { ...work, done };
}

/** The identity as a file that `password` opens, in every client. */
export function lockIdentity(id: Identity, password: string): Work<string> {
  return atWork({ lock: { secret: id.secret, pub: id.pub, name: id.name }, password });
}

/** What an identity file is called on its way out, and taken as on its way in (`.json` too, as before). */
export const IDENTITY_EXT = 'schatter-identity';
/** Larger than this, a file is not read to see whether it is an identity: one is a few hundred bytes. */
export const IDENTITY_MOST = 64 * 1024;

export function identityFileName(id: Identity): string {
  return `schatter-${id.pub.slice(0, 8)}.${IDENTITY_EXT}`;
}

/** The file of an identity (`exportIdentity`, `lockIdentity`) offered to be saved, under its own name. */
export function downloadIdentity(id: Identity, file: string): void {
  const blob = new Blob([file], { type: 'application/json' });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = identityFileName(id);
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/** Whether a file is an identity, read up to `IDENTITY_MOST`. */
export async function holdsIdentity(file: Blob): Promise<boolean> {
  if (file.size > IDENTITY_MOST) return false;
  try {
    return looksLikeIdentity(await file.text());
  } catch {
    return false;
  }
}

/**
 * Keeps `id` beside the one that takes its place, as the native client keeps
 * `identity.previous-<key>.json`: an import does not lose a key that was not exported.
 * One already kept under that name is left as it is.
 */
export function keepPrevious(id: Identity): void {
  const at = `${PREVIOUS_KEY}.${id.pub.slice(0, 8)}`;
  try {
    if (localStorage.getItem(at) === null) localStorage.setItem(at, keyring.previous(id));
  } catch {
    /* storage full or blocked: nothing more can be done here */
  }
}
