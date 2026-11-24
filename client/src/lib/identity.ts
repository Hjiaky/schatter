import { ed25519 } from '@noble/curves/ed25519.js';
import { fromHex, loadJson, randomBytes, saveJson, toHex, utf8Bytes, cleanName } from './util';
import { t } from './i18n.svelte';
import { MAX_NAME_LEN, nameProblem } from './protocol';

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

export function loadIdentity(): Identity {
  const stored = loadJson<Partial<Identity> | null>(KEY, null);
  if (stored && typeof stored.secret === 'string' && /^[0-9a-f]{64}$/.test(stored.secret)) {
    try {
      const pub = toHex(ed25519.getPublicKey(fromHex(stored.secret)));
      return { secret: stored.secret, pub, name: typeof stored.name === 'string' ? stored.name : '' };
    } catch {
      /* fall through and create a new one */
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

export function verify(pubHex: string, text: string, sigHex: string): boolean {
  try {
    if (pubHex.length !== 64 || sigHex.length !== 128) return false;
    return ed25519.verify(fromHex(sigHex), utf8Bytes(text), fromHex(pubHex));
  } catch {
    return false;
  }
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
