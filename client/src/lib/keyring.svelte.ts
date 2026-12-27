// How the identity lies in this page's storage. In a browser: as it is, there is nothing else. In
// the desktop app its secret is sealed with the system's keyring (desktop/keyring.js), and the
// first rule of that is that nobody loses who they are:
//
// - The plain key goes only once a sealed one was opened again after everything the keyring may have
//   had in its memory only was gone: on Linux after the computer was started anew, on Windows at a
//   later start of the app (`DesktopBridge.keyringSince`). Until then both are kept. That holds for
//   every key that comes here, made new, imported or put aside.
// - A sealed one that does not open is never written over and never replaced by a new identity on
//   its own: components/Locked.svelte says what is wrong and what can be done.
//
// Dropped, a plain key can still be read in the file Chromium keeps this storage in. From the first
// time one was written the storage is marked (`RENEW_KEY`), and the mark goes only with a new file.
import { ed25519 } from '@noble/curves/ed25519.js';
import type { Identity } from './identity';
import type { KeyringWhy } from './protocol';
import { fromHex, loadJson, toHex } from './util';

export const IDENTITY_KEY = 'schatter.identity';
/** Where an identity that another took the place of is kept, by the first 8 of its key. */
export const PREVIOUS_KEY = 'schatter.identity.previous';
/** Where an identity this browser could not read is kept, under the time it was found so: it is never overwritten. */
export const UNREADABLE_KEY = 'schatter.identity.unreadable';

/** What an identity looks like, as chosen here: its picture and its card's. They go with it. */
export const AVATAR_KEY = 'schatter.avatar';
export const CARD_KEY = 'schatter.card';

/** What is stored: the secret as it is, or sealed, or for a while both. */
interface Stored {
  secret?: string;
  sealed?: string;
  /** The one before, which is known to last, while `sealed` is not yet. */
  was?: string;
  /** What `sealed` has to outlast before it is known to last (`keyringSince` when it was made). */
  since?: string;
  pub?: string;
  name?: string;
}

/** Says that everything was written again after `renew`. */
const RENEWED_KEY = 'schatter.renewed';
/** A plain key was written since the storage's file was made: it is to be made anew. */
const RENEW_KEY = 'schatter.renew';

const isSecret = (v: unknown): v is string => typeof v === 'string' && /^[0-9a-f]{64}$/.test(v);
const bridge = () => (typeof window === 'undefined' ? undefined : window.schatterDesktop);
/** How long the window waits for the keyring before it says that it waits. */
const START_MS = 3000;

function stored(): Stored | null {
  const kept = loadJson<Stored | null>(IDENTITY_KEY, null);
  return kept && typeof kept === 'object' ? kept : null;
}

/** Writes and reads back. A plain key, where it is to be sealed, marks the storage first. */
function write(kept: Stored, at = IDENTITY_KEY): boolean {
  try {
    if (kept.secret && bridge()?.seal) localStorage.setItem(RENEW_KEY, '1');
    const text = JSON.stringify(kept);
    localStorage.setItem(at, text);
    return localStorage.getItem(at) === text;
  } catch {
    return false;
  }
}

/** Whether what was sealed then has outlasted what a keyring may have had in its memory only. */
const lasted = (since?: string) => !!since && !!bridge()?.keyringSince && since !== bridge()?.keyringSince;
const now = () => bridge()?.keyringSince ?? undefined;

const marked = () => localStorage.getItem(RENEW_KEY) !== null;
/** Where the ones put aside are. */
const aside = () => Object.keys(localStorage).filter((k) => k.startsWith(`${PREVIOUS_KEY}.`));

class Keyring {
  /**
   * How the key is kept, for the settings: sealed; as it is until the next start (`next`) or until
   * the computer was started anew (`boot`); as it is, since the system does not say when that was
   * (`unsure`); or as it is, and why. Null in a browser and before it is known.
   */
  how = $state<'sealed' | 'next' | 'boot' | 'unsure' | KeyringWhy | null>(null);
  /**
   * The secret sealed last, and as what; `was` and `since` as in `Stored`. `proven`: one of the two
   * is known to last.
   */
  private sealed: { secret: string; as: string; was?: string; since?: string; proven: boolean } | null = null;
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
    const raw = localStorage.getItem(IDENTITY_KEY);
    const kept = stored();
    if (!kept?.sealed) return 'wrong';
    let as = kept.sealed;
    // With nothing beside it, it was known to last when the rest went.
    let lasts = (!kept.secret && !kept.was) || lasted(kept.since);
    let said = await this.unseal(as, kept.pub, how);
    if (said === 'wrong' && kept.was) {
      said = await this.unseal((as = kept.was), kept.pub, how);
      lasts = true;
    }
    if (typeof said === 'string') return said;
    // Another took its place while the system was asking: what it says now is of nobody here.
    if (localStorage.getItem(IDENTITY_KEY) !== raw) return 'wrong';
    this.sealed = { secret: said.text, as, ...(lasts ? {} : { was: kept.was, since: kept.since ?? now() }), proven: lasts || !!kept.was };
    this.anew = said.again;
    this.opened = { secret: said.text, pub: said.pub, name: this.whose.name };
    this.how = marked() ? this.soon : 'sealed';
    if (kept.was) this.keep(this.opened);
    return null;
  }

  /** What was sealed for `pub`, or why it does not open. Whoever it opens as has to be who was put in. */
  private async unseal(sealed: string, pub: string | undefined, how: { ms?: number; quiet?: boolean; again?: boolean } = {}) {
    const said = (await bridge()?.unseal?.(sealed, { ms: START_MS, ...how })) ?? { why: 'none' as const };
    if ('why' in said) return said.why;
    if (!isSecret(said.text) || !pub || toHex(ed25519.getPublicKey(fromHex(said.text))) !== pub) return 'wrong' as const;
    return { ...said, pub };
  }

  /** What a key that lies here as it is waits for. */
  private get soon(): 'next' | 'boot' | 'unsure' {
    const since = now();
    return !since ? 'unsure' : since.startsWith('boot:') ? 'boot' : 'next';
  }

  /**
   * Keeps `id`. Written before this returns, and whatever happens after, it can be opened. False
   * where it could not be stored: then what was stored before still is.
   */
  keep(id: Identity): boolean {
    const { secret, pub, name } = id;
    if (this.sealed?.secret !== secret) {
      if (!write({ secret, pub, name })) return false;
      this.latest = id;
      if (this.how === 'sealed') this.how = this.soon;
      if (bridge()?.seal) void this.seal(id);
      return true;
    }
    this.latest = id;
    const { as, was, since, proven } = this.sealed;
    const kept = { sealed: as, ...(was ? { was } : {}), ...(since ? { since } : {}), pub, name };
    // Written and read back; where it was not, as it is.
    return (proven && write(kept)) || write({ secret, ...kept });
  }

  private latest: Identity | null = null;

  /** Seals a secret and opens it again. What was made, or why not. */
  private async make(secret: string, ask = false): Promise<{ sealed: string } | { why: KeyringWhy }> {
    const desktop = bridge();
    const made = (await desktop?.seal?.(secret, ask)) ?? { why: 'none' as const };
    if ('why' in made) return made;
    const back = (await desktop?.unseal?.(made.sealed)) ?? { why: 'none' as const };
    if ('why' in back) return back;
    return back.text === secret ? made : { why: 'wrong' };
  }

  /** Seals `id` and keeps it so. With `ask` the system may put a question to the person. */
  async seal(id: Identity, ask = false): Promise<void> {
    this.latest = id;
    if (!bridge()?.seal) return;
    const made = await this.make(id.secret, ask);
    // Renamed meanwhile, or another one by now: that one is kept, and seals itself.
    const latest: Identity = this.latest;
    if (latest.secret !== id.secret) return;
    const had = this.sealed?.secret === id.secret && this.sealed.proven ? this.sealed : null;
    if ('sealed' in made) {
      // The one that is known to last stays beside a new one until that is known to as well.
      this.sealed = { secret: id.secret, as: made.sealed, since: now(), ...(had ? { was: had.was ?? had.as } : {}), proven: !!had };
      if (!had) this.how = this.soon;
      this.keep(latest);
      return;
    }
    if (had) return;
    this.sealed = null;
    this.how = made.why;
    write({ secret: latest.secret, pub: latest.pub, name: latest.name });
  }

  /**
   * Before the app is loaded (main.ts): null once there may be an identity, or why the one here does
   * not open. Where what was sealed is known to last by now, the plain key goes.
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
    const kept = stored();
    // Written by an app that did not mark it yet.
    if (desktop.seal && [kept, ...aside().map((at) => loadJson<Stored | null>(at, null))].some((k) => isSecret(k?.secret))) localStorage.setItem(RENEW_KEY, '1');
    if (this.shut) {
      const why = await this.open();
      if (!why) await this.clean();
      return why;
    }
    if (!kept?.sealed || !isSecret(kept.secret)) return null;
    const why = await this.open({ quiet: true });
    if (!why && this.opened?.secret === kept.secret) {
      this.keep(this.opened);
      await this.clean();
      return null;
    }
    // Still there as it is, and that is who we are. What was sealed stays for a start that can open
    // it, unless the keyring says that it never will.
    this.opened = null;
    this.sealed = why && why !== 'wrong' ? { secret: kept.secret, as: kept.sealed, was: kept.was, since: kept.since, proven: false } : null;
    this.how = why;
    return null;
  }

  /** Once the window stands: a key that is still here as it is gets sealed, and those put aside. */
  async settle(id: Identity): Promise<void> {
    if (!bridge()?.seal) return;
    if (!this.sealed || (this.anew && !this.sealed.was)) await this.seal(id);
    for (const at of aside()) {
      const kept = loadJson<Stored | null>(at, null);
      if (!kept || !isSecret(kept.secret) || kept.sealed) continue;
      const made = await this.make(kept.secret);
      // It would be the same for each.
      if ('why' in made) return;
      write({ ...kept, sealed: made.sealed, since: now() }, at);
    }
  }

  /**
   * With the keyring open: of those put aside, the plain key goes where what was sealed is known to
   * last. Once no plain key is left, the storage gets a new file. Whatever does not work
   * is tried again at the next start, and until then the settings do not say that it is done.
   */
  async clean(): Promise<void> {
    if (!marked()) return;
    let left = isSecret(stored()?.secret);
    for (const at of aside()) {
      const kept = loadJson<Stored | null>(at, null);
      if (!kept || !isSecret(kept.secret)) continue;
      const { secret, sealed, since, ...rest } = kept;
      const said = sealed ? await this.unseal(sealed, kept.pub, { quiet: true }) : 'none';
      const opens = typeof said === 'object' && said.text === secret;
      if (opens && lasted(since) && write({ sealed, ...rest }, at)) continue;
      left = true;
      if (opens && !since && now()) write({ ...kept, since: now() }, at);
      // To be sealed anew once the window stands.
      if (said === 'wrong') write({ secret, ...rest }, at);
    }
    if (!left && (await this.renew())) this.how = 'sealed';
  }

  /**
   * Chromium only ever adds to the file this storage is in: what was written over stays readable in
   * it for months. So the app empties the storage, which makes a new file, and all of it is written
   * again. A copy lies beside it until a later start has found everything back in its place. False
   * where there is no new file: the mark stays, and the next start does it again.
   */
  private async renew(): Promise<boolean> {
    const all = Object.fromEntries(Object.keys(localStorage).map((k) => [k, localStorage.getItem(k) ?? '']));
    delete all[RENEW_KEY];
    const made = (await bridge()?.renewStorage?.(all)) === true;
    try {
      this.putBack(all);
      if (made) localStorage.removeItem(RENEW_KEY);
      else localStorage.setItem(RENEW_KEY, '1');
      return made;
    } catch (e) {
      // Not all of it went back: without the word that it did, the next start does it from the copy.
      console.error('[schatter] the storage is not whole', e);
      return false;
    }
  }

  private putBack(all: Record<string, string>): void {
    // The word that all of it is back is said last, whatever an earlier time left in `all`.
    for (const [k, v] of Object.entries(all)) if (k !== RENEWED_KEY) localStorage.setItem(k, v);
    localStorage.setItem(RENEWED_KEY, '1');
  }

  /**
   * The identity that does not open is put aside as it is, and `id` takes its place; with none, a
   * new one is made at the start that follows. False where that cannot be stored: then nothing changed.
   */
  replaceShut(id: Identity | null): boolean {
    try {
      const raw = localStorage.getItem(IDENTITY_KEY);
      const { pub } = this.whose;
      if (raw === null || !this.putAside(raw, pub)) return false;
      if (!id) localStorage.removeItem(IDENTITY_KEY);
      else if (!write({ secret: id.secret, pub: id.pub, name: id.name })) return false;
      // The pictures kept here are of who goes: worn by another they would tell that both are one.
      if (id?.pub !== pub) for (const key of [AVATAR_KEY, CARD_KEY]) localStorage.removeItem(key);
      return true;
    } catch {
      return false;
    }
  }

  /** `id` put aside, as it is kept now, before another takes its place. False where it could not be. */
  keepPrevious(id: Identity): boolean {
    const { secret, pub, name } = id;
    const had = this.sealed?.secret === secret ? this.sealed : null;
    const kept: Stored = { ...(had?.proven ? {} : { secret, since: had?.since }), ...(had ? { sealed: had.was ?? had.as } : {}), pub, name };
    try {
      return this.putAside(JSON.stringify(kept), pub);
    } catch {
      return false; // storage full or blocked
    }
  }

  /**
   * Keeps `raw` under the first 8 of its key, or under a number after that where something else has
   * the name: it may be the same key in a form that no longer opens.
   */
  private putAside(raw: string, pub: string): boolean {
    const { secret, sealed } = JSON.parse(raw) as Stored;
    const same = (at: string) => {
      const there = loadJson<Stored | null>(at, null);
      return !!there && (secret ? there.secret === secret : !!sealed && there.sealed === sealed);
    };
    const name = `${PREVIOUS_KEY}.${pub.slice(0, 8)}`;
    let at = name;
    for (let n = 1; localStorage.getItem(at) !== null; n++) {
      if (same(at)) return true;
      at = `${name}.${n}`;
    }
    if (secret && bridge()?.seal) localStorage.setItem(RENEW_KEY, '1');
    localStorage.setItem(at, raw);
    return localStorage.getItem(at) === raw;
  }
}

export const keyring = new Keyring();
