// How the identity lies in this page's storage. In a browser: as it is, there is nothing else. In
// the desktop app its secret is sealed with the system's keyring (desktop/keyring.js), and the
// first rule of that is that nobody loses who they are:
//
// - The plain key goes only once a sealed one was opened again by a later start of the app. Until
//   then both are kept: what only this run could open would be worth nothing.
// - A sealed one that does not open is never written over and never replaced by a new identity on
//   its own: components/Locked.svelte says what is wrong and what can be done.
import { ed25519 } from '@noble/curves/ed25519.js';
import type { Identity } from './identity';
import type { KeyringWhy } from './protocol';
import { fromHex, loadJson, toHex } from './util';

export const IDENTITY_KEY = 'schatter.identity';
/** Where an identity that another took the place of is kept, by the first 8 of its key. */
export const PREVIOUS_KEY = 'schatter.identity.previous';
/** Where an identity this browser could not read is kept, under the time it was found so: it is never overwritten. */
export const UNREADABLE_KEY = 'schatter.identity.unreadable';

/** What is stored: the secret as it is, or sealed, or for a while both. */
interface Stored {
  secret?: string;
  sealed?: string;
  pub?: string;
  name?: string;
}

/** Says that everything was written again after `renew`. */
const RENEWED_KEY = 'schatter.renewed';

const isSecret = (v: unknown): v is string => typeof v === 'string' && /^[0-9a-f]{64}$/.test(v);
const bridge = () => (typeof window === 'undefined' ? undefined : window.schatterDesktop);
/** How long the window waits for the keyring before it says that it waits. */
const START_MS = 3000;

function stored(): Stored | null {
  const kept = loadJson<Stored | null>(IDENTITY_KEY, null);
  return kept && typeof kept === 'object' ? kept : null;
}

function write(kept: Stored): boolean {
  try {
    const text = JSON.stringify(kept);
    localStorage.setItem(IDENTITY_KEY, text);
    return localStorage.getItem(IDENTITY_KEY) === text;
  } catch {
    return false;
  }
}

class Keyring {
  /**
   * How the key is kept, for the settings: sealed; sealed from the next start on; or as it is, and
   * why. Null in a browser and before it is known.
   */
  how = $state<'sealed' | 'next' | KeyringWhy | null>(null);
  /** A sealed key was opened in this run: the keyring keeps what it is given beyond one start. */
  private proven = false;
  /** The secret sealed last, and as what. */
  private sealed: { secret: string; as: string } | null = null;
  /** The system has a better key by now: to be sealed anew with it. */
  private anew = false;
  /** What the sealed key held, once it was opened. */
  opened: Identity | null = null;

  /** Whether the identity stored here has to be opened before there is one. */
  get shut(): boolean {
    const kept = stored();
    return !this.opened && typeof kept?.sealed === 'string' && !isSecret(kept.secret);
  }

  /** Whose the sealed identity says it is, as far as that is known without opening it. */
  get whose(): { name: string; pub: string } {
    const kept = stored();
    return { name: typeof kept?.name === 'string' ? kept.name : '', pub: typeof kept?.pub === 'string' ? kept.pub : '' };
  }

  /** Opens the sealed identity. Null once that is done, or why it is not. For `how` see `DesktopBridge.unseal`. */
  async open(how: { ms?: number; quiet?: boolean; again?: boolean } = {}): Promise<KeyringWhy | null> {
    const kept = stored();
    if (!kept?.sealed) return 'wrong';
    const said = (await bridge()?.unseal?.(kept.sealed, { ms: START_MS, ...how })) ?? { why: 'none' as const };
    if ('why' in said) return said.why;
    // Whoever it opens as has to be who was put in.
    if (!isSecret(said.text) || toHex(ed25519.getPublicKey(fromHex(said.text))) !== kept.pub) return 'wrong';
    this.proven = true;
    this.sealed = { secret: said.text, as: kept.sealed };
    this.anew = said.again;
    this.opened = { secret: said.text, pub: kept.pub, name: this.whose.name };
    this.how = 'sealed';
    return null;
  }

  /** Keeps `id`. Whatever happens on the way, there is one stored that can be opened. */
  keep(id: Identity): void {
    this.latest = id;
    const { secret, pub, name } = id;
    if (!bridge()?.seal) return void write({ secret, pub, name });
    if (this.sealed?.secret === secret) {
      const as = this.sealed.as;
      // Written and read back; where it was not, as it is.
      if (this.proven && write({ sealed: as, pub, name })) return;
      write({ secret, sealed: as, pub, name });
      return;
    }
    // A keyring that is known to work gets the key first, and the one before stays until then:
    // another key never lies here as it is, not for a moment.
    if (!this.proven) write({ secret, pub, name });
    void this.seal(id);
  }

  private latest: Identity | null = null;

  /** Seals `id` and keeps it so. With `ask` the system may put a question to the person. */
  async seal(id: Identity, ask = false): Promise<void> {
    this.latest = id;
    const desktop = bridge();
    if (!desktop?.seal || !desktop.unseal) return;
    let why: KeyringWhy | null = 'wrong';
    const made = await desktop.seal(id.secret, ask);
    if ('why' in made) why = made.why;
    else {
      const back = await desktop.unseal(made.sealed);
      if ('text' in back && back.text === id.secret) {
        this.sealed = { secret: id.secret, as: made.sealed };
        this.how = this.proven ? 'sealed' : 'next';
        why = null;
      } else if ('why' in back) why = back.why;
    }
    // Renamed meanwhile, or another one by now: that one is kept, and seals itself.
    const now: Identity = this.latest;
    if (now.secret !== id.secret) return;
    if (why === null) return this.keep(now);
    // Sealed before, and that opens: then it stays so.
    if (this.sealed?.secret === id.secret) return;
    this.how = why;
    write({ secret: now.secret, pub: now.pub, name: now.name });
  }

  /**
   * Before the app is loaded (main.ts): null once there may be an identity, or why the one here does
   * not open. Where an earlier start sealed the key and it opens now, the plain one goes.
   */
  async begin(): Promise<KeyringWhy | null> {
    const desktop = bridge();
    if (!desktop) return this.shut ? 'none' : null;
    // The storage was made anew (`renew`). Found back as it was written, the copy may go; a start
    // that ended before that is made good from it.
    const left = desktop.storageLeft;
    if (left && localStorage.getItem(RENEWED_KEY) === null) this.putBack(left);
    else if (left) await desktop.storageKept?.();
    else localStorage.removeItem(RENEWED_KEY);
    if (this.shut) return this.open();
    const kept = stored();
    if (!kept?.sealed || !isSecret(kept.secret)) return null;
    if (!(await this.open({ quiet: true })) && this.opened?.secret === kept.secret) {
      this.keep(this.opened);
      await this.sealPrevious();
      await this.renew();
    } else {
      // Still there as it is, and that is who we are.
      this.opened = null;
      this.proven = false;
      this.sealed = null;
    }
    return null;
  }

  /** Once the window stands: a key that is still here as it is gets sealed. */
  async settle(id: Identity): Promise<void> {
    if (bridge()?.seal && (!this.sealed || this.anew)) await this.seal(id);
  }

  /**
   * Chromium only ever adds to the file this storage is in: what was written over stays readable in
   * it for months. So the app empties the storage, which makes a new file, and all of it is written
   * again. A copy lies beside it until a later start has found everything back in its place.
   */
  private async renew(): Promise<void> {
    const all = Object.fromEntries(Object.keys(localStorage).map((k) => [k, localStorage.getItem(k) ?? '']));
    if (!(await bridge()?.renewStorage?.(all))) return;
    try {
      this.putBack(all);
    } catch (e) {
      // Not all of it went back: without the word that it did, the next start does it from the copy.
      console.error('[schatter] the storage is not whole', e);
    }
  }

  private putBack(all: Record<string, string>): void {
    for (const [k, v] of Object.entries(all)) localStorage.setItem(k, v);
    localStorage.setItem(RENEWED_KEY, '1');
  }

  /**
   * The identity that does not open is put aside as it is, and `id` takes its place; with none, a
   * new one is made at the start that follows. False where that cannot be stored: then nothing changed.
   */
  replaceShut(id: Identity | null): boolean {
    try {
      const raw = localStorage.getItem(IDENTITY_KEY);
      if (raw === null) return false;
      const name = `${PREVIOUS_KEY}.${this.whose.pub.slice(0, 8)}`;
      let at = name;
      for (let n = 1; ![null, raw].includes(localStorage.getItem(at)); n++) at = `${name}.${n}`;
      localStorage.setItem(at, raw);
      if (localStorage.getItem(at) !== raw) return false;
      if (id) return write({ secret: id.secret, pub: id.pub, name: id.name });
      localStorage.removeItem(IDENTITY_KEY);
      return true;
    } catch {
      return false;
    }
  }

  /** `id` as it is kept once another takes its place: sealed, where it is. */
  previous(id: Identity): string {
    const { secret, pub, name } = id;
    return JSON.stringify(this.proven && this.sealed?.secret === secret ? { sealed: this.sealed.as, pub, name } : { secret, pub, name });
  }

  /** Those an import put aside before there was a keyring here: sealed as well, each once that was seen to work. */
  private async sealPrevious(): Promise<void> {
    const desktop = bridge();
    for (const at of Object.keys(localStorage).filter((k) => k.startsWith(`${PREVIOUS_KEY}.`))) {
      const kept = loadJson<Stored | null>(at, null);
      if (!kept || !isSecret(kept.secret)) continue;
      const made = await desktop?.seal?.(kept.secret);
      const back = made && 'sealed' in made ? await desktop?.unseal?.(made.sealed) : null;
      if (made && 'sealed' in made && back && 'text' in back && back.text === kept.secret)
        localStorage.setItem(at, JSON.stringify({ sealed: made.sealed, pub: kept.pub, name: kept.name }));
    }
  }
}

export const keyring = new Keyring();
