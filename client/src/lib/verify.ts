// Ed25519 as the Rust side checks it. Imports nothing of the app, so the game's worker can use it.
import { ed25519 } from '@noble/curves/ed25519.js';

const HEX_KEY = /^[0-9a-f]{64}$/;
const HEX_SIG = /^[0-9a-f]{128}$/;

/** Lower-case hex only, as `proto::verify` takes it; the caller has checked the form. */
function bytesOf(hex: string): Uint8Array {
  const out = new Uint8Array(hex.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  return out;
}

/**
 * Keys found to be in the group of prime order, so that each is multiplied out once. Held to a
 * number: a server can name as many keys as it likes.
 */
const cleanKeys = new Set<string>();
const CLEAN_KEYS_MAX = 4096;

/**
 * Whether `sig` is `pub`'s signature of `msg`, by the rule the Rust side uses (`proto::verify`,
 * dalek's `verify_strict`), so that what one client shows as signed the other does too:
 * canonical encodings of the key and of R (noble's `zip215: false`), s below the group order,
 * neither the key nor R of small order, and both in the group of prime order. With both there,
 * noble's cofactored equation holds exactly where dalek's cofactorless one does. A key with a part
 * of small order (none made from a seed has one) is refused here where dalek may take it; see
 * docs/review/fixes/10-web-protocol.md (R11-2).
 */
export function verifyBytes(sig: Uint8Array, msg: Uint8Array, pub: Uint8Array): boolean {
  try {
    if (sig.length !== 64 || pub.length !== 32) return false;
    if (!ed25519.verify(sig, msg, pub, { zip215: false })) return false;
    const R = ed25519.Point.fromBytes(sig.subarray(0, 32), false);
    if (R.isSmallOrder() || !R.isTorsionFree()) return false;
    let key = '';
    for (const b of pub) key += b.toString(16).padStart(2, '0');
    if (cleanKeys.has(key)) return true;
    const A = ed25519.Point.fromBytes(pub, false);
    if (A.isSmallOrder() || !A.isTorsionFree()) return false;
    if (cleanKeys.size >= CLEAN_KEYS_MAX) cleanKeys.clear();
    cleanKeys.add(key);
    return true;
  } catch {
    return false;
  }
}

/** `verifyBytes` over hex as the protocol writes it: lower case only, as `proto::verify` takes it. */
export function verify(pubHex: string, text: string, sigHex: string): boolean {
  if (typeof pubHex !== 'string' || typeof sigHex !== 'string' || typeof text !== 'string') return false;
  if (!HEX_KEY.test(pubHex) || !HEX_SIG.test(sigHex)) return false;
  return verifyBytes(bytesOf(sigHex), new TextEncoder().encode(text), bytesOf(pubHex));
}
