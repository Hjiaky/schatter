// What a bot shows beyond text: the panel in a message's signed `meta.ui`.
// docs/design/bots-proposal.md, section 12 ("The core and the clients").
//
// A server and the member who wrote the message are both outside what this client trusts, so
// `readPanel` holds the panel to every limit of the document and never throws, whatever it is
// given. A panel that breaks any limit, or has a known kind in a wrong form, is none at all (the
// text alone stands); a block of a kind not known here is left out and the rest drawn; a panel
// with nothing left is none. Nothing in it is ever parsed as markup or as a link: drawing it is
// the component's business, and it draws text.
//
// Section 14.1: a `progress` block (feature `progress`) says how far along something is, in whole
// seconds; with `since` the client counts on by its own clock (`progressAt`), never back, never past
// the end.

export type PanelState = 'idle' | 'busy' | 'done' | 'failed';

export type PanelBlock =
  | { k: 'fields'; rows: [label: string, value: string][] }
  | { k: 'status'; state: PanelState; text: string }
  | { k: 'buttons'; items: { id: string; label: string; tone?: 'danger' }[] }
  | { k: 'choice'; id: string; label: string; options: { id: string; label: string }[] }
  | PanelProgress;

/** How far along something is: `at` of `of` whole seconds; counting on from `since` (unix ms) if given. */
export interface PanelProgress {
  k: 'progress';
  at: number;
  of: number;
  since?: number;
}

export interface Panel {
  blocks: PanelBlock[];
}

export const PANEL_LIMITS = {
  blocks: 6,
  rows: 8,
  items: 5,
  options: 12,
  /** At most this many `buttons` blocks, and this many `choice` blocks. */
  perKind: 2,
  label: 40,
  value: 120,
  id: 32,
  /** Seconds a progress may run (`of`): a day. One progress a panel. */
  progress: 86_400,
  /** The latest time anyone may name (unix ms); `proto::MAX_TIME_MS`. */
  time: 8_640_000_000_000_000,
  /** Panels kept at the top of one channel. */
  kept: 3,
  /** Characters of `meta` that are looked at at all: far above what the limits allow. */
  meta: 65536,
} as const;

const STATES: readonly string[] = ['idle', 'busy', 'done', 'failed'];
const ID = /^[a-z0-9_-]{1,32}$/;
// A control character is `Cc`; "white space alone" is Rust's `char::is_whitespace`, which is this property.
const CONTROL = /\p{Cc}/u;
const BLANK = /^\p{White_Space}*$/u;

const plain = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null && !Array.isArray(x);

/** Whether every own key of `x` is one of `names`. */
const only = (x: Record<string, unknown>, names: readonly string[]) => Object.keys(x).every((k) => names.includes(k));

/** A text of 1 to `max` characters (Unicode scalar values), no control character, not white space alone. */
function text(x: unknown, max: number): x is string {
  // A UTF-16 unit is at most one character, so a longer string is over before it is counted.
  if (typeof x !== 'string' || x.length === 0 || x.length > max * 2) return false;
  let n = 0;
  for (const _ of x) if (++n > max) return false;
  return !CONTROL.test(x) && !BLANK.test(x);
}

class Broken extends Error {}

/** `ids` collects every id of the panel; one seen twice breaks it. */
function readBlock(b: unknown, ids: Set<string>): PanelBlock | null {
  if (!plain(b) || typeof b.k !== 'string') throw new Broken();
  const id = (x: unknown): string => {
    if (typeof x !== 'string' || !ID.test(x) || ids.has(x)) throw new Broken();
    ids.add(x);
    return x;
  };
  const words = (x: unknown, max: number): string => {
    if (!text(x, max)) throw new Broken();
    return x;
  };
  const list = (x: unknown, max: number, min = 1): unknown[] => {
    if (!Array.isArray(x) || x.length < min || x.length > max) throw new Broken();
    return x;
  };
  switch (b.k) {
    case 'fields': {
      if (!only(b, ['k', 'rows'])) throw new Broken();
      const rows = list(b.rows, PANEL_LIMITS.rows).map((r): [string, string] => {
        if (!Array.isArray(r) || r.length !== 2) throw new Broken();
        return [words(r[0], PANEL_LIMITS.label), words(r[1], PANEL_LIMITS.value)];
      });
      return { k: 'fields', rows };
    }
    case 'status': {
      if (!only(b, ['k', 'state', 'text']) || typeof b.state !== 'string' || !STATES.includes(b.state)) throw new Broken();
      return { k: 'status', state: b.state as PanelState, text: words(b.text, PANEL_LIMITS.value) };
    }
    case 'buttons': {
      if (!only(b, ['k', 'items'])) throw new Broken();
      const items = list(b.items, PANEL_LIMITS.items).map((i) => {
        if (!plain(i) || !only(i, ['id', 'label', 'tone'])) throw new Broken();
        if (i.tone !== undefined && i.tone !== 'danger') throw new Broken();
        const item: { id: string; label: string; tone?: 'danger' } = { id: id(i.id), label: words(i.label, PANEL_LIMITS.label) };
        if (i.tone === 'danger') item.tone = 'danger';
        return item;
      });
      return { k: 'buttons', items };
    }
    case 'choice': {
      if (!only(b, ['k', 'id', 'label', 'options'])) throw new Broken();
      const own = id(b.id);
      const label = words(b.label, PANEL_LIMITS.label);
      const options = list(b.options, PANEL_LIMITS.options, 2).map((o) => {
        if (!plain(o) || !only(o, ['id', 'label'])) throw new Broken();
        return { id: id(o.id), label: words(o.label, PANEL_LIMITS.label) };
      });
      return { k: 'choice', id: own, label, options };
    }
    case 'progress': {
      if (!only(b, ['k', 'at', 'of', 'since'])) throw new Broken();
      const whole = (x: unknown, max: number): x is number => typeof x === 'number' && Number.isSafeInteger(x) && x >= 0 && x <= max;
      if (!whole(b.of, PANEL_LIMITS.progress) || b.of < 1 || !whole(b.at, b.of)) throw new Broken();
      const p: PanelProgress = { k: 'progress', at: b.at, of: b.of };
      if (b.since !== undefined) {
        if (!whole(b.since, PANEL_LIMITS.time)) throw new Broken();
        p.since = b.since;
      }
      return p;
    }
    default:
      // A kind this client does not know: left out. (Its other fields are not looked at.)
      return null;
  }
}

/**
 * The panel a message's `meta` (the JSON string, as signed) carries, or null: no `ui`, a `ui`
 * that breaks a limit, or one with nothing in it that is known here. Never throws.
 */
export function readPanel(meta: string | null | undefined): Panel | null {
  try {
    if (typeof meta !== 'string' || meta.length > PANEL_LIMITS.meta) return null;
    const m: unknown = JSON.parse(meta);
    if (!plain(m) || !Object.hasOwn(m, 'ui')) return null;
    const ui = m.ui;
    if (!plain(ui) || !only(ui, ['v', 'blocks']) || ui.v !== 1) return null;
    if (!Array.isArray(ui.blocks) || ui.blocks.length < 1 || ui.blocks.length > PANEL_LIMITS.blocks) return null;
    const ids = new Set<string>();
    const blocks: PanelBlock[] = [];
    const seen = { buttons: 0, choice: 0, progress: 0 };
    for (const raw of ui.blocks) {
      const block = readBlock(raw, ids);
      if (!block) continue;
      if ((block.k === 'buttons' || block.k === 'choice') && ++seen[block.k] > PANEL_LIMITS.perKind) return null;
      if (block.k === 'progress' && ++seen.progress > 1) return null;
      blocks.push(block);
    }
    return blocks.length > 0 ? { blocks } : null;
  } catch {
    // Broken, or JSON.parse refusing something: either way there is no panel.
    return null;
  }
}

/**
 * Where a progress stands at `now` (unix ms), in whole seconds: `at` without `since`; with it, `at`
 * and the whole seconds since `since`, never less than `at` (a `since` still to come, or a clock
 * behind, holds it there) and never more than `of`. Every number here is a safe integer, and so is
 * their difference: nothing overflows or turns negative.
 */
export function progressAt(p: PanelProgress, now: number): number {
  if (p.since === undefined || !Number.isFinite(now)) return p.at;
  const gone = Math.floor((now - p.since) / 1000);
  return gone > 0 ? Math.min(p.of, p.at + gone) : p.at;
}

/** How far ahead a `since` may lie and still be waited for by a clock: a minute of clocks that disagree. */
export const PROGRESS_AHEAD_MS = 60_000;

/**
 * Whether a progress still moves at `now`, and so wants a clock: counting, short of its end, and
 * counting from no later than a minute ahead. One that starts further ahead stands until something
 * else draws it again; no timer waits for a date a server made up.
 */
export function progressMoving(p: PanelProgress, now: number): boolean {
  return p.since !== undefined && p.since - now <= PROGRESS_AHEAD_MS && progressAt(p, now) < p.of;
}

/** Seconds as a clock reads them: `m:ss`, or `h:mm:ss` when `longest` (the end) is an hour or more. */
export function clockOf(seconds: number, longest: number): string {
  const s = Math.max(0, Math.floor(seconds));
  const two = (n: number) => String(n).padStart(2, '0');
  if (longest >= 3600) return `${Math.floor(s / 3600)}:${two(Math.floor(s / 60) % 60)}:${two(s % 60)}`;
  return `${Math.floor(s / 60)}:${two(s % 60)}`;
}
