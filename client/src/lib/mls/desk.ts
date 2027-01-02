// What one device does in the encrypted channels of one server: the module (module.ts) with a place
// to keep its state, one question after the other. What an answer asks to be stored is stored before
// anything of it is sent or told: a crash in between is made good by the module at the next start.
// No page, no worker and no browser storage here, so that the tests can run it.
import type { At } from './exit.ts';
import { MlsEnded, type MlsModule } from './module.ts';

export type Status =
  | { is: 'open' }
  | { is: 'waiting'; keeper: boolean }
  | { is: 'unproven'; strangers: string[] }
  | { is: 'closed' }
  | { is: 'broken'; why: 'set_back' | 'rules' | 'split' | 'full' };

/** A device, as its person's identity vouched for it. */
export interface Device {
  user: string;
  key: string;
  kind: string;
  ts: number;
  sig: string;
}
export interface Readers {
  devices: Device[];
  keepers: string[];
  /** Thirty digits that are the same for everybody in the same group at the same time. */
  code: string;
}
/** A channel as it stands now. `readers` stays what it was last while the group cannot be looked into. */
export interface Held {
  status: Status;
  at: At | null;
  /** The first epoch there is a key of. */
  from: At | null;
  readers: Readers | null;
}
/** What happened in a channel, `at` the epoch it led to: a line before the messages of that one. */
export type Line = { at: At } & (
  | { k: 'letIn' | 'keeper'; by: string; who: string[] }
  /** Whoever made the change may only have been asked to: for one who left, or whom an admin took out. */
  | { k: 'takenOut' | 'keeperGone'; who: string[] }
  | { k: 'device' | 'deviceGone'; who: string[]; kind: string }
  | { k: 'restarted'; by: string }
  | { k: 'missed' }
  | { k: 'bad'; who: string[]; by?: string }
);

interface Change {
  by: Device;
  joined: boolean;
  added: Device[];
  removed: Device[];
  let_in: string[];
  gone: string[];
  keepers: string[] | null;
}
type Event =
  | ({ e: 'status'; channel: string; at: At | null } & Status)
  | { e: 'change'; channel: string; at: At; change: Change }
  | { e: 'restarted'; channel: string; at: At; by: string }
  | { e: 'missed' | 'missing'; channel: string }
  | { e: 'no_device'; channel: string; users: string[] }
  | { e: 'bad'; channel: string; user: string; by: string | null }
  | { e: 'copied' }
  | { e: 'device'; device: Device; gone: boolean };
interface Out {
  store: [string, string | null][];
  send: Record<string, unknown>[];
  tell: Event[];
  wake: number | null;
}

export interface Ask {
  f: string;
  [key: string]: unknown;
}

/**
 * Why a device takes no part: it was removed; its person has as many as there can be; or something
 * else works with a copy of its state, and it sends nothing more until it is renewed.
 */
export type Why = 'removed' | 'full' | 'copied';

/** What is said to the page. */
export type Said =
  | { t: 'send'; frame: Record<string, unknown> }
  /** Which device this is. */
  | { t: 'device'; key: string }
  | { t: 'channel'; channel: string; held: Held | null }
  /** All that happened in a channel, as far as it is kept. */
  | { t: 'lines'; channel: string; lines: Line[] }
  /** The server no longer lists it, and nobody was seen to have ended it. */
  | { t: 'missing'; channel: string; name: string }
  | { t: 'no_device'; channel: string; users: string[] }
  /** This is a new device from the next connection on, which has to begin now. */
  | { t: 'renewed' }
  /**
   * This device is out until its person does something. `names`: what the channels it has are called,
   * since a server lists them only to a device that says which one it is.
   */
  | { t: 'out'; why: Why; names: Record<string, string> }
  /** Devices of one's own that are new since this one last looked. */
  | { t: 'new_devices'; devices: Device[] };

/** Where the state is kept: all there is, and changes that are made together or not at all. */
export interface Shelf {
  read(): Promise<[key: string, value: Uint8Array][]>;
  write(puts: [key: string, value: Uint8Array | null][]): Promise<void>;
}

/** Keys kept of one's own devices. */
const MAX_SEEN = 1000;
/** Lines kept of one channel. */
const MAX_LINES = 200;
/** How long after this device made itself a new one it leaves that to its person: a server can bring it about. */
const RENEW_AGAIN = 24 * 3600 * 1000;
/** A name that is kept of a channel, to say it if the server lists it no more. */
const MAX_NAME = 200;

export const text64 = (bytes: Uint8Array): string => {
  let s = '';
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
};
const bytes64 = (text: string): Uint8Array => Uint8Array.from(atob(text), (c) => c.charCodeAt(0));
const json = <T>(bytes: Uint8Array | undefined, or: T): T => {
  try {
    return bytes ? (JSON.parse(new TextDecoder().decode(bytes)) as T) : or;
  } catch {
    return or;
  }
};
const packed = (v: unknown): Uint8Array => new TextEncoder().encode(JSON.stringify(v));
const sameList = (a: string[], b: string[]) => a.length === b.length && a.every((x) => b.includes(x));

/**
 * The lines one change makes, held against who was in before it. A device that comes back into its
 * own place is no news; fresh keys are none either.
 */
export function linesOf(change: Change, at: At, before: Readers | null): Line[] {
  const { by, joined, added, removed, let_in, gone, keepers } = change;
  const lines: Line[] = [];
  const known = new Set(before?.devices.map((d) => d.key));
  if (let_in.length) lines.push({ at, k: 'letIn', by: by.user, who: let_in });
  for (const d of joined ? [by, ...added] : added) {
    if (!let_in.includes(d.user) && !known.has(d.key)) lines.push({ at, k: 'device', who: [d.user], kind: d.kind });
  }
  if (gone.length) lines.push({ at, k: 'takenOut', who: gone });
  for (const d of removed) if (!gone.includes(d.user)) lines.push({ at, k: 'deviceGone', who: [d.user], kind: d.kind });
  if (keepers && before) {
    const more = keepers.filter((k) => !before.keepers.includes(k));
    const less = before.keepers.filter((k) => !keepers.includes(k) && !gone.includes(k));
    if (more.length) lines.push({ at, k: 'keeper', by: by.user, who: more });
    if (less.length) lines.push({ at, k: 'keeperGone', who: less });
  }
  return lines;
}

/** Who is in after it. */
function after(before: Readers | null, { by, joined, added, removed, keepers }: Change): Readers | null {
  if (!before) return null;
  const away = new Set(removed.map((d) => d.key));
  const come = joined ? [by, ...added] : added;
  for (const d of come) away.add(d.key);
  return { ...before, devices: [...before.devices.filter((d) => !away.has(d.key)), ...come], keepers: keepers ?? before.keepers };
}

export class Desk {
  /** What everything failed with: the module ended, or nothing could be stored. Then this one is of no more use. */
  over: Error | null = null;
  readonly #open: () => MlsModule;
  readonly #who: { server: string; user: string; kind: string };
  readonly #shelf: Shelf;
  readonly #say: (said: Said) => void;
  #mls!: MlsModule;
  #last: Promise<unknown> = Promise.resolve();
  #wake: ReturnType<typeof setTimeout> | null = null;
  #key = '';
  #held = new Map<string, Held>();
  #lines = new Map<string, Line[]>();
  /** What is kept of a channel beside its keys: its name, and since when it is known. */
  #notes = new Map<string, { name: string; since: number; over?: true }>();
  /** Channels made here of which the server has not said yet that they are there. */
  #made = new Set<string>();
  #out: Why | null = null;
  /** When this device last gave way to a copy of it and became a new one by itself; `still` once it did not. */
  #copied: { at: number; still?: true } | null = null;
  /** One's own devices there ever were, as far as this one knows: each is news once. */
  #own: string[] | null = null;

  constructor(open: () => MlsModule, who: { server: string; user: string; kind: string }, shelf: Shelf, say: (said: Said) => void) {
    this.#open = open;
    this.#who = who;
    this.#shelf = shelf;
    this.#say = say;
  }

  /** Reads what is kept, and says to the server which device this is. */
  start(): Promise<void> {
    return this.#after(async () => {
      const kept = new Map(await this.#shelf.read());
      const open = (stored: [string, Uint8Array][]) => {
        this.#mls = this.#open();
        const all = Object.fromEntries(stored.map(([k, v]) => [k, text64(v)]));
        return this.#mls.ask<{ device: Device; out: Out }>({ f: 'open', ...this.#who, stored: all, now: Date.now() });
      };
      const mine = [...kept].filter(([k]) => k === 'device' || k.startsWith('group/') || k.startsWith('keys/'));
      let opened: { device: Device; out: Out };
      const puts: [string, Uint8Array | null][] = [];
      try {
        opened = open(mine);
      } catch (e) {
        if (!kept.has('device')) throw e;
        // The device does not read any more: this is a new one from here on. What it could read stays,
        // and whom its person has not said yes to (`Machine::open`).
        puts.push(['device', null]);
        opened = open(mine.filter(([key]) => key !== 'device'));
      }
      for (const [key, value] of kept) {
        const [what, id] = key.split('/');
        if (what === 'lines') this.#lines.set(id, json<Line[]>(value, []));
        else if (what === 'note') this.#notes.set(id, json(value, { name: '', since: 0 }));
        else if (what === 'made') this.#made.add(id);
      }
      this.#own = json<string[] | null>(kept.get('own'), null);
      this.#copied = json<{ at: number; still?: true } | null>(kept.get('copied'), null);
      this.#key = opened.device.key;
      // Before anything is sent.
      if (this.#copied?.still) this.#outNow('copied');
      await this.#done(opened.out, puts);
      this.#say({ t: 'device', key: this.#key });
      for (const [channel, lines] of this.#lines) this.#say({ t: 'lines', channel, lines });
      // A new device knows of no ending: those there were hold for it too.
      if (!kept.has('device') || puts.length) {
        for (const [channel, note] of this.#notes) if (note.over) await this.#now({ f: 'ended', channel });
      }
      await this.#now({ f: 'connected' });
    });
  }

  /** All that was said of how things stand, for a page that was not there. */
  state(): Said[] {
    // One that is over leads nobody: whoever asks waits for the next.
    if (this.over) return [];
    const said: Said[] = this.#out ? [this.#isOut(this.#out)] : [];
    if (this.#key) said.push({ t: 'device', key: this.#key });
    for (const [channel, lines] of this.#lines) said.push({ t: 'lines', channel, lines });
    for (const [channel, held] of this.#held) said.push({ t: 'channel', channel, held });
    return said;
  }

  /** Asks the module, and answers once what comes of it is stored. Throws what it says no with. */
  ask<T>(ask: Ask): Promise<T> {
    return this.#after(() => this.#now<T>(ask));
  }

  /** A frame of the server's. One that does not read is passed over. */
  frame(frame: { t: string; channel?: string; channels?: { channel: string }[]; devices?: Device[] }): Promise<void> {
    return this.#after(async () => {
      const there = frame.t === 'mls_ready' ? (frame.channels ?? []).map((c) => c.channel) : frame.t === 'mls_state' && frame.channel ? [frame.channel] : [];
      const puts: [string, Uint8Array | null][] = [];
      for (const id of there) if (this.#made.delete(id)) puts.push([`made/${id}`, null]);
      if (frame.t === 'mls_ready') {
        puts.push(...this.#newDevices(frame.devices ?? []));
        // Made here, and the server never took it.
        for (const id of [...this.#made]) await this.#now({ f: 'forget', channel: id });
      }
      await this.#now({ f: 'take', frame }, puts);
    });
  }

  /** Remembers what a channel is called, to say it should the server no longer list it. */
  note(channel: string, name: string): Promise<void> {
    return this.#after(async () => {
      const had = this.#notes.get(channel);
      if (!this.#held.has(channel) || had?.name === name) return;
      const note = { ...had, name: name.slice(0, MAX_NAME), since: had?.since ?? Date.now() };
      this.#notes.set(channel, note);
      await this.#shelf.write([[`note/${channel}`, packed(note)]]);
    });
  }

  /**
   * Somebody else ended it, by an action they signed at `ts`: this person was taken out, or the
   * channel deleted. Whether it counts: one from before this device knew the channel is an old one,
   * shown again, and would cost what can be read there.
   */
  ended(channel: string, ts: number): Promise<boolean> {
    return this.#after(async () => {
      const since = this.#notes.get(channel)?.since ?? 0;
      if (ts < since - CLOCKS_MS) return false;
      const note = { name: '', since, ...this.#notes.get(channel), over: true as const };
      this.#notes.set(channel, note);
      await this.#now({ f: 'ended', channel }, [[`note/${channel}`, packed(note)]]);
      return true;
    });
  }

  /**
   * The person's yes to who is new, for those `shown` to them and nobody else: whoever came in
   * between the look and the press is asked about with a longer list.
   */
  accept(channel: string, shown: string[]): Promise<void> {
    return this.#after(async () => {
      const status = this.#held.get(channel)?.status;
      if (status?.is !== 'unproven' || !status.strangers.every((id) => shown.includes(id))) throw new Error('somebody else is new');
      await this.#now({ f: 'accept', channel, shown });
    });
  }

  /** Lets go of the device, which its person removed: the next one that starts here is a new one. What can be read stays. */
  renew(): Promise<void> {
    return this.#after(async () => {
      const puts = this.#letGo();
      if (this.#copied?.still) puts.push(['copied', packed({ at: this.#copied.at })]);
      await this.#store(puts);
      this.#renewed();
    });
  }

  /** What makes the next one that starts here a new device. The one it was is no news to its person; any other still is. */
  #letGo(): [string, Uint8Array | null][] {
    return [['device', null], ...(this.#own ? ([['own', packed([...new Set([...this.#own, this.#key])])]] as [string, Uint8Array][]) : [])];
  }

  /** A page heard from the server that this device is out: the others are to know, and those that open later. */
  out(why: Why): Promise<void> {
    return this.#after(async () => this.#outNow(why));
  }

  #outNow(why: Why): void {
    if (this.#out === why) return;
    this.#out = why;
    this.#say(this.#isOut(why));
  }

  #isOut(why: Why): Said {
    return { t: 'out', why, names: Object.fromEntries([...this.#notes].filter(([, note]) => !note.over).map(([id, note]) => [id, note.name])) };
  }

  #renewed(): void {
    this.stop();
    this.#say({ t: 'renewed' });
  }

  stop(): void {
    if (this.#wake) clearTimeout(this.#wake);
    this.#wake = null;
    this.over ??= new Error('stopped');
  }

  #newDevices(listed: Device[]): [string, Uint8Array | null][] {
    const had = this.#own;
    // None is forgotten: one the server leaves out and brings back is not new again.
    const keys = [...new Set([...(had ?? []), ...listed.map((d) => d.key)])].slice(-MAX_SEEN);
    if (had && sameList(had, keys)) return [];
    // At the first look there is nothing to hold it against.
    const fresh = had ? listed.filter((d) => d.key !== this.#key && !had.includes(d.key)) : [];
    if (fresh.length) this.#say({ t: 'new_devices', devices: fresh });
    this.#own = keys;
    return [['own', packed(keys)]];
  }

  /** One thing after the other, each to its end. */
  #after<T>(run: () => Promise<T>): Promise<T> {
    const done = this.#last.then(() => {
      if (this.over) throw this.over;
      return run();
    });
    this.#last = done.catch(() => {});
    return done;
  }

  async #now<T>(ask: Ask, more: [string, Uint8Array | null][] = []): Promise<T> {
    let ok: unknown;
    try {
      ok = this.#mls.ask<unknown>({ ...ask, now: Date.now() });
    } catch (e) {
      // A no is an answer. That the module ended is not.
      if (e instanceof MlsEnded) this.#fail(e);
      if (more.length) await this.#store(more);
      throw e;
    }
    const channel = ask.channel as string;
    if (ask.f === 'create') {
      this.#made.add(channel);
      more.push([`made/${channel}`, new Uint8Array()]);
    }
    const it = ok as Partial<Out> & { out?: Out };
    const out = it && typeof it === 'object' ? (Array.isArray(it.store) ? (it as Out) : it.out) : undefined;
    if (out) await this.#done(out, more);
    return ok as T;
  }

  #fail(e: unknown): never {
    this.over = e instanceof Error ? e : new Error(String(e));
    throw this.over;
  }

  async #store(puts: [string, Uint8Array | null][]): Promise<void> {
    if (!puts.length) return;
    try {
      await this.#shelf.write(puts);
    } catch (e) {
      // The module is ahead of what is kept now. Nothing of it may be sent.
      this.#fail(new StorageError(e instanceof Error ? e.message : String(e)));
    }
  }

  async #done(out: Out, more: [string, Uint8Array | null][]): Promise<void> {
    const puts: [string, Uint8Array | null][] = out.store.map(([key, value]) => [key, value === null ? null : bytes64(value)]);
    const said: Said[] = [];
    const lines = new Set<string>();
    for (const [key, value] of out.store) {
      // Forgotten: with all that was kept beside it.
      if (value !== null || !key.startsWith('group/')) continue;
      const id = key.slice('group/'.length);
      for (const what of ['note', 'lines', 'made']) puts.push([`${what}/${id}`, null]);
      for (const kept of [this.#held, this.#notes, this.#lines, this.#made]) kept.delete(id);
      said.push({ t: 'channel', channel: id, held: null }, { t: 'lines', channel: id, lines: [] });
    }
    const line = (channel: string, more: Line[]) => {
      if (!more.length) return;
      this.#lines.set(channel, [...(this.#lines.get(channel) ?? []), ...more].slice(-MAX_LINES));
      lines.add(channel);
    };
    for (const e of out.tell) {
      if (e.e === 'copied') continue;
      if (e.e === 'device') {
        if (e.gone || this.#own?.includes(e.device.key)) continue;
        this.#own = [...(this.#own ?? [this.#key]), e.device.key].slice(-MAX_SEEN);
        said.push({ t: 'new_devices', devices: [e.device] });
        more.push(['own', packed(this.#own)]);
        continue;
      }
      const { channel } = e;
      const held = this.#held.get(channel);
      // After the messages of the epoch there is.
      const at = { generation: held?.at?.generation ?? 0, epoch: (held?.at?.epoch ?? -1) + 1 };
      if (e.e === 'change') {
        line(channel, linesOf(e.change, e.at, held?.readers ?? null));
        if (e.change.gone.includes(this.#who.user)) {
          const note = { name: '', since: 0, ...this.#notes.get(channel), over: true as const };
          this.#notes.set(channel, note);
          more.push([`note/${channel}`, packed(note)]);
        } else if (e.change.let_in.includes(this.#who.user)) {
          // Let in, perhaps again: what ended it before this is over.
          const note = { name: this.#notes.get(channel)?.name ?? '', since: Date.now() };
          this.#notes.set(channel, note);
          more.push([`note/${channel}`, packed(note)]);
        }
        if (held) held.readers = after(held.readers, e.change);
      } else if (e.e === 'restarted') line(channel, [{ at: e.at, k: 'restarted', by: e.by }]);
      else if (e.e === 'missed') line(channel, [{ at, k: 'missed' }]);
      else if (e.e === 'bad') line(channel, [{ at, k: 'bad', who: [e.user], ...(e.by ? { by: e.by } : {}) }]);
      else if (e.e === 'missing') said.push({ t: 'missing', channel, name: this.#notes.get(channel)?.name ?? '' });
      else if (e.e === 'no_device') said.push({ t: 'no_device', channel, users: e.users });
      else {
        const { e: _, channel: __, at, ...status } = e as Extract<Event, { e: 'status' }>;
        const readers = this.#mls.ask<Readers | null>({ f: 'readers', channel }) ?? ((status as Status).is === 'closed' ? null : (held?.readers ?? null));
        const from = this.#mls.ask<At | null>({ f: 'reads_from', channel });
        const next: Held = { status: status as Status, at, from, readers };
        this.#held.set(channel, next);
        said.push({ t: 'channel', channel, held: next });
      }
    }
    for (const channel of lines) {
      const all = this.#lines.get(channel) ?? [];
      more.push([`lines/${channel}`, packed(all)]);
      said.push({ t: 'lines', channel, lines: all });
    }
    const copied = !this.#copied?.still && out.tell.some((e) => e.e === 'copied');
    const again = copied && !(this.#copied && Math.abs(Date.now() - this.#copied.at) < RENEW_AGAIN);
    if (copied) {
      this.#copied = again || !this.#copied ? { at: Date.now() } : { at: this.#copied.at, still: true };
      puts.push(['copied', packed(this.#copied)]);
      // In the one write, or a window closed in between would go on as the old one.
      if (again) puts.push(...this.#letGo());
    }
    // What goes first: a device that took the place of one that did not read is stored after that went.
    await this.#store([...more, ...puts]);
    if (again) return this.#renewed();
    if (copied) this.#outNow('copied');
    for (const frame of out.send) this.#say({ t: 'send', frame });
    for (const s of said) this.#say(s);
    if (this.#wake) clearTimeout(this.#wake);
    this.#wake = null;
    // No timer lasts longer than this; waking too early costs nothing.
    if (out.wake !== null && !this.over) this.#wake = setTimeout(() => void this.ask({ f: 'tick' }).catch(() => {}), Math.min(Math.max(out.wake - Date.now(), 0), 2 ** 31 - 1));
  }
}

/** What a desk can be asked: what the module answers, and what the desk does beside it. */
export function askDesk(on: Desk, ask: Ask): Promise<unknown> {
  if (ask.f === 'renew') return on.renew();
  if (ask.f === 'out') return on.out(ask.why as Why);
  if (ask.f === 'note') return on.note(ask.channel as string, ask.name as string);
  if (ask.f === 'accept') return on.accept(ask.channel as string, ask.shown as string[]);
  if (ask.f === 'ended') return on.ended(ask.channel as string, ask.ts as number);
  return on.ask(ask);
}

/** How far two clocks may be apart. */
const CLOCKS_MS = 10 * 60 * 1000;

/** What is to be kept could not be. */
export class StorageError extends Error {
  override name = 'StorageError';
}
