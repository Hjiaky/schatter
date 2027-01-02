// The encrypted channels of one server as the page knows them: how each stands, who can read it and
// what happened in it, and what a text becomes before it goes out or is shown. The groups and their
// keys are on a thread of their own (worker.ts); a page that reads a server without such channels
// never loads it.
import { compareAt, type At } from './exit.ts';
import type { Why, Ask, Device, Held, Line, Said } from './desk';
import type { FromWorker, ToWorker } from './worker';
import moduleUrl from './mls.wasm?url';
import { t } from '../i18n.svelte';

export interface Thread {
  post(m: ToWorker): void;
  end(): void;
}

let compiled: Promise<WebAssembly.Module> | null = null;
function module(): Promise<WebAssembly.Module> {
  compiled ??= (async () => {
    const response = await fetch(moduleUrl);
    if (!response.ok) throw new Error(`the module could not be loaded (${response.status})`);
    return WebAssembly.compile(await response.arrayBuffer());
  })();
  compiled.catch(() => (compiled = null));
  return compiled;
}

/** What the page takes its thread from; the checks put their own in its place. */
export const threads = {
  /** Whether this browser has what it needs. Web Locks are only there over HTTPS or on this computer. */
  able: (): boolean =>
    typeof Worker !== 'undefined' &&
    typeof WebAssembly !== 'undefined' &&
    typeof BroadcastChannel !== 'undefined' &&
    typeof indexedDB !== 'undefined' &&
    typeof navigator !== 'undefined' &&
    !!navigator.locks,
  async start(open: Omit<Extract<ToWorker, { t: 'open' }>, 't' | 'module'>, hear: (m: FromWorker) => void): Promise<Thread> {
    const wasm = await module();
    const worker = new Worker(new URL('./worker.ts', import.meta.url), { type: 'module', name: 'encrypted' });
    worker.onmessage = (e: MessageEvent<FromWorker>) => hear(e.data);
    worker.onerror = (e) => hear({ t: 'over', why: 'ended', message: e.message });
    worker.postMessage({ t: 'open', module: wasm, ...open } satisfies ToWorker);
    return { post: (m) => worker.postMessage(m), end: () => worker.terminate() };
  },
};

/** A text as it goes out, and the epoch it was sealed in. */
export interface Sealed {
  meta: string;
  content: string;
  at: At;
}
export type What = 'message' | 'ephemeral' | { edit: { of: At } };
/** Why a message is not shown; `later`: its epoch is still to come here. */
export type Shut = 'form' | 'no_key' | 'split' | 'author' | 'old' | 'damaged' | 'later';
export type Opened = { is: 'open'; text: string; meta: string | null; written: At; at: At } | { is: 'later' } | { is: 'shut'; why: Exclude<Shut, 'later'> };
export interface Came {
  channel: string;
  author: string;
  id: string;
  meta: string;
  content: string;
  kind: 'message' | 'edit' | 'ephemeral';
  new: boolean;
}

/** How long the thread is left alone after it ended by itself, the first time; twice as long each time after. */
const AGAIN_MS = 5_000;
const AGAIN_MOST = 5;

export class Encrypted {
  /** Each channel this device has a part in, or had. */
  held = $state.raw<Record<string, Held>>({});
  lines = $state.raw<Record<string, Line[]>>({});
  /** Channels the server no longer lists, that nobody was seen to have ended, and what they were called. */
  missing = $state.raw<Record<string, string>>({});
  /** Devices of one's own this one had not seen before. */
  fresh = $state.raw<Device[]>([]);
  /** Which device this is. */
  key = $state<string | null>(null);
  /** Why there are none here: the browser `lacks` something, nothing can be stored, or the module ended. */
  trouble = $state<'lacks' | 'storage' | 'ended' | null>(null);

  /** What the thread wants sent, a channel whose state changed, and people without a device. */
  onSend: (frame: Record<string, unknown>) => void = () => {};
  onHeld: (channel: string, held: Held | null, before: Held | undefined) => void = () => {};
  onNoDevice: (channel: string, users: string[]) => void = () => {};
  onRenewed: () => void = () => {};
  onOut: (why: Why, names: Record<string, string>) => void = () => {};

  #thread: Thread | null = null;
  /** Goes up with each thread: what an earlier one still says is not heard. */
  #turn = 0;
  #n = 0;
  #asked = new Map<number, { ok: (v: unknown) => void; no: (e: Error) => void }>();
  #open: Parameters<typeof threads.start>[0] | null = null;
  #again = 0;
  #timer: ReturnType<typeof setTimeout> | null = null;
  /** Whoever waits for a channel to change. */
  #waits = new Set<() => void>();

  get on(): boolean {
    return this.#thread !== null;
  }

  /** There is a connection to a server with encrypted channels. */
  start(open: Parameters<typeof threads.start>[0]): void {
    if (this.#open) return;
    if (!threads.able()) {
      this.trouble = 'lacks';
      return;
    }
    this.#open = open;
    void this.#begin();
  }

  async #begin(): Promise<void> {
    const turn = ++this.#turn;
    try {
      const thread = await threads.start(this.#open!, (m) => turn === this.#turn && this.#hear(m));
      if (turn !== this.#turn) return thread.end();
      this.#thread = thread;
      // Asked while it was being loaded.
      for (const ask of this.#early.splice(0)) thread.post(ask);
    } catch (e) {
      if (turn === this.#turn) this.#over('ended', e);
    }
  }
  #early: ToWorker[] = [];

  /** The connection is gone, and the thread with it. How things stood stays to be looked at. */
  stop(): void {
    this.#turn += 1;
    this.#thread?.end();
    this.#thread = null;
    this.#open = null;
    this.#early = [];
    if (this.#timer) clearTimeout(this.#timer);
    this.#timer = null;
    this.#again = 0;
    this.trouble = null;
    for (const { no } of this.#asked.values()) no(new Error(t('core.conn.notConnected')));
    this.#asked.clear();
    this.#changed();
  }

  /** Another person, or another server: none of it is theirs. */
  forget(): void {
    this.stop();
    this.held = {};
    this.lines = {};
    this.missing = {};
    this.fresh = [];
    this.key = null;
  }

  #over(why: 'storage' | 'ended', e: unknown): void {
    console.error('[schatter] encrypted channels ended', why, e);
    const open = this.#open;
    const again = this.#again;
    this.stop();
    this.trouble = why;
    this.#open = open;
    this.#again = again + 1;
    if (again < AGAIN_MOST) this.#timer = setTimeout(() => void this.#begin(), AGAIN_MS * 2 ** again);
  }

  #post(m: ToWorker): void {
    if (this.#thread) this.#thread.post(m);
    else if (this.#open) this.#early.push(m);
  }

  frame(frame: { t: string } & Record<string, unknown>): void {
    this.#post({ t: 'frame', frame });
  }

  ask<T>(ask: Ask): Promise<T> {
    if (!this.#open) return Promise.reject(new Error(t('core.conn.notConnected')));
    const n = ++this.#n;
    return new Promise<T>((ok, no) => {
      this.#asked.set(n, { ok: ok as (v: unknown) => void, no });
      this.#post({ t: 'ask', n, ask: $state.snapshot(ask) as Ask });
    });
  }

  #hear(m: Said | FromWorker): void {
    if (m.t === 'send') this.onSend(m.frame);
    else if (m.t === 'device') {
      this.key = m.key;
      this.trouble = null;
    } else if (m.t === 'lines') this.lines = { ...this.lines, [m.channel]: m.lines };
    else if (m.t === 'channel') {
      const before = this.held[m.channel];
      const { [m.channel]: _, ...rest } = this.held;
      this.held = m.held ? { ...rest, [m.channel]: m.held } : rest;
      if (!m.held) this.found(m.channel);
      this.onHeld(m.channel, m.held, before);
      this.#changed();
    } else if (m.t === 'missing') this.missing = { ...this.missing, [m.channel]: m.name };
    else if (m.t === 'renewed') this.onRenewed();
    else if (m.t === 'out') this.onOut(m.why, m.names);
    else if (m.t === 'no_device') this.onNoDevice(m.channel, m.users);
    else if (m.t === 'new_devices') this.fresh = [...this.fresh.filter((d) => !m.devices.some((x) => x.key === d.key)), ...m.devices].slice(-10);
    else if (m.t === 'over') this.#over(m.why, m.message);
    else {
      const asked = this.#asked.get(m.n);
      this.#asked.delete(m.n);
      if (m.no !== undefined) asked?.no(new Error(m.no));
      else asked?.ok(m.ok);
    }
  }

  #changed(): void {
    for (const wake of [...this.#waits]) wake();
  }

  /** Waits until `when` holds, looked at again with every change; null after `ms`. */
  #until<T>(when: () => T | null, ms: number): Promise<T | null> {
    return new Promise((ok, no) => {
      const look = () => {
        let now: T | null = null;
        let failed: unknown;
        try {
          now = when();
        } catch (e) {
          failed = e;
        }
        if (now === null && failed === undefined) return;
        this.#waits.delete(look);
        clearTimeout(timer);
        if (failed === undefined) ok(now);
        else no(failed as Error);
      };
      const timer = setTimeout(() => {
        this.#waits.delete(look);
        ok(null);
      }, ms);
      this.#waits.add(look);
      look();
    });
  }

  /** The person was told of a new device of theirs. */
  saw(key: string): void {
    this.fresh = this.fresh.filter((d) => d.key !== key);
  }

  status(channel: string): Held['status'] | null {
    return this.held[channel]?.status ?? null;
  }

  /** Whether what is written there can be read by this device: it is in it, or about to be. */
  reads(channel: string): boolean {
    const is = this.status(channel)?.is;
    return is !== undefined && is !== 'closed';
  }

  /** The server lists it again, or it was forgotten. */
  found(channel: string): void {
    if (!(channel in this.missing)) return;
    const { [channel]: _, ...rest } = this.missing;
    this.missing = rest;
  }

  lost(channel: string, name: string): void {
    this.missing = { ...this.missing, [channel]: name };
  }

  /** The next change of `channel` that could make something possible that was not. */
  #next(channel: string, ms: number): Promise<unknown> {
    const before = this.held[channel];
    const turn = this.#turn;
    return this.#until(() => (this.held[channel] !== before || this.#turn !== turn ? true : null), ms);
  }

  /**
   * A text as it goes out. Waits while the channel has no key to write with yet; an error, in words,
   * where there will be none.
   */
  async seal(channel: string, what: What, id: string, meta: string | undefined, text: string, ms: number): Promise<Sealed> {
    const end = Date.now() + ms;
    for (;;) {
      const before = this.held[channel];
      const r = await this.ask<{ sealed?: { meta: string; content: string }; not?: 'wait' | 'closed' | 'invalid' | 'no_key' }>({ f: 'seal', channel, what, id, meta: meta ?? null, text });
      if (r.sealed) {
        const { ep, g } = JSON.parse(r.sealed.meta) as { ep: number; g: number };
        return { ...r.sealed, at: { generation: g, epoch: ep } };
      }
      if (r.not === 'no_key') throw new Error(t('encrypted.noEdit'));
      if (r.not === 'invalid') throw new Error(t('chat.message.notSent'));
      if (r.not === 'closed') throw new Error(t('encrypted.notNow'));
      const left = end - Date.now();
      if (left <= 0) throw new Error(t('encrypted.noKeyCame'));
      // Changed while it was asked: at once again.
      if (this.held[channel] === before) await this.#next(channel, left);
    }
  }

  /** Resolves once the channel can be written in at a later epoch than `at`. Never, if that does not come. */
  moved(channel: string, at: At, ms: number): Promise<boolean> {
    return this.#until(() => {
      const held = this.held[channel];
      if (!held || held.status.is === 'closed' || held.status.is === 'broken' || held.status.is === 'unproven') throw new Error(t('encrypted.notNow'));
      return held.status.is === 'open' && held.at && compareAt(held.at, at) > 0 ? true : null;
    }, ms).then((came) => came === true);
  }

  /**
   * Opens what came, each by itself. What is of an epoch still to come is waited for, `patience` ms
   * at most and all together: the change that leads there may be on its way.
   */
  async open(messages: Came[], patience = 0): Promise<Opened[]> {
    if (!messages.length) return [];
    const end = Date.now() + patience;
    const all = messages.map((): Opened => ({ is: 'later' }));
    for (let first = true; ; first = false) {
      const before = this.held[messages[0].channel];
      const todo = messages.map((m, i) => ({ m, i })).filter(({ i }) => all[i].is === 'later');
      // By the time it is tried again more than its epoch may have come: it is new no more.
      const asked = todo.map(({ m }) => (first ? m : { ...m, new: false }));
      const opened = await this.ask<Opened[]>({ f: 'open_messages', messages: asked }).catch(() => []);
      todo.forEach(({ i }, k) => (all[i] = opened[k] ?? all[i]));
      const left = end - Date.now();
      if (left <= 0 || !this.#open || !all.some((o) => o.is === 'later')) return all;
      if (this.held[messages[0].channel] === before) await this.#next(messages[0].channel, left);
    }
  }
}
