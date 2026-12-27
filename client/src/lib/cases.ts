// Cases and the picture behind a card, as a server says them (features `card`, `cases`,
// `cases_switch`, `case_craft`). A server's word is not taken as it comes: everything here reads what
// arrived strictly and gives back what such a thing can be, or nothing. What a tier is called
// and looks like is `skin.ts`; here a tier is its rank, a number.

import type { CaseItem, CaseState, Member, WornSkin } from './protocol';

/** The rarest tier; a tier is its rank, from 0, the commonest. */
export const MAX_TIER = 4;
/** The highest heat, in per mille. */
export const MAX_HEAT = 1000;
/**
 * Items of ours that are kept, whatever a server lists, says its limit is, or adds one at a
 * time. This is our own bound and no server's: a server holds a member to 640.
 */
export const MAX_ITEMS = 1024;
/** Items fused into one at most, whatever a server says: the seats there are round the crucible. */
export const MAX_TAKES = 20;
/** Unopened cases shown at most; a server holds a member to 200. */
export const MAX_CASES = 100_000;
const MAX_SEED = 0xffff_ffff;

const whole = (v: unknown, max: number): v is number => typeof v === 'number' && Number.isInteger(v) && v >= 0 && v <= max;
const isObject = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
/** An item's id: a few letters and digits, so that it can stand anywhere. */
const isItemId = (v: unknown): v is string => typeof v === 'string' && /^[0-9a-zA-Z]{1,64}$/.test(v);

/** The hash of an uploaded picture, as it goes into `/api/avatar/{hash}`; anything else is none. */
export function readCard(v: unknown): string | undefined {
  return typeof v === 'string' && /^[0-9a-f]{64}$/.test(v) ? v : undefined;
}

/** What someone wears, if it is what an item can be. */
export function readSkin(v: unknown): WornSkin | undefined {
  if (!isObject(v)) return undefined;
  const { tier, seed, heat } = v;
  if (!whole(tier, MAX_TIER) || !whole(seed, MAX_SEED) || !whole(heat, MAX_HEAT)) return undefined;
  return { tier, seed, heat };
}

/** An item out of a case, if it is one. */
export function readItem(v: unknown): CaseItem | undefined {
  if (!isObject(v) || !isItemId(v.id)) return undefined;
  const skin = readSkin(v);
  return skin ? { id: v.id, ...skin } : undefined;
}

/**
 * What we have of cases, whole, as a server says it in `ready`, or null if that cannot be: a shelf longer than
 * there is one, an entry that is no item, an item twice, wearing what is not on the shelf.
 * Nothing of a state that cannot be is used.
 */
export function readCases(v: unknown): CaseState | null {
  if (!isObject(v) || !Array.isArray(v.items) || v.items.length > MAX_ITEMS) return null;
  const items: CaseItem[] = [];
  const seen = new Set<string>();
  for (const entry of v.items) {
    const item = readItem(entry);
    if (!item || seen.has(item.id)) return null;
    seen.add(item.id);
    items.push(item);
  }
  if (!whole(v.n, MAX_CASES)) return null;
  const worn = v.worn ?? undefined;
  if (worn !== undefined && (typeof worn !== 'string' || !seen.has(worn))) return null;
  return {
    n: v.n,
    today: whole(v.today, MAX_CASES) ? v.today : 0,
    ms: whole(v.ms, 86_400_000) ? v.ms : 0,
    worn,
    items,
  };
}

/**
 * What we have after a `cases` frame, which says what changed and not what we hold: the counts
 * and what is worn as they are now, at most one item that is new (`add`) and the id of one that
 * is gone (`drop`). `held` is what we had; it is not touched. Null if the change cannot be, and
 * then nothing of it is used: an item that is none or that we hold already, one gone that we do
 * not hold, more than `MAX_ITEMS` after it, wearing what is not on the shelf then. A list of
 * items in such a frame is not read at all.
 */
export function applyCases(held: CaseState, frame: { cases?: unknown; add?: unknown; drop?: unknown }): CaseState | null {
  const v = frame.cases;
  if (!isObject(v) || !whole(v.n, MAX_CASES)) return null;
  let items = held.items;
  const drop = frame.drop ?? undefined;
  if (drop !== undefined) {
    if (typeof drop !== 'string') return null;
    items = items.filter((i) => i.id !== drop);
    if (items.length !== held.items.length - 1) return null;
  }
  const add = frame.add ?? undefined;
  if (add !== undefined) {
    const item = readItem(add);
    if (!item || items.length >= MAX_ITEMS || held.items.some((i) => i.id === item.id)) return null;
    items = [...items, item];
  }
  const worn = v.worn ?? undefined;
  if (worn !== undefined && (typeof worn !== 'string' || !items.some((i) => i.id === worn))) return null;
  return {
    n: v.n,
    today: whole(v.today, MAX_CASES) ? v.today : 0,
    ms: whole(v.ms, 86_400_000) ? v.ms : 0,
    worn,
    items,
  };
}

/** How many items are fused into one, as a server says it; 0 for what cannot be laid out in the crucible. */
export function readTakes(v: unknown): number {
  return whole(v, MAX_TAKES) && v >= 2 ? v : 0;
}

/** The items of tier `rank` that can be fused: all but the one on the card, oldest first, and none of the rarest tier, above which there is no other. */
export function fusable(held: CaseState, rank: number): CaseItem[] {
  return rank < MAX_TIER ? held.items.filter((i) => i.tier === rank && i.id !== held.worn) : [];
}

/** How many cases are new and where from, as a `cases` frame says it; nothing where it says nothing sound. */
export function readGain(gained: unknown, by: unknown, held: number): { n: number; by: 'time' | 'gift' } | null {
  if (!whole(gained, held) || gained === 0) return null;
  return by === 'time' || by === 'gift' ? { n: gained, by } : null;
}

/** A member as the server sent them, with only a card and a skin that can be. */
export function mendMember<M extends Member>(member: M): M {
  const card = readCard((member as { card?: unknown }).card);
  const skin = readSkin((member as { skin?: unknown }).skin);
  return { ...member, card, skin };
}

/** Whether the group named in `ready` is one: an id of the groups listed, else nobody earns. */
export function readCasesGroup(v: unknown, groups: readonly { id: string }[]): string | null {
  return typeof v === 'string' && groups.some((g) => g.id === v) ? v : null;
}

export const NO_CASES: CaseState = { n: 0, today: 0, ms: 0, items: [] };
