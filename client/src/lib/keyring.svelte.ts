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
// The second rule is that nobody has to enter a password for this, the keyring's own included:
//
// - By itself the plain key goes only where what was sealed opened without a question to the person,
//   and the keyring asked for none since the computer was started. Else only "Seal it now" does it.
// - A keyring may be locked later all the same. Whoever had to open it is offered once to switch the
//   sealing off, which the settings offer always (`switchOff`). Off, the keyring is left alone.
//
// Dropped, a plain key can still be read in the file Chromium keeps this storage in. What takes its
// place says so (`renew`), and says it until there is a new file. That needs no room of its own:
// the storage may be full, and then everything here has to go on as well.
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
  /** A plain key lay here since the storage's file was made: it is to be made anew. */
  renew?: true;
  pub?: string;
  name?: string;
}

/** Says that everything was written again after `renew`. */
const RENEWED_KEY = 'schatter.renewed';
/** Said `renew` for all of the storage in an earlier version. */
const RENEW_KEY = 'schatter.renew';

/** What the person chose: sealing switched `off`; or that they were `offered` that. */
const CHOICE_KEY = 'schatter.keyring';
/** Since when the keyring wanted a password: `keyringSince` at a start that found it locked. */
const ASKED_KEY = 'schatter.keyring.asked';

const isSecret = (v: unknown): v is string => typeof v === 'string' && /^[0-9a-f]{64}$/.test(v);
const bridge = () => (typeof window === 'undefined' ? undefined : window.schatterDesktop);
/** How long the window waits for the keyring before it says that it waits. */
const START_MS = 3000;
/** How long one try of the person's own waits for them to answer the system's question. */
const ASK_MS = 60_000;

function stored(): Stored | null {
  const kept = loadJson<Stored | null>(IDENTITY_KEY, null);
  return kept && typeof kept === 'object' ? kept : null;
}

const at = (key: string) => loadJson<Stored | null>(key, null);

/** Writes and reads back. False where it was not stored: then what was there still is. */
function write(kept: Stored, key = IDENTITY_KEY): boolean {
  try {
    const { renew: _, ...rest } = kept;
    const before = at(key);
    const renew = !kept.secret && (isSecret(before?.secret) || before?.renew);
    const text = JSON.stringify(renew ? { ...rest, renew } : rest);
    localStorage.setItem(key, text);
    return localStorage.getItem(key) === text;
  } catch {
    return false;
  }
}

/** Whether what was sealed then has outlasted what a keyring may have had in its memory only. */
const lasted = (since?: string) => !!since && !!bridge()?.keyringSince && since !== bridge()?.keyringSince;
const now = () => bridge()?.keyringSince ?? undefined;
const off = () => localStorage.getItem(CHOICE_KEY) === 'off';
/** Whether the keyring wanted a password since the computer was started. */
const asked = () => !!now() && localStorage.getItem(ASKED_KEY) === now();
function noteAsked(): void {
  try {
    if (!asked() && now()) localStorage.setItem(ASKED_KEY, now()!);
  } catch {
    /* no room: at worst one who opens the keyring by other means has the key sealed by this */
  }
}

/** Where the ones put aside are. */
const aside = () => Object.keys(localStorage).filter((k) => k.startsWith(`${PREVIOUS_KEY}.`));
/** Says later whether an entry is still what it is now. */
const unchanged = (key: string) => {
  const raw = localStorage.getItem(key);
  return () => localStorage.getItem(key) === raw;
};
/** Whether a plain key can be read here: in an entry, or in what the storage's file still holds. */
const readable = () => localStorage.getItem(RENEW_KEY) !== null || [IDENTITY_KEY, ...aside()].some((k) => isSecret(at(k)?.secret) || !!at(k)?.renew);

class Keyring {
  /**
   * How the key is kept, for the settings: sealed; as it is until the next start (`next`) or until
   * the computer was started anew (`boot`); as it is, since the system does not say when that was
   * (`unsure`), the sealed one could not be stored (`unwritten`) or the person wants it so (`off`);
   * or as it is, and why. Null in a browser and before it is known.
   */
  how = $state<'sealed' | 'next' | 'boot' | 'unsure' | 'unwritten' | 'off' | KeyringWhy | null>(null);
  /**
   * The secret sealed last, and as what; `was` and `since` as in `Stored`. `proven`: one of the two
   * is known to last.
   */
  private sealed: { secret: string; as: string; was?: string; since?: string; proven: boolean } | null = null;
  /** The system has a better key by now: to be sealed anew with it. */
  private anew = false;
  /**
   * What is stored as the identity and does not read, where there was no room to put it aside. It
   * stays there, and nothing is written over it.
   */
  held: string | null = null;
  /** All of the storage was written back, as far as it had to be. If not, a later start does it, over what is kept now. */
  private whole = true;
  /** The keyring wanted a password at this start, and the person was never offered to do without. */
  offer = false;
  /** What the sealed key held, once it was opened. */
  opened: Identity | null = null;

  /** Whether the identity stored here has to be opened before there is one. */
  get shut(): boolean {
    const kept = stored();
    return !this.opened && typeof kept?.sealed === 'string' && !isSecret(kept.secret);
  }

  /** Whether anybody is stored here, opened or not. */
  get there(): boolean {
    return localStorage.getItem(IDENTITY_KEY) !== null;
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
    const { said, sealed } = await this.tried({ as: kept.sealed, was: kept.was, since: kept.since }, !kept.secret && !kept.was, kept.pub, how);
    if (typeof said === 'string') return said;
    // Another took its place while the system was asking: what it says now is of nobody here.
    if (localStorage.getItem(IDENTITY_KEY) !== raw) return 'wrong';
    if (said.asked) {
      noteAsked();
      this.offer = localStorage.getItem(CHOICE_KEY) === null;
    }
    this.sealed = sealed;
    this.anew = said.again;
    this.opened = { secret: said.text, pub: said.pub, name: this.whose.name };
    this.how = readable() ? this.soon : 'sealed';
    if (kept.was) this.keep(this.opened);
    return null;
  }

  /** Opens what was sealed, or the one before it, and says which of them is known to last. `alone`: nothing lay beside it. */
  private async tried(kept: { as: string; was?: string; since?: string }, alone: boolean, pub: string | undefined, how: { ms?: number; quiet?: boolean; again?: boolean }) {
    let { as } = kept;
    // With nothing beside it, it was known to last when the rest went.
    // By itself (`quiet`) it does not count where the keyring wanted a password meanwhile.
    let lasts = alone || (lasted(kept.since) && !(how.quiet && asked()));
    let said = await this.unseal(as, pub, how);
    if (said === 'wrong' && kept.was) {
      said = await this.unseal((as = kept.was), pub, how);
      lasts = true;
    }
    if (typeof said === 'string') return { said, sealed: null };
    return { said, sealed: { secret: said.text, as, ...(lasts ? {} : { was: kept.was, since: kept.since ?? now() }), proven: lasts || !!kept.was } };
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
    if (!this.whole || !this.release()) return false;
    const { secret, pub, name } = id;
    if (this.sealed?.secret !== secret) {
      if (!write({ secret, pub, name })) return false;
      this.latest = id;
      if (this.how === 'sealed') this.how = off() ? 'off' : this.soon;
      if (bridge()?.seal) void this.seal(id);
      return true;
    }
    this.latest = id;
    const { as, was, since, proven } = this.sealed;
    return write({ ...(proven ? {} : { secret }), sealed: as, ...(was ? { was } : {}), ...(since ? { since } : {}), pub, name });
  }

  /** Puts aside what is stored as the identity and does not read. Where it is then; null where there is no room. */
  setAside(raw: string): string | null {
    const key = `${UNREADABLE_KEY}.${Date.now()}`;
    try {
      localStorage.setItem(key, raw);
      this.held = null;
      return key;
    } catch {
      this.held = raw;
      return null;
    }
  }

  /** Whether the identity may be written: nothing is held there, or there is room for it by now. */
  private release(): boolean {
    return this.held === null || this.setAside(this.held) !== null;
  }

  /** Who was kept last. */
  private latest: Identity = { secret: '', pub: '', name: '' };

  /** Seals a secret and opens it again. What was made, or why not. */
  private async make(secret: string, ask = false): Promise<{ sealed: string } | { why: KeyringWhy }> {
    const desktop = bridge();
    const made = (await desktop?.seal?.(secret, ask)) ?? { why: 'none' as const };
    if ('why' in made) return made;
    const back = (await desktop?.unseal?.(made.sealed)) ?? { why: 'none' as const };
    if ('why' in back) return back;
    return back.text === secret ? made : { why: 'wrong' };
  }

  /**
   * Seals `id` and keeps it so. With `ask` the system may put a question to the person. Null, or why
   * it was not: where the sealing is switched off it stays so until something was sealed.
   */
  async seal(id: Identity, ask = false): Promise<KeyringWhy | 'unwritten' | null> {
    this.latest = id;
    const wasOff = off();
    if (!bridge()?.seal || this.held !== null || (wasOff && !ask)) return null;
    // Renamed meanwhile, or another one by now: that one is kept, and seals itself. Or switched off.
    const same = () => this.latest.secret === id.secret && (wasOff || !off());
    const before = this.sealed?.secret === id.secret ? this.sealed : null;
    if (before && !before.proven) {
      // Sealed already, by a start whose keyring opened. It may be known to last by now, which a new
      // one is not: it goes only where the keyring says that it will never open it.
      const { said, sealed } = await this.tried(before, false, id.pub, ask ? { ms: ASK_MS } : { quiet: true });
      if (!same()) return null;
      if (typeof said === 'object') {
        this.sealed = sealed;
        this.anew = said.again;
        this.how = this.keep(this.latest) ? this.soon : 'unwritten';
        if (ask) await this.rest();
        return null;
      }
      if (said !== 'wrong') return (this.how = said);
      this.sealed = null;
    }
    const made = await this.make(id.secret, ask);
    if (!same()) return null;
    const had = this.sealed?.secret === id.secret && this.sealed.proven ? this.sealed : null;
    if ('sealed' in made) {
      // The one that is known to last stays beside a new one until that is known to as well.
      this.sealed = { secret: id.secret, as: made.sealed, since: now(), ...(had ? { was: had.was ?? had.as } : {}), proven: !!had };
      const kept = this.keep(this.latest);
      // No room for it: what is stored is what there was.
      if (!kept) this.sealed = had;
      if (wasOff && !kept) return 'unwritten';
      if (wasOff) this.choose('offered');
      if (!had) this.how = kept ? this.soon : 'unwritten';
      if (ask) await this.rest();
      return kept ? null : 'unwritten';
    }
    if (had || wasOff) return made.why;
    this.sealed = null;
    this.how = made.why;
    const { secret, pub, name } = this.latest;
    write({ secret, pub, name });
    return made.why;
  }

  /** With the keyring open on the person's word: those put aside as well. The new file waits for the next start, when nothing else writes to it. */
  private async rest(): Promise<void> {
    const left = await this.drop(true);
    if (off()) return;
    if (!left && this.how === this.soon) this.how = 'next';
    await this.sealAside();
  }

  /** The person was offered to switch the sealing off, once. */
  offered(): void {
    this.offer = false;
    if (!off()) this.choose('offered');
  }

  private choose(what: 'off' | 'offered' | null): boolean {
    try {
      if (what) localStorage.setItem(CHOICE_KEY, what);
      else localStorage.removeItem(CHOICE_KEY);
      return true;
    } catch {
      if (what === 'offered') localStorage.removeItem(CHOICE_KEY);
      return false;
    }
  }

  /**
   * Keeps every identity here as it is from now on, and leaves the keyring alone. The choice is
   * stored first: a start that finds a sealed key then goes on with this. False where the key could
   * not be stored: then nothing changed.
   */
  async switchOff(id: Identity): Promise<boolean> {
    if (!this.whole || this.held !== null) return false;
    const before = localStorage.getItem(CHOICE_KEY);
    if (!this.choose('off')) return false;
    if (!this.layOpen(id)) {
      this.choose(before === 'offered' ? 'offered' : null);
      return false;
    }
    await this.layAsideOpen();
    return true;
  }

  /** Stores the identity as it is. What is sealed goes only once the plain key beside it was read back. */
  private layOpen({ secret, pub, name }: Identity): boolean {
    if (!write({ ...stored(), secret, pub, name })) return false;
    write({ secret, pub, name });
    this.latest = { secret, pub, name };
    this.sealed = null;
    this.how = 'off';
    return true;
  }

  /** The same for those put aside, as far as the keyring opens them without a question. */
  private async layAsideOpen(): Promise<void> {
    for (const key of aside()) {
      const kept = at(key);
      if (!kept?.sealed) continue;
      const still = unchanged(key);
      let { secret } = kept;
      // The one before it is the one that is known to last.
      for (const sealed of isSecret(secret) ? [] : [kept.sealed, kept.was]) {
        const said = sealed && !secret ? await this.unseal(sealed, kept.pub, { quiet: true }) : null;
        if (said && typeof said === 'object') secret = said.text;
      }
      if (secret && off() && still() && write({ ...kept, secret }, key)) write({ secret, pub: kept.pub, name: kept.name }, key);
    }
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
    const back = localStorage.getItem(RENEWED_KEY) !== null;
    // Nobody new is made because the one there is did not come back.
    const lost = () => new Error('the storage could not be written back');
    if (left === false) {
      // There is a copy that could not be read this time. The word stays, if it was said: without it
      // a later start would put what is old by then over what is here.
      if (!back) this.whole = false;
      if (!back && !this.there) throw lost();
    } else if (left && !back) {
      // What is here was written after the copy was made, and stays.
      const missing = Object.entries(left).filter(([k]) => localStorage.getItem(k) === null);
      if (!(await this.putBack(Object.fromEntries(missing))) && !this.there) throw lost();
    } else if (left) await desktop.storageKept?.();
    else localStorage.removeItem(RENEWED_KEY);
    const kept = stored();
    if (this.shut) {
      const why = await this.open();
      if (!why) await this.clean();
      return why;
    }
    if (off()) {
      const { secret, pub = '', name = '' } = kept ?? {};
      if (this.whole && kept?.sealed && isSecret(secret)) this.layOpen({ secret, pub, name });
      this.how = 'off';
      if (this.whole) await this.layAsideOpen();
      return null;
    }
    if (!kept?.sealed || !isSecret(kept.secret)) return null;
    const why = await this.open({ quiet: true });
    if (!why && this.opened?.secret === kept.secret) {
      if (!this.keep(this.opened) && this.whole) this.how = 'unwritten';
      await this.clean();
      return null;
    }
    // Still there as it is, and that is who we are. What was sealed stays for a start that can open
    // it, unless the keyring says that it never will.
    if (why === 'locked') noteAsked();
    this.opened = null;
    this.sealed = why && why !== 'wrong' ? { secret: kept.secret, as: kept.sealed, was: kept.was, since: kept.since, proven: false } : null;
    this.how = why;
    return null;
  }

  /** Once the window stands: a key that is still here as it is gets sealed, and those put aside. */
  async settle(id: Identity): Promise<void> {
    if (!bridge()?.seal || this.held !== null || !this.whole || off()) return;
    if (!this.sealed || (this.anew && !this.sealed.was)) await this.seal(id);
    await this.sealAside();
  }

  private async sealAside(): Promise<void> {
    for (const key of aside()) {
      const kept = at(key);
      if (!kept || !isSecret(kept.secret) || kept.sealed) continue;
      const still = unchanged(key);
      const made = await this.make(kept.secret);
      // It would be the same for each.
      if ('why' in made || off()) return;
      if (still() && !write({ ...kept, sealed: made.sealed, since: now() }, key)) this.how = 'unwritten';
    }
  }

  /**
   * Before anything else is here (main.ts, Locked.svelte), with the keyring open: once no plain key
   * is stored any more, the storage gets a new file. Whatever does not work is tried again at the
   * next start, and until then the settings do not say that it is done.
   */
  async clean(): Promise<void> {
    // Not all of the storage is back, and the copy of it is the only whole one.
    if (!this.whole) return;
    if (off()) {
      // Switched off, and not all of it was done.
      if (this.opened && this.layOpen(this.opened)) await this.layAsideOpen();
      return;
    }
    if (!readable()) return;
    if (await this.drop(false)) return;
    this.how = (await this.renew()) ? 'sealed' : 'next';
  }

  /** Of those put aside, the plain key goes where what was sealed is known to last. Whether one is left, or the identity's own. `byHand`: on the person's word, whatever the keyring wanted before. */
  private async drop(byHand: boolean): Promise<boolean> {
    for (const key of aside()) {
      const kept = at(key);
      if (!kept || !isSecret(kept.secret)) continue;
      const { secret, sealed, since, ...rest } = kept;
      const still = unchanged(key);
      const said = sealed ? await this.unseal(sealed, kept.pub, { quiet: true }) : 'none';
      // Switched off meanwhile, or written by somebody else.
      if (off()) return true;
      if (!still()) continue;
      const opens = typeof said === 'object' && said.text === secret;
      if (opens && lasted(since) && (byHand || !asked())) write({ sealed, ...rest }, key);
      else if (opens && !since && now()) write({ ...kept, since: now() }, key);
      // To be sealed anew once the window stands.
      else if (said === 'wrong') write({ secret, ...rest }, key);
    }
    return [IDENTITY_KEY, ...aside()].some((key) => isSecret(at(key)?.secret));
  }

  /**
   * Chromium only ever adds to the file this storage is in: what was written over stays readable in
   * it for months. So the app empties the storage, which makes a new file, and all of it is written
   * again. A copy lies beside it until a later start has found everything back in its place. False
   * where there is no new file: the mark stays, and the next start does it again.
   */
  private async renew(): Promise<boolean> {
    const all = Object.fromEntries(Object.keys(localStorage).map((k) => [k, localStorage.getItem(k) ?? '']));
    const made = (await bridge()?.renewStorage?.(all)) === true;
    return (await this.putBack(all, made)) && made;
  }

  /** Writes `all` back. `renewed`: into a new file, so that nothing has to be said of the old one any more. */
  private async putBack(all: Record<string, string>, renewed = false): Promise<boolean> {
    try {
      // The word that all of it is back is said last, whatever an earlier time left in `all`.
      for (const [k, v] of Object.entries(all)) if (k !== RENEWED_KEY) localStorage.setItem(k, v);
      if (renewed) {
        localStorage.removeItem(RENEW_KEY);
        for (const key of [IDENTITY_KEY, ...aside()]) {
          const { renew, ...rest } = at(key) ?? {};
          if (renew) localStorage.setItem(key, JSON.stringify(rest));
        }
      }
    } catch (e) {
      // Not all of it went back: without the word that it did, the next start does it from the copy.
      console.error('[schatter] the storage is not whole', e);
      this.whole = false;
      return false;
    }
    try {
      localStorage.setItem(RENEWED_KEY, '1');
    } catch {
      // No room for the word. All is back, so the copy goes now: later it would be older than what is here.
      await bridge()?.storageKept?.();
    }
    return true;
  }

  /**
   * The identity that does not open is put aside as it is, and `id` takes its place; with none, a
   * new one is made at the start that follows. False where that cannot be stored: then nothing changed.
   */
  replaceShut(id: Identity | null): boolean {
    if (!this.whole) return false;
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
    if (!this.whole || !this.release()) return false;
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
    const same = (key: string) => {
      const there = at(key);
      return !!there && (secret ? there.secret === secret : !!sealed && there.sealed === sealed);
    };
    const name = `${PREVIOUS_KEY}.${pub.slice(0, 8)}`;
    let key = name;
    for (let n = 1; localStorage.getItem(key) !== null; n++) {
      if (same(key)) return true;
      key = `${name}.${n}`;
    }
    localStorage.setItem(key, raw);
    return localStorage.getItem(key) === raw;
  }
}

export const keyring = new Keyring();
