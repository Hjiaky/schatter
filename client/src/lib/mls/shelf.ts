// Where a device's state lies in this browser: IndexedDB, one database for each server and identity.
//
// Each value is sealed with a key that follows from the identity (XChaCha20-Poly1305, HKDF-SHA256,
// both noble's). So it lies there as open or as closed as the identity itself does: in the desktop
// app behind the system's keyring, where the identity is sealed with that, and with no second key
// that could be lost or asked for. In a browser the identity lies beside it, and this adds nothing.
import { xchacha20poly1305 } from '@noble/ciphers/chacha.js';
import { hkdf } from '@noble/hashes/hkdf.js';
import { sha256 } from '@noble/hashes/sha2.js';
import type { Shelf } from './desk.ts';

const NONCE = 24;
const STORE = 'kept';
const utf8 = (s: string) => new TextEncoder().encode(s);

export class Sealer {
  readonly #key: Uint8Array;

  constructor(secret: string, server: string) {
    const seed = Uint8Array.from(secret.match(/../g) ?? [], (b) => parseInt(b, 16));
    this.#key = hkdf(sha256, seed, utf8('schatter-mls-store-v1'), utf8(server), 32);
    seed.fill(0);
  }

  /** `name` is bound to it: what is kept under one does not read under another. */
  seal(name: string, value: Uint8Array): Uint8Array {
    const nonce = crypto.getRandomValues(new Uint8Array(NONCE));
    const sealed = xchacha20poly1305(this.#key, nonce, utf8(name)).encrypt(value);
    const out = new Uint8Array(NONCE + sealed.length);
    out.set(nonce);
    out.set(sealed, NONCE);
    return out;
  }

  open(name: string, sealed: Uint8Array): Uint8Array | null {
    try {
      return xchacha20poly1305(this.#key, sealed.subarray(0, NONCE), utf8(name)).decrypt(sealed.subarray(NONCE));
    } catch {
      return null;
    }
  }
}

export const shelfName = (server: string, user: string) => `schatter-mls.${server}.${user}`;

const answer = <T>(of: IDBRequest<T>): Promise<T> =>
  new Promise((ok, no) => {
    of.onsuccess = () => ok(of.result);
    of.onerror = () => no(of.error ?? new Error('storage'));
  });

export async function openShelf(server: string, user: string, secret: string): Promise<Shelf> {
  const sealer = new Sealer(secret, server);
  const asked = indexedDB.open(shelfName(server, user), 1);
  asked.onupgradeneeded = () => asked.result.createObjectStore(STORE);
  const db = await answer(asked);
  // The server was left: another window deletes this.
  db.onversionchange = () => db.close();
  return {
    async read() {
      const store = db.transaction(STORE).objectStore(STORE);
      const [keys, values] = await Promise.all([answer(store.getAllKeys()), answer(store.getAll())]);
      return keys.flatMap((key, i): [string, Uint8Array][] => {
        const value = values[i] instanceof Uint8Array ? sealer.open(String(key), values[i] as Uint8Array) : null;
        // One that does not open is damaged. The module goes on without it.
        return value ? [[String(key), value]] : key === 'device' ? [['device', new Uint8Array()]] : [];
      });
    },
    write(puts) {
      return new Promise((ok, no) => {
        // On the disk, and not only on its way there, before anything that depends on it is sent.
        const all = db.transaction(STORE, 'readwrite', { durability: 'strict' });
        const store = all.objectStore(STORE);
        for (const [key, value] of puts) {
          if (value === null) store.delete(key);
          else store.put(sealer.seal(key, value), key);
        }
        all.oncomplete = () => ok();
        all.onabort = all.onerror = () => no(all.error ?? new Error('storage'));
      });
    },
  };
}

/** Lets go of all that is kept of a server that was left. */
export function dropShelf(server: string, user: string): void {
  try {
    indexedDB.deleteDatabase(shelfName(server, user));
  } catch {
    /* no such storage here, and so nothing in it */
  }
}
