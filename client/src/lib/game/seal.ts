// Signing what a game sends and checking what arrives, as the native host
// does (`native/crates/game/src/seal.rs`), so that both play at one table.
//
// A game hands over bytes; the host numbers them per sender and signs
// `schatter-game-v1` with the player's identity, never a string the game
// chose. On the wire a sealed message is one version byte, the number (8
// bytes, little-endian), the signature (64 bytes) and then the game's bytes.
// Who sent it is not in it: the relay says that, and the signature has to
// match.

import { verifyBytes } from '../verify.ts';
import { gamePayload } from '../protocol.ts';
import { ENDS } from './runtime.ts';

const VERSION = 1;
const HEAD = 1 + 8 + 64;
/** The largest sealed message. */
export const MAX_SEALED = HEAD + ENDS.MESSAGE;

/** What one table is: the payload names all of it, so a message cannot be
 * replayed at another table, server or game. */
export interface Context {
  server: string;
  table: string;
  /** Hex SHA-256 of the module's bytes. */
  module: string;
}

export function hex(bytes: Uint8Array): string {
  return Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
}

export function unhex(text: string): Uint8Array | null {
  if (text.length % 2 !== 0 || !/^[0-9a-f]*$/.test(text)) return null;
  const out = new Uint8Array(text.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(text.slice(2 * i, 2 * i + 2), 16);
  return out;
}

export async function sha256(bytes: Uint8Array): Promise<string> {
  return hex(new Uint8Array(await crypto.subtle.digest('SHA-256', bytes as BufferSource)));
}

async function payload(context: Context, n: bigint, data: Uint8Array): Promise<string> {
  return gamePayload(context.server, context.table, context.module, n, await sha256(data));
}

/**
 * Seals `data` as message `n`, signed by `sign`, which signs a text with
 * the player's identity and gives the signature as 128 hex digits.
 */
export async function seal(context: Context, sign: (text: string) => string, n: number, data: Uint8Array): Promise<Uint8Array> {
  const sig = unhex(sign(await payload(context, BigInt(n), data)));
  if (!sig || sig.length !== 64) throw new Error('a signature that is not one');
  const out = new Uint8Array(HEAD + data.length);
  out[0] = VERSION;
  new DataView(out.buffer).setBigUint64(1, BigInt(n), true);
  out.set(sig, 9);
  out.set(data, HEAD);
  return out;
}

/** Why an arriving message was not given to the game, in the native host's words. */
export type Refused =
  | { why: 'malformed' | 'not-seated' | 'bad-signature' | 'repeat' }
  | { why: 'gap'; expected: bigint; got: bigint };

export function refusedText(r: Refused): string {
  switch (r.why) {
    case 'malformed':
      return 'a game message that does not read';
    case 'not-seated':
      return 'a game message from someone without a seat';
    case 'bad-signature':
      return 'a game message not signed by its sender';
    case 'repeat':
      return 'a game message that came twice';
    case 'gap':
      return `game messages were lost (${r.expected} expected, ${r.got} came)`;
  }
}

/** Checks arriving messages: the seat of the sender, the signature, and
 * that each sender's numbers go 1, 2, 3, … without a gap or a repeat. */
export class Checker {
  private next = new Map<string, bigint>();
  private context: Context;
  private seats: string[];

  /** `seats` are identity keys (hex), in seat order. */
  constructor(context: Context, seats: string[]) {
    this.context = context;
    this.seats = seats;
  }

  /** The seat and the game's bytes of a message the relay says came from `from`. */
  async open(from: string, sealed: Uint8Array): Promise<{ seat: number; data: Uint8Array } | Refused> {
    if (sealed.length < HEAD || sealed.length > MAX_SEALED || sealed[0] !== VERSION) return { why: 'malformed' };
    const seat = this.seats.indexOf(from);
    if (seat < 0) return { why: 'not-seated' };
    const n = new DataView(sealed.buffer, sealed.byteOffset, sealed.byteLength).getBigUint64(1, true);
    const sig = sealed.subarray(9, HEAD);
    const data = sealed.slice(HEAD);
    const text = new TextEncoder().encode(await payload(this.context, n, data));
    const key = unhex(from);
    // By the rule the native host checks with (`verify_strict`): one that only one of them takes would split the table.
    const good = key !== null && key.length === 32 && verifyBytes(sig, text, key);
    if (!good) return { why: 'bad-signature' };
    const expected = this.next.get(from) ?? 1n;
    if (n < expected) return { why: 'repeat' };
    if (n > expected) return { why: 'gap', expected, got: n };
    this.next.set(from, expected + 1n);
    return { seat, data };
  }
}
