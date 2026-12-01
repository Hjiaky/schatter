// Where what a server says of a card meets what draws it. A server names a tier by its rank, a
// seed as 32 bits and a heat in per mille (`cases.ts`); a picture is drawn from a tier's name, a
// seed in letters and a heat from 0 to 1 (`skin.ts`). This is the one place that turns the
// first into the second, and it takes nothing on trust: what is no item gives no picture, and
// whoever asked shows the picture of the person's key. Nothing here throws.

import { ODDS, TIERS, skinOf, type Item, type Tier } from './skin.ts';

const whole = (v: unknown, max: number): v is number => typeof v === 'number' && Number.isInteger(v) && v >= 0 && v <= max;

/**
 * The picture of `{tier, seed, heat}` as a server says them, or nothing where they are not
 * that. The seed is written as the dice of the prototype wrote it: in hexadecimal, without
 * leading zeros. Every client has to write it the same way, or an item looks different there.
 */
export function lookOf(v: unknown): Item | undefined {
  if (typeof v !== 'object' || v === null || Array.isArray(v)) return undefined;
  const { tier, seed, heat } = v as Record<string, unknown>;
  if (!whole(tier, TIERS.length - 1) || !whole(seed, 0xffff_ffff) || !whole(heat, 1000)) return undefined;
  return { tier: TIERS[tier], seed: seed.toString(16), heat: heat / 1000 };
}

/** What stands behind the top of the card of `id`: what they wear if that is an item, else the picture of their key. */
export function cardLook(id: string, worn: unknown): Item {
  return lookOf(worn) ?? { tier: 'grey', seed: id, heat: 0.5 };
}

/** What is said of a picture beside it: its tier, the id of its finish, its pattern number, and how many of a hundred cases hold its tier. */
export function factsOf(look: Item): { tier: Tier; finish: string; pattern: number; odds: number } {
  const skin = skinOf(look.seed, look.tier, look.heat);
  return { tier: look.tier, finish: skin.finish, pattern: skin.seed, odds: ODDS[look.tier] };
}

/** The widest a card picture is made here, in pixels: three times the band of a card. */
export const CARD_WIDE = 900;
/** A card picture is at least this many times as wide as high, and at most that many. */
export const CARD_SHAPE = [2, 4] as const;

/**
 * Which part of a picture `w` by `h` becomes the picture behind a card, and how large: cut
 * about its middle only as far as the shape asks (too high: to 2:1; too wide: to 4:1), then
 * made smaller until it fits `maxW` by `maxH` and `wide`. Null where no such picture can be
 * made of it (one that is a pixel high, or sizes that are no sizes).
 */
export function cardCut(
  w: number,
  h: number,
  maxW: number,
  maxH: number,
  wide = CARD_WIDE,
): { sx: number; sy: number; sw: number; sh: number; dw: number; dh: number } | null {
  if (![w, h, maxW, maxH, wide].every((n) => Number.isFinite(n) && n >= 1)) return null;
  const [least, most] = CARD_SHAPE;
  const sw = Math.floor(Math.min(w, h * most));
  const sh = Math.floor(Math.min(h, sw / least));
  if (sw < 1 || sh < 1) return null;
  const scale = Math.min(1, wide / sw, maxW / sw, maxH / sh);
  const dw = Math.floor(sw * scale);
  // The height follows the width, and is held inside the shape whatever the rounding did.
  const dh = Math.min(Math.floor(dw / least), Math.max(Math.ceil(dw / most), Math.round(sh * scale)), Math.floor(maxH));
  if (dw < 1 || dh < 1 || dw > maxW || dw < dh * least || dw > dh * most) return null;
  return { sx: Math.floor((w - sw) / 2), sy: Math.floor((h - sh) / 2), sw, sh, dw, dh };
}

/** Whether a picture that is sent as it is (a GIF) has the size and shape of a card picture. */
export function fitsCard(w: number, h: number, maxW: number, maxH: number): boolean {
  return w >= 1 && h >= 1 && w <= maxW && h <= maxH && w >= h * CARD_SHAPE[0] && w <= h * CARD_SHAPE[1];
}
