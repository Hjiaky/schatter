import { ed25519 } from '@noble/curves/ed25519.js';
import { fromHex, loadJson, randomBytes, saveJson, toHex, utf8Bytes, cleanName } from './util';
import { t } from './i18n.svelte';
import { MAX_NAME_LEN, nameProblem } from './protocol';
import { looksLikeIdentity } from './idfile';

export { looksLikeIdentity };

// The one check of a signature, for every place in the web client that checks one.
export { verify, verifyBytes } from './verify';

const KEY = 'schatter.identity';

export interface Identity {
  /** Hex Ed25519 secret seed (32 bytes). Never leaves this device unless exported. */
  secret: string;
  /** Hex Ed25519 public key. This is the user id on every server. */
  pub: string;
  name: string;
}

interface IdentityFile {
  type: 'schatter-identity';
  v: 1;
  secret: string;
  name: string;
}

export function createIdentity(name = ''): Identity {
  const secret = randomBytes(32);
  const pub = ed25519.getPublicKey(secret);
  return { secret: toHex(secret), pub: toHex(pub), name };
}

/** Where an identity this browser could not read is kept, under the time it was found so: it is never overwritten. */
export const UNREADABLE_KEY = 'schatter.identity.unreadable';

/**
 * Set by `loadIdentity` when the identity stored here could not be read: it was put aside under
 * `UNREADABLE_KEY.<time>` and a new one made, and the person is to be told. Null otherwise.
 */
export let identitySetAside: string | null = null;

export function loadIdentity(): Identity {
  let raw: string | null = null;
  try {
    raw = localStorage.getItem(KEY);
  } catch {
    raw = null;
  }
  const stored = loadJson<Partial<Identity> | null>(KEY, null);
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
      identitySetAside = KEY;
      return createIdentity();
    }
  }
  const fresh = createIdentity();
  saveIdentity(fresh);
  return fresh;
}

export function saveIdentity(id: Identity): void {
  saveJson(KEY, { secret: id.secret, pub: id.pub, name: id.name });
}

export function sign(id: Identity, text: string): string {
  return toHex(ed25519.sign(utf8Bytes(text), fromHex(id.secret)));
}

export function exportIdentity(id: Identity): string {
  const file: IdentityFile = { type: 'schatter-identity', v: 1, secret: id.secret, name: id.name };
  return JSON.stringify(file, null, 2);
}

export function importIdentity(text: string): Identity {
  let data: Partial<IdentityFile>;
  try {
    data = JSON.parse(text);
  } catch {
    throw new Error(t('core.identity.notFile'));
  }
  if (!data || data.type !== 'schatter-identity' || typeof data.secret !== 'string') {
    throw new Error(t('core.identity.notFile'));
  }
  const secret = data.secret.toLowerCase();
  if (!/^[0-9a-f]{64}$/.test(secret)) throw new Error(t('core.identity.damaged'));
  const pub = toHex(ed25519.getPublicKey(fromHex(secret)));
  // A name no server would take is left out: the one in use here stays.
  const name = typeof data.name === 'string' ? cleanName(data.name) : '';
  return { secret, pub, name: nameProblem(name, MAX_NAME_LEN) ? '' : name };
}

/** What an identity file is called on its way out, and taken as on its way in (`.json` too, as before). */
export const IDENTITY_EXT = 'schatter-identity';
/** Larger than this, a file is not read to see whether it is an identity: one is a few hundred bytes. */
export const IDENTITY_MOST = 64 * 1024;

export function identityFileName(id: Identity): string {
  return `schatter-${id.pub.slice(0, 8)}.${IDENTITY_EXT}`;
}

/** The identity offered to be saved as a file, under its own name. */
export function downloadIdentity(id: Identity): void {
  const blob = new Blob([exportIdentity(id)], { type: 'application/json' });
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

/** Where an identity that another took the place of is kept, by the first 8 of its key. */
export const PREVIOUS_KEY = 'schatter.identity.previous';

/**
 * Keeps `id` beside the one that takes its place, as the native client keeps
 * `identity.previous-<key>.json`: an import does not lose a key that was not exported.
 * One already kept under that name is left as it is.
 */
export function keepPrevious(id: Identity): void {
  const at = `${PREVIOUS_KEY}.${id.pub.slice(0, 8)}`;
  try {
    if (localStorage.getItem(at) === null) localStorage.setItem(at, JSON.stringify({ secret: id.secret, pub: id.pub, name: id.name }));
  } catch {
    /* storage full or blocked: nothing more can be done here */
  }
}
