// An invitation to a game: an ordinary signed message whose `meta` carries
// `{"game": …}`, as the native client posts and reads it (`native/src/
// play.rs`), so that a client without games shows its text, and one with
// games a way to join.

import { GAMES, type GameInfo, type Hashes } from './games.ts';

export interface Invitation {
  v: number;
  name: string;
  /** SHA-256 of the module, hex: the game and its version. */
  wasm: string;
  table: string;
  channel: string;
  seats: number;
}

/** A table's id, as the server takes it. */
export const validTableId = (id: string) => /^[A-Za-z0-9]{16,40}$/.test(id);

/** An invitation to `game` for `seats` players, as this client plays it, at `table`. */
export function invitationTo(game: GameInfo, seats: number, table: string, channel: string, wasm: string): Invitation {
  const n = Math.min(game.seats.max, Math.max(game.seats.min, Math.trunc(seats) || game.seats.min));
  return { v: 1, name: game.name, wasm, table, channel, seats: n };
}

/** The `meta` of the message that carries it. */
export const invitationMeta = (i: Invitation) =>
  JSON.stringify({ game: { v: i.v, name: i.name, wasm: i.wasm, table: i.table, channel: i.channel, seats: i.seats } });

/**
 * The invitation in a message's `meta`, if it carries one that reads. What
 * a message says is the author's, signed, but not to be trusted for that:
 * every field is held to what an invitation can be.
 */
export function readInvitation(meta: string | undefined): Invitation | null {
  if (!meta) return null;
  let game: unknown;
  try {
    game = (JSON.parse(meta) as { game?: unknown })?.game;
  } catch {
    return null;
  }
  if (!game || typeof game !== 'object') return null;
  const g = game as Record<string, unknown>;
  const { v, name, wasm, table, channel, seats } = g;
  const sound =
    v === 1 &&
    typeof name === 'string' &&
    name.length > 0 &&
    [...name].length <= 32 &&
    // eslint-disable-next-line no-control-regex
    !/[\u0000-\u001f\u007f-\u009f]/.test(name) &&
    typeof wasm === 'string' &&
    /^[0-9a-f]{64}$/.test(wasm) &&
    typeof table === 'string' &&
    validTableId(table) &&
    typeof channel === 'string' &&
    /^[A-Za-z0-9]{1,64}$/.test(channel) &&
    typeof seats === 'number' &&
    Number.isInteger(seats) &&
    seats >= 1 &&
    seats <= 16;
  return sound ? { v, name, wasm, table, channel, seats } : null;
}

/**
 * The invitation a message in `channel` carries. One for a table in another
 * channel is none: whoever takes it up would sit down somewhere other than
 * where it was offered, among people who can see that channel.
 */
export function invitationIn(meta: string | undefined, channel: string): Invitation | null {
  const invitation = readInvitation(meta);
  return invitation && invitation.channel === channel ? invitation : null;
}

/**
 * The game of this client the invitation is for, if it has it: the name, the
 * module's hash, and a number of players the game is played by.
 */
export function playable(i: Invitation, hashes: Hashes): GameInfo | null {
  const game = GAMES.find((g) => g.name === i.name);
  if (!game || hashes[game.id] !== i.wasm) return null;
  return i.seats >= game.seats.min && i.seats <= game.seats.max ? game : null;
}

/** A new table's id: 32 hex digits nobody else will pick. */
export function newTableId(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  return Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
}
