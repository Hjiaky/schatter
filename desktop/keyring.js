// The key of the identity, sealed with the system's keyring, so that it does not lie on the disk as
// it is. Electron's safeStorage does the sealing: its key is kept by the Secret Service on Linux
// (GNOME's keyring, KWallet) and by DPAPI on Windows. The page keeps what was sealed and decides
// when the plain key may go (client/src/lib/keyring.svelte.ts); here it is only sealed and opened.
//
// Four things about safeStorage this file is built around:
// - On Linux without a keyring it seals all the same, with a password that is in Chromium's source.
//   What was sealed so starts with "v10" instead of "v11", and is no protection: refused.
// - On KDE it does not use the Secret Service but KWallet itself (org.kde.kwalletd5 and 6), whatever
//   the Secret Service says: `getSelectedStorageBackend` names it, and what goes over the bus shows
//   it. Whether KWallet would ask the person cannot be told beforehand, so it is only used on their word.
// - It asks the keyring once, the first time it is used, and stays with what it got. So the keyring
//   is asked for itself first (dbus.js), and one that is not up yet can still be tried again.
// - Where the keyring is locked its own calls wait for a person. So each has an end here, and what
//   is still being waited for is picked up by the next call instead of asked for twice.
import { randomUUID } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { connect } from './dbus.js';

const SECRETS = 'org.freedesktop.secrets';
const SERVICE = '/org/freedesktop/secrets';
const PROBE_MS = 3000;
/** The longest anyone waits for one answer; a person at the system's own question is asked again. */
const WAIT_MAX_MS = 60_000;

const LATE = Symbol('late');
const within = (ms, promise) => {
  let timer;
  return Promise.race([promise, new Promise((r) => (timer = setTimeout(r, ms, LATE)))]).finally(() => clearTimeout(timer));
};

/**
 * Whether a Linux keyring would answer now: null, or why not. `none`: there is none, or none was
 * ever set up. `locked`: it would ask the person first. `late`: it does not answer.
 */
export async function probe(env = process.env, ms = PROBE_MS) {
  let bus;
  let over = false;
  const ask = async () => {
    bus = await connect({ env });
    if (over) return bus.close();
    const [at] = await bus.call(SECRETS, SERVICE, 'org.freedesktop.Secret.Service', 'ReadAlias', 's', ['default']);
    // What the session's own collection keeps is gone with the session.
    if (typeof at !== 'string' || !at.startsWith(`${SERVICE}/`) || at.endsWith('/session')) return 'none';
    const [locked] = await bus.call(SECRETS, at, 'org.freedesktop.DBus.Properties', 'Get', 'ss', ['org.freedesktop.Secret.Collection', 'Locked']);
    return locked === false ? null : 'locked';
  };
  try {
    const said = await within(ms, ask());
    return said === LATE ? 'late' : said;
  } catch (e) {
    return e.message === 'no answer' ? 'late' : 'none';
  } finally {
    over = true;
    bus?.close();
  }
}

/**
 * What has to be over before a key the keyring gives back is known to be kept: null where that
 * cannot be told. A keyring on Linux may have it in its memory only, and that may outlive the app
 * and even the login (a login that is let linger keeps its services), but never the computer's
 * being started anew. DPAPI on Windows remembers nothing that could be forgotten.
 */
export function since(platform = process.platform, file = '/proc/sys/kernel/random/boot_id') {
  if (platform !== 'linux') return `run:${randomUUID()}`;
  try {
    const id = readFileSync(file, 'utf8').trim();
    return /^[0-9a-f-]{36}$/.test(id) ? `boot:${id}` : null;
  } catch {
    return null;
  }
}

/**
 * `crypt` is Electron's safeStorage; `ready` answers as `probe` does; `restart` starts the app
 * again. Everything that comes back is `{ why }` where it did not work: `none`, `locked`, `late` as
 * above, `wrong` for a keyring that is there and does not open what was sealed, and `asks` for one
 * that may ask the person (KWallet), where nobody told it to.
 */
export function keyring({ crypt, restart, platform = process.platform, ready = platform === 'linux' ? probe : async () => null }) {
  const kwallet = () => platform === 'linux' && /^kwallet/.test(crypt.getSelectedStorageBackend?.() ?? '');
  /** safeStorage has its key: KWallet is not asked again in this run. */
  let has = false;
  /** Whether the keyring would answer without a question: null, or why not. */
  const state = async () => (kwallet() ? (has ? null : 'asks') : ready());

  /** What is being waited for, by what it was asked with. */
  const waiting = new Map();
  /** safeStorage got no key from the keyring: only a new start asks for it again. */
  let refused = false;
  /** What it did not open with the key it has, which stays the same until a new start. */
  const dead = new Set();

  /** What was opened only after the system had asked the person. */
  const asked = new Set();

  const once = (name, fn) => {
    if (!waiting.has(name)) {
      const going = fn().finally(() => waiting.delete(name));
      going.catch(() => {});
      waiting.set(name, going);
    }
    return waiting.get(name);
  };
  const encrypt = async (text) => {
    const sealed = await crypt.encryptStringAsync(text);
    if (platform === 'linux' && sealed.subarray(0, 3).toString('latin1') !== 'v11') return null;
    has = true;
    return sealed;
  };

  return {
    /** Seals a key (64 hex digits). Only with `ask` may the system put a question to the person. */
    async seal(text, ask = false) {
      if (typeof text !== 'string' || !/^[0-9a-f]{64}$/.test(text)) return { why: 'wrong' };
      const not = ask === true ? null : await state();
      if (not) return { why: not };
      try {
        const sealed = await within(ask === true ? WAIT_MAX_MS : PROBE_MS, once(`seal ${text}`, () => encrypt(text)));
        if (sealed === LATE) return { why: 'late' };
        // Nothing it could seal with: gone, or was the question closed?
        return sealed ? { sealed: sealed.toString('base64') } : { why: (await state()) ?? 'none' };
      } catch {
        return { why: 'none' };
      }
    },

    /**
     * Opens what was sealed, waiting `ms` at most. `quiet`: not if the system would have to ask the
     * person first. `again`: the person asked for another try, and where only a new start can bring
     * one, the app starts anew.
     */
    async unseal(sealed, { ms = PROBE_MS, quiet = false, again = false } = {}) {
      if (typeof sealed !== 'string' || sealed.length > 4096 || !/^[A-Za-z0-9+/]+={0,2}$/.test(sealed)) return { why: 'wrong' };
      if (refused || dead.has(sealed)) {
        if (again === true) restart();
        return { why: refused ? 'locked' : 'wrong' };
      }
      const name = `open ${sealed}`;
      if (!waiting.has(name)) {
        const not = await state();
        // A locked one is asked: then the system puts its question to the person.
        if (not && ((not !== 'locked' && not !== 'asks') || quiet === true)) return { why: not };
        if (not === 'locked') asked.add(sealed);
      }
      const wait = Math.min(Math.max(Number(ms) || 0, 0), WAIT_MAX_MS);
      try {
        const opened = await within(wait, once(name, () => crypt.decryptStringAsync(Buffer.from(sealed, 'base64'))));
        if (opened === LATE) {
          // KWallet does not say so, but this is how long a question takes.
          if (kwallet() && wait >= PROBE_MS) asked.add(sealed);
          return { why: 'late' };
        }
        has = true;
        return { text: opened.result, again: opened.shouldReEncrypt === true, ...(asked.has(sealed) ? { asked: true } : {}) };
      } catch {
        // Not opened: is the keyring there at all, or did the person say no to it?
        refused = !(await encrypt('x').catch(() => null));
        if (!refused && dead.size < 100) dead.add(sealed);
        return { why: refused ? 'locked' : 'wrong' };
      }
    },
  };
}
