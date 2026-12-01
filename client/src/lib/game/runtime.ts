// One game module in its box, with the browser's own engine: the imports a
// game gets and nothing else, held to the ends the native host holds it to
// (`native/crates/game/src/runtime.rs`). Whatever the module returns or asks
// for is checked before it is used; a module that breaks a rule or traps is
// dead from then on, and says why. A browser has no fuel: the deadline on a
// call is kept by whoever runs this in a worker (`session.svelte.ts`).

import { readShapes, type Shape } from './shapes.ts';

/** The version of the interface between a game and its host. */
export const ABI = 1;

export const ENDS = {
  /** A module larger than this is not compiled. */
  MODULE: 2 * 1024 * 1024,
  /** Memory, all of it: 256 pages. */
  MEMORY: 16 * 1024 * 1024,
  SHAPES: 10_000,
  /** Bytes of shapes read in one frame. */
  SHAPE_BYTES: 1024 * 1024,
  MESSAGE: 4096,
  MESSAGES_BURST: 10,
  MESSAGES_PER_SECOND: 10,
  LOG: 256,
  LOGS_BURST: 5,
  LOGS_PER_SECOND: 5,
  FINISH: 256,
  RANDOM: 256,
  SOUNDS_BURST: 16,
  SOUNDS_PER_SECOND: 60,
  /** The view a game declares, either way. */
  VIEW: 4096,
} as const;

/** Rates that tests set other than the window does. */
export interface Rates {
  messagesBurst: number;
  messagesPerSecond: number;
  logsBurst: number;
  logsPerSecond: number;
  soundsBurst: number;
  soundsPerSecond: number;
}

export const RATES: Rates = {
  messagesBurst: ENDS.MESSAGES_BURST,
  messagesPerSecond: ENDS.MESSAGES_PER_SECOND,
  logsBurst: ENDS.LOGS_BURST,
  logsPerSecond: ENDS.LOGS_PER_SECOND,
  soundsBurst: ENDS.SOUNDS_BURST,
  soundsPerSecond: ENDS.SOUNDS_PER_SECOND,
};

/** Bits of what `game_frame` answers. */
export const FRAME_AGAIN = 1;
export const FRAME_YOUR_TURN = 2;
/** The game simulated less than its clock asked: it may be called again at once. */
export const FRAME_BEHIND = 4;

/** Input as the host hands it to a game. */
export const INPUT = { MOVE: 1, DOWN: 2, UP: 3, KEY: 4, /** A key let go of. */ KEY_UP: 5, WHEEL: 6, /** The window's language, said once: `key` is its place in `LANGUAGES`. */ LANGUAGE: 7 } as const;
/** The languages a game may be told of, by number. One that is not here is not said. */
export const LANGUAGES = ['en', 'de'] as const;
export const KEY = { ENTER: 13, ESCAPE: 27, SPACE: 32, LEFT: 37, UP: 38, RIGHT: 39, DOWN: 40 } as const;

/** The sounds a game may name (`native/crates/game/src/sound.rs`). */
export const SOUND_KINDS = ['ball', 'cushion', 'pocket', 'cue'] as const;
export type SoundKind = (typeof SOUND_KINDS)[number];

export interface Sound {
  kind: SoundKind;
  /** 1 to 1000. */
  volume: number;
}

/** What came out of one call. */
export interface Output {
  /** The new frame, when the call drew one. */
  shapes?: Shape[];
  messages: Uint8Array[];
  logs: string[];
  sounds: Sound[];
  finished?: string;
  /** What `game_frame` answered. */
  flags: number;
}

const IMPORTS = ['draw', 'send', 'log', 'finish', 'random', 'sound'];
const EXPORTS = ['game_abi', 'game_view', 'game_start', 'game_inbox', 'game_message', 'game_input', 'game_frame'];

/** A token bucket on wall time: only the host's limits use it, never the game's state. */
class Bucket {
  private tokens: number;
  private burst: number;
  private rate: number;
  private at = Date.now();
  constructor(burst: number, rate: number) {
    this.burst = burst;
    this.rate = rate;
    this.tokens = burst;
  }
  take(): boolean {
    const now = Date.now();
    this.tokens = Math.min(this.burst, this.tokens + ((now - this.at) / 1000) * this.rate);
    this.at = now;
    if (this.tokens >= 1) {
      this.tokens -= 1;
      return true;
    }
    return false;
  }
}

/** The module broke a rule inside an import. */
class Fault extends Error {}

const lossy = new TextDecoder();

/** A line of text from a game, for showing: no control characters. */
function printable(bytes: Uint8Array): string {
  // eslint-disable-next-line no-control-regex
  return lossy.decode(bytes).replace(/[\u0000-\u001f\u007f-\u009f]/g, '');
}

/** Checks a module's imports and size, and compiles it. Throws a line to show. */
export async function compile(bytes: Uint8Array): Promise<WebAssembly.Module> {
  if (bytes.length > ENDS.MODULE) throw new Error('The game is too large.');
  let module: WebAssembly.Module;
  try {
    module = await WebAssembly.compile(bytes as BufferSource);
  } catch (e) {
    throw new Error(`The game cannot be run: ${(e as Error).message}.`);
  }
  for (const i of WebAssembly.Module.imports(module)) {
    if (i.module !== 'schatter' || i.kind !== 'function' || !IMPORTS.includes(i.name)) {
      const shown = `${i.module}.${i.name}`.slice(0, 64);
      throw new Error(`The game cannot be run: it asks for ${printable(new TextEncoder().encode(shown))} which no game gets.`);
    }
  }
  const exports = WebAssembly.Module.exports(module);
  const has = (name: string, kind: string) => exports.some((e) => e.name === name && e.kind === kind);
  if (!has('memory', 'memory')) throw new Error('This is not a Schatter game: it has no memory.');
  for (const name of EXPORTS) {
    if (!has(name, 'function')) throw new Error(`This is not a Schatter game: it has no ${name}.`);
  }
  return module;
}

interface Exports {
  memory: WebAssembly.Memory;
  game_abi: () => number;
  game_view: () => number;
  game_start: (seats: number, me: number) => void;
  game_inbox: () => number;
  game_message: (seat: number, len: number) => void;
  game_input: (kind: number, x: number, y: number, key: number) => void;
  game_frame: (now: bigint) => number;
}

/** A running game. */
export class GameInstance {
  dead: string | null = null;
  view: [number, number] = [1, 1];
  private exports!: Exports;
  private drawing = false;
  private shapes: Shape[] = [];
  private shapeBytes = 0;
  private drew = false;
  private outbox: Uint8Array[] = [];
  private logs: string[] = [];
  private sounds: Sound[] = [];
  private finished: string | undefined;
  private fault: string | null = null;
  private sends: Bucket;
  private logRate: Bucket;
  private soundRate: Bucket;

  private constructor(rates: Rates) {
    this.sends = new Bucket(rates.messagesBurst, rates.messagesPerSecond);
    this.logRate = new Bucket(rates.logsBurst, rates.logsPerSecond);
    this.soundRate = new Bucket(rates.soundsBurst, rates.soundsPerSecond);
  }

  /**
   * Starts a compiled module: `seats` players, this client at seat `me`
   * (or watching, with `null`). Throws a line to show.
   */
  static async start(module: WebAssembly.Module, seats: number, me: number | null, rates = RATES): Promise<GameInstance> {
    const game = new GameInstance(rates);
    const instance = await WebAssembly.instantiate(module, { schatter: game.imports() });
    game.exports = instance.exports as unknown as Exports;
    const abi = game.raw(() => game.exports.game_abi());
    if (abi !== ABI) throw new Error(`The game needs another version of Schatter (interface ${abi}).`);
    const view = game.raw(() => game.exports.game_view()) | 0;
    const [w, h] = [view >> 16, view & 0xffff];
    if (w < 1 || w > ENDS.VIEW || h < 1 || h > ENDS.VIEW) throw new Error('The game asked for a view that cannot be drawn.');
    game.view = [w, h];
    const seatsN = Math.min(16, Math.max(0, seats | 0));
    game.call(() => game.exports.game_start(seatsN, me === null ? -1 : me));
    if (game.dead) throw new Error(game.dead);
    return game;
  }

  /** A call made before the game runs: its failure is the start's. */
  private raw(f: () => number): number {
    try {
      return f();
    } catch (e) {
      throw new Error(this.describe(e));
    }
  }

  private memory(): Uint8Array {
    return new Uint8Array(this.exports.memory.buffer);
  }

  /** `len` bytes at `ptr` of the game's memory, at most `max`. */
  private read(ptr: number, len: number, max: number): Uint8Array {
    if (ptr < 0 || len < 0) throw new Fault('it pointed outside its memory');
    if (len > max) throw new Fault(`it handed over ${len} bytes where ${max} is the most`);
    const mem = this.memory();
    if (ptr + len > mem.length) throw new Fault('it pointed outside its memory');
    return mem.slice(ptr, ptr + len);
  }

  private faulted(why: string): never {
    this.fault ??= why;
    throw new Fault(why);
  }

  private imports(): Record<string, (...args: number[]) => number | void> {
    const wrong = (what: string, e: unknown): never =>
      this.faulted(`${what}: ${e instanceof Fault ? e.message : 'it pointed outside its memory'}`);
    return {
      draw: (ptr, len) => {
        if (!this.drawing) return;
        let bytes: Uint8Array;
        try {
          bytes = this.read(ptr, len, ENDS.SHAPE_BYTES - this.shapeBytes);
        } catch (e) {
          return wrong('drew wrongly', e);
        }
        this.shapeBytes += bytes.length;
        this.drew = true;
        try {
          this.shapes.push(...readShapes(bytes, ENDS.SHAPES - this.shapes.length));
        } catch (e) {
          this.faulted(`drew wrongly: ${(e as Error).message}`);
        }
      },
      send: (ptr, len) => {
        let bytes: Uint8Array;
        try {
          bytes = this.read(ptr, len, ENDS.MESSAGE);
        } catch (e) {
          return wrong('sent wrongly', e);
        }
        if (bytes.length === 0 || !this.sends.take()) return 0;
        this.outbox.push(bytes);
        return 1;
      },
      log: (ptr, len) => {
        let bytes: Uint8Array;
        try {
          bytes = this.read(ptr, len, ENDS.LOG);
        } catch (e) {
          return wrong('logged wrongly', e);
        }
        if (this.logRate.take()) this.logs.push(printable(bytes));
      },
      finish: (ptr, len) => {
        let bytes: Uint8Array;
        try {
          bytes = this.read(ptr, len, ENDS.FINISH);
        } catch (e) {
          return wrong('ended wrongly', e);
        }
        // The first word is the one that counts.
        this.finished ??= printable(bytes);
      },
      random: (ptr, len) => {
        if (ptr < 0 || len < 0) this.faulted('asked for randomness wrongly');
        if (len > ENDS.RANDOM) this.faulted('asked for too much randomness');
        const mem = this.memory();
        if (ptr + len > mem.length) this.faulted('it pointed outside its memory');
        crypto.getRandomValues(mem.subarray(ptr, ptr + len));
      },
      sound: (kind, volume) => {
        // A kind there is not, or no volume, is nothing to hear; a later
        // host may have more kinds, so it is not a fault.
        const name = SOUND_KINDS[(kind | 0) - 1];
        const v = Math.min(1000, Math.max(0, volume | 0));
        if (name && v > 0 && this.soundRate.take()) this.sounds.push({ kind: name, volume: v });
      },
    };
  }

  private describe(e: unknown): string {
    if (this.fault) return `The game was stopped: it ${this.fault}.`;
    if (e instanceof RangeError && /stack/i.test(e.message)) return 'The game was stopped: it went too deep.';
    if (e instanceof WebAssembly.RuntimeError) return `The game was stopped: it failed (${e.message}).`;
    return 'The game was stopped: it failed.';
  }

  /** Runs one export and takes what the imports collected. */
  private call(f: () => number | void): Output {
    const out: Output = { messages: [], logs: [], sounds: [], flags: 0 };
    if (this.dead) return out;
    try {
      out.flags = (f() ?? 0) | 0;
    } catch (e) {
      this.dead = this.describe(e);
    }
    if (!this.dead && this.exports.memory.buffer.byteLength > ENDS.MEMORY) {
      this.dead = 'The game was stopped: it took too much memory.';
    }
    if (this.drawing && this.drew && !this.dead) out.shapes = this.shapes;
    this.drawing = false;
    this.drew = false;
    this.shapes = [];
    this.shapeBytes = 0;
    if (!this.dead) {
      out.messages = this.outbox;
      out.logs = this.logs;
      out.sounds = this.sounds;
      out.finished = this.finished;
    }
    this.outbox = [];
    this.logs = [];
    this.sounds = [];
    this.finished = undefined;
    return out;
  }

  /** Time passes: `now` is for animation only. */
  frame(now: number): Output {
    this.drawing = true;
    return this.call(() => this.exports.game_frame(BigInt(Math.trunc(now))));
  }

  input(kind: number, x: number, y: number, key: number): Output {
    return this.call(() => this.exports.game_input(kind | 0, x | 0, y | 0, key | 0));
  }

  /** A message from `seat`, already checked: signed, numbered, in the table's order. */
  message(seat: number, bytes: Uint8Array): Output {
    const out: Output = { messages: [], logs: [], sounds: [], flags: 0 };
    if (this.dead || bytes.length > ENDS.MESSAGE) return out;
    let at: number;
    try {
      at = this.exports.game_inbox() >>> 0;
    } catch (e) {
      this.dead = this.describe(e);
      return out;
    }
    const mem = this.memory();
    if (at + ENDS.MESSAGE > mem.length) {
      this.dead = 'The game was stopped: it named a place for messages outside its memory.';
      return out;
    }
    mem.set(bytes, at);
    return this.call(() => this.exports.game_message(seat | 0, bytes.length));
  }
}
