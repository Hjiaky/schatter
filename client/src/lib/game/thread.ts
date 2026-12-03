// The game's thread, as the native host has it (`native/crates/game/src/
// table.rs`): it runs in a worker, holds the module and one instance per
// seat this client plays (two at one window, one at a table, none for
// someone who watches: then one that watches), checks what arrives before a
// game sees it, and gives the page the newest picture and a few events. It
// never holds an identity: what a game sends is signed by the page, which
// is asked to with `seal`.
//
// Everything is done in one order, one thing at a time: what arrives, input
// and frames. Checking a signature waits for the browser's SHA-256, and the
// table's order must not change while it does.

import { Checker, type Context, refusedText, sha256 } from './seal.ts';
import { FRAME_AGAIN, FRAME_BEHIND, FRAME_YOUR_TURN, GameInstance, INPUT, RATES, compile, type Output, type Rates, type Sound } from './runtime.ts';
import type { Shape } from './shapes.ts';

/** The thread's own pace, while the page does not ask for frames: one per 16 ms. */
const FRAME_MS = 16;
/** How early a tick may come and still frame. The worker ticks every 16 ms,
 * but its clock says 15 now and then; a tick turned away then left a gap of
 * 32 ms, and the table jumped twice as far in the next picture. */
const FRAME_EARLY_MS = 4;
/** Frames the page asks for are at least this far apart: 240 a second at most. */
const PAGE_FRAME_MS = 4;
/** The page asks for a frame each time the screen is drawn; while it did
 * within this long, the thread does not tick on its own. A page that is not
 * shown stops asking, and the table goes on at the thread's pace. */
const PAGE_QUIET_MS = 100;
/** Calls of a game's frame in one tick, at most, while it says it is behind. */
const CATCH_UP = 8;
/** Seats at a table, at most. */
export const MAX_SEATS = 16;
/** How often the thread says it is there when there is nothing else to say. */
export const ALIVE_MS = 250;
/**
 * Inputs and messages from the table waiting for the thread at once, as the native host keeps
 * them (`table.rs`: `QUEUE`); what comes past it is dropped (fix-10: R14-3). A message dropped
 * leaves a gap in its sender's numbers, which stops the game, as it does there.
 */
export const QUEUE = 256;

export type ToThread =
  | {
      t: 'start';
      wasm: Uint8Array;
      server: string;
      table: string;
      /** Identity keys (hex), in seat order. */
      seats: string[];
      /** The seats this client plays; none for someone who watches. */
      locals: number[];
      rates?: Rates;
    }
  | { t: 'input'; kind: number; x: number; y: number; key: number }
  /** The screen is about to be drawn: `now` is the page's clock for it, in milliseconds. */
  | { t: 'frame'; now: number }
  | { t: 'arrived'; from: string; sealed: Uint8Array };

export type FromThread =
  | { t: 'picture'; view: [number, number]; shapes: Shape[]; seat: number | null; yourTurn: boolean }
  /** Sign `data` as message `n` of `seat` and send it to the table. */
  | { t: 'seal'; seat: number; n: number; data: Uint8Array }
  | { t: 'log'; seat: number | null; text: string }
  | { t: 'finished'; text: string }
  | { t: 'stopped'; why: string }
  | { t: 'refused'; why: string }
  | { t: 'sound'; sound: Sound }
  | { t: 'alive' };

interface Seat {
  seat: number | null;
  game: GameInstance;
  sent: number;
  flags: number;
  shapes: Shape[] | null;
  dirty: boolean;
}

export class GameThread {
  private players: Seat[] = [];
  private checker: Checker | null = null;
  private started = 0;
  private shown = 0;
  private finished = false;
  private stopped = false;
  private lastFrame = -Infinity;
  /** The games' clock: milliseconds, and parts of one. */
  private clock = 0;
  /** The page's clock at the frame it last asked for, and this thread's then. */
  private lastPage: number | null = null;
  private pageAt = -Infinity;
  private lastShown: Shape[] | null = null;
  private work: Promise<void> = Promise.resolve();
  /** Inputs and messages handed to `handle` and not taken yet. */
  private waiting = 0;
  private post: (m: FromThread) => void;
  private now: () => number;

  constructor(post: (m: FromThread) => void, now: () => number = () => Date.now()) {
    this.post = post;
    this.now = now;
  }

  get over(): boolean {
    return this.stopped;
  }

  /** Inputs and messages waiting to be taken; never more than `QUEUE`. */
  get queued(): number {
    return this.waiting;
  }

  /** Takes a command; it is done after everything before it. Past `QUEUE` waiting, input and what arrives are dropped. */
  handle(m: ToThread): Promise<void> {
    const counted = m.t === 'arrived' || m.t === 'input';
    if (counted) {
      if (this.waiting >= QUEUE) return this.work;
      this.waiting += 1;
    }
    this.work = this.work
      .then(() => {
        if (counted) this.waiting -= 1;
        return this.run(m);
      })
      .catch((e) => this.stop(`The game was stopped: ${(e as Error).message}`));
    return this.work;
  }

  /** Time passes: frames for the games that want one, at the thread's own pace. */
  tick(): Promise<void> {
    this.work = this.work.then(() => this.frame()).catch((e) => this.stop(`The game was stopped: ${(e as Error).message}`));
    return this.work;
  }

  /** Whether a frame is wanted soon. */
  get busy(): boolean {
    return this.players.some((p) => p.dirty || (p.flags & FRAME_AGAIN) !== 0);
  }

  private stop(why: string): void {
    if (this.stopped) return;
    this.stopped = true;
    this.post({ t: 'stopped', why });
  }

  private async run(m: ToThread): Promise<void> {
    if (this.stopped) return;
    switch (m.t) {
      case 'start':
        return this.start(m);
      case 'frame':
        return this.frame(Number.isFinite(m.now) ? m.now : undefined, true);
      case 'input': {
        if (m.kind === 0) return;
        if (m.kind === INPUT.LANGUAGE) {
          // Every seat at this window reads the same language.
          this.players.forEach((p, at) => {
            const out = p.game.input(m.kind, 0, 0, m.key);
            p.dirty = true;
            this.took(p, out, at === 0);
          });
          break;
        }
        // At one window, input goes to the seat whose turn it is;
        // otherwise to the one shown.
        let to = this.players.findIndex((p) => (p.flags & FRAME_YOUR_TURN) !== 0);
        if (to < 0) to = this.shown;
        const p = this.players[to];
        if (!p) return;
        const out = p.game.input(m.kind, m.x, m.y, m.key);
        p.dirty = true;
        this.took(p, out, to === 0);
        break;
      }
      case 'arrived': {
        if (!this.checker) return;
        const opened = await this.checker.open(m.from, m.sealed);
        if ('why' in opened) {
          if (opened.why === 'gap') {
            this.stop(`The game was stopped: ${refusedText(opened)}.`);
          } else {
            this.post({ t: 'refused', why: refusedText(opened) });
          }
          return;
        }
        this.players.forEach((p, at) => {
          const out = p.game.message(opened.seat, opened.data);
          p.dirty = true;
          this.took(p, out, at === 0);
        });
        break;
      }
    }
    this.checkDead();
  }

  private async start(m: Extract<ToThread, { t: 'start' }>): Promise<void> {
    const seats = m.seats.length;
    if (seats === 0 || seats > MAX_SEATS || m.locals.length > seats || this.players.length > 0) {
      this.stop('The game was not started: no seats.');
      return;
    }
    const context: Context = { server: m.server, table: m.table, module: await sha256(m.wasm) };
    this.checker = new Checker(context, m.seats);
    let module: WebAssembly.Module;
    try {
      module = await compile(m.wasm);
    } catch (e) {
      this.stop((e as Error).message);
      return;
    }
    const starts = m.locals.length === 0 ? [null] : m.locals;
    for (const seat of starts) {
      try {
        const game = await GameInstance.start(module, seats, seat, m.rates ?? RATES);
        this.players.push({ seat, game, sent: 0, flags: 0, shapes: null, dirty: true });
      } catch (e) {
        this.stop((e as Error).message);
        return;
      }
    }
    this.started = this.now();
  }

  private took(p: Seat, out: Output, heard: boolean): void {
    if (p.game.dead) p.flags = 0;
    if (out.shapes) p.shapes = out.shapes;
    for (const text of out.logs) this.post({ t: 'log', seat: p.seat, text });
    // At one window both seats' games compute the same table, and only
    // the first is heard: not the one shown, which changes as a shot ends.
    if (heard) for (const sound of out.sounds) this.post({ t: 'sound', sound });
    if (out.finished !== undefined && !this.finished) {
      this.finished = true;
      this.post({ t: 'finished', text: out.finished });
    }
    if (p.seat === null) return;
    for (const data of out.messages) {
      p.sent += 1;
      this.post({ t: 'seal', seat: p.seat, n: p.sent, data });
    }
  }

  /**
   * A frame for the games that want one. The page asks for one each time
   * the screen is drawn, and the games' clock then goes by the page's: every
   * picture is as far on as the screen is. Without the page the thread
   * keeps its own pace.
   */
  private async frame(page?: number, asked = false): Promise<void> {
    if (this.stopped || this.players.length === 0) return;
    const now = this.now();
    if (asked) {
      this.pageAt = now;
      if (now - this.lastFrame < PAGE_FRAME_MS) return;
    } else {
      if (now - this.pageAt < PAGE_QUIET_MS) return;
      if (now - this.lastFrame < FRAME_MS - FRAME_EARLY_MS) return;
    }
    // How long since the last frame: by the page's clock from one of its
    // frames to its next, by the thread's otherwise.
    let passed = Number.isFinite(this.lastFrame) ? now - this.lastFrame : 0;
    if (page !== undefined && this.lastPage !== null) passed = page - this.lastPage;
    this.lastPage = page ?? null;
    this.lastFrame = now;
    this.clock += Math.min(1000, Math.max(0, passed));
    const nowMs = Math.trunc(this.clock);
    this.players.forEach((p, at) => {
      if (p.dirty || (p.flags & FRAME_AGAIN) !== 0) {
        p.dirty = false;
        // A game that is behind its clock is called again at once, a few times.
        for (let call = 0; call < CATCH_UP; call++) {
          const out = p.game.frame(nowMs);
          p.flags = out.flags;
          this.took(p, out, at === 0);
          if ((out.flags & FRAME_BEHIND) === 0 || p.game.dead) break;
        }
      }
    });
    const turn = this.players.findIndex((p) => (p.flags & FRAME_YOUR_TURN) !== 0);
    if (turn >= 0) this.shown = turn;
    const p = this.players[this.shown];
    if (p?.shapes && p.shapes !== this.lastShown) {
      this.lastShown = p.shapes;
      this.post({
        t: 'picture',
        view: p.game.view,
        shapes: p.shapes,
        seat: p.seat,
        yourTurn: (p.flags & FRAME_YOUR_TURN) !== 0,
      });
    }
    this.checkDead();
  }

  private checkDead(): void {
    const dead = this.players.find((p) => p.game.dead)?.game.dead;
    if (dead) this.stop(dead);
  }
}
