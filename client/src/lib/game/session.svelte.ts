// A game being played in this window: the worker it runs in, and what the
// panel draws from. The worker never gets an identity: what a game sends is
// signed here and handed to the table (a loopback for two at one window, the
// server's relay at a table); what arrives goes to the worker, which checks
// it before the game sees it.
//
// A browser has no fuel: the worker says it is there every 250 ms, and one
// that has not been heard from for 3 seconds (a call that never comes back)
// is ended, and the game with it.

import { sign, type Identity } from '../identity';
import { i18n, t } from '../i18n.svelte';
import { GameSounds } from './sound';
import { seal, sha256, type Context } from './seal';
import type { FromThread, ToThread } from './thread';
import type { Shape } from './shapes';
import { INPUT, LANGUAGES, type Sound } from './runtime';
import type { GameId } from './games';
import poolUrl from './pool.wasm?url';
import schrottdriftUrl from './schrottdrift.wasm?url';

/** How long the worker may stay silent before it is ended. */
const DEADLINE_MS = 3000;

export interface Picture {
  view: [number, number];
  shapes: Shape[];
  seat: number | null;
  yourTurn: boolean;
}

/** Where a game is played. */
export type Where =
  | { k: 'hot-seat'; game: GameId; players: number }
  | {
      k: 'table';
      game: GameId;
      /** The server's base address, the table's id. */
      base: string;
      table: string;
      /** This client's seat; null for someone who watches. */
      seat: number | null;
      /** Identity keys, in seat order. */
      seats: string[];
    };

export interface Module {
  bytes: Uint8Array;
  hash: string;
}

const URLS: Record<GameId, string> = { pool: poolUrl, schrottdrift: schrottdriftUrl };
const modules = new Map<GameId, Promise<Module>>();

/** The module of a game this client ships, and its SHA-256 (which invitations name). */
export function loadModule(id: GameId): Promise<Module> {
  let module = modules.get(id);
  if (!module) {
    module = (async () => {
      const response = await fetch(URLS[id]);
      if (!response.ok) throw new Error(`the game could not be loaded (${response.status})`);
      const bytes = new Uint8Array(await response.arrayBuffer());
      return { bytes, hash: await sha256(bytes) };
    })();
    modules.set(id, module);
    module.catch(() => modules.delete(id));
  }
  return module;
}

export class GameSession {
  where: Where;
  picture = $state.raw<Picture | null>(null);
  /** The line under the panel once the game is over: how it ended, or why it stopped. */
  status = $state<string | null>(null);
  over = $state(false);
  /** The table after the last shot, as the game said it (for tests: "settled N hash"). */
  settled = $state<string | null>(null);
  /** Whether its sounds are heard. */
  sound = $state(true);

  private worker: Worker;
  private identities: Identity[];
  private context: Context;
  private send: (seat: number, sealed: Uint8Array) => boolean;
  private sealing: Promise<void> = Promise.resolve();
  private heard = Date.now();
  /** Whether the game said how it ended. */
  private finished = false;
  private watchdog: ReturnType<typeof setInterval>;
  private sounds: GameSounds;
  private trace: (line: string) => void;

  /**
   * Starts a game. `identities[seat]` signs for each seat this client
   * plays; `send` hands what a seat sealed to the table.
   */
  constructor(opts: {
    where: Where;
    wasm: Uint8Array;
    server: string;
    table: string;
    module: string;
    seats: string[];
    locals: number[];
    identities: Identity[];
    send: (self: GameSession, seat: number, sealed: Uint8Array) => boolean;
    trace?: (line: string) => void;
    /** The speakers its sounds play on; empty for the system's default. */
    sink?: string;
  }) {
    this.where = opts.where;
    this.identities = opts.identities;
    this.context = { server: opts.server, table: opts.table, module: opts.module };
    this.send = (seat, sealed) => opts.send(this, seat, sealed);
    this.trace = opts.trace ?? (() => {});
    this.sounds = new GameSounds(opts.sink);
    this.worker = new Worker(new URL('./worker.ts', import.meta.url), { type: 'module', name: 'game' });
    this.worker.onmessage = (e: MessageEvent<FromThread>) => this.heardFrom(e.data);
    this.worker.onerror = () => this.end(t('games.ended.failed'));
    this.post({
      t: 'start',
      wasm: opts.wasm,
      server: opts.server,
      table: opts.table,
      seats: opts.seats,
      locals: opts.locals,
    });
    // A game that has words of its own says them in the window's language, if it has it.
    const language = (LANGUAGES as readonly string[]).indexOf(i18n.locale);
    if (language >= 0) this.input(INPUT.LANGUAGE, 0, 0, language);
    this.watchdog = setInterval(() => {
      if (!this.over && Date.now() - this.heard > DEADLINE_MS) {
        this.worker.terminate();
        this.end(t('games.ended.stuck'));
      }
    }, 500);
  }

  private post(m: ToThread): void {
    if (!this.over) this.worker.postMessage(m);
  }

  private heardFrom(m: FromThread): void {
    this.heard = Date.now();
    switch (m.t) {
      case 'picture':
        this.picture = { view: m.view, shapes: m.shapes, seat: m.seat, yourTurn: m.yourTurn };
        break;
      case 'seal': {
        const identity = this.identities[m.seat];
        if (!identity) break;
        // Signed in the order the game sent: the table numbers them so.
        this.sealing = this.sealing.then(async () => {
          const sealed = await seal(this.context, (text) => sign(identity, text), m.n, m.data);
          if (!this.over && !this.send(m.seat, sealed)) this.end(t('games.ended.lost'));
        });
        break;
      }
      case 'log':
        if (m.text.startsWith('settled ')) this.settled = m.text;
        this.trace(`game log seat=${m.seat ?? -1} ${m.text}`);
        break;
      case 'finished':
        this.status = m.text;
        this.over = true;
        this.finished = true;
        this.trace(`game finished ${m.text}`);
        break;
      case 'stopped':
        this.end(m.why);
        break;
      case 'refused':
        this.trace(`game refused ${m.why}`);
        break;
      case 'sound':
        this.play(m.sound);
        break;
      case 'alive':
        break;
    }
  }

  private play(sound: Sound): void {
    this.trace(`game sound ${sound.kind} ${sound.volume}${this.sound ? '' : ' off'}`);
    if (this.sound) this.sounds.play(sound);
  }

  /** What arrived at the table, from `from` (the relay's word). */
  arrived(from: string, sealed: Uint8Array): void {
    this.post({ t: 'arrived', from, sealed });
  }

  /** Input in the game's units. */
  input(kind: number, x: number, y: number, key: number): void {
    this.post({ t: 'input', kind, x, y, key });
  }

  /** The screen is about to be drawn, at `now` of the page's clock: the game's next picture is for then. */
  frame(now: number): void {
    this.post({ t: 'frame', now });
  }

  /** The game ended from outside, or stopped: what was drawn last stays. */
  end(why: string): void {
    if (this.status === null || !this.over) {
      this.status = why;
      this.trace(`game ended ${why}`);
    }
    this.over = true;
  }

  /** Ends the game for a reason that outranks what was said before, unless the game had finished. */
  endBecause(why: string): void {
    if (this.finished || this.status === why) return;
    this.status = why;
    this.over = true;
    this.trace(`game ended ${why}`);
  }

  close(): void {
    clearInterval(this.watchdog);
    this.over = true;
    this.worker.terminate();
    this.sounds.close();
  }
}
