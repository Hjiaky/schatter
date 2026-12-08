// What a bot shows beyond text: the panel in a message's signed `meta.ui`.
// docs/design/bots-proposal.md, section 12 ("The core and the clients").
//
// A server and the member who wrote the message are both outside what this client trusts, so
// `readPanel` holds the panel to every limit of the document and never throws, whatever it is
// given. A panel that breaks any limit, or has a known kind in a wrong form, is none at all (the
// text alone stands); a block of a kind not known here is left out and the rest drawn; a panel
// with nothing left is none. Nothing in it is ever parsed as markup or as a link: drawing it is
// the component's business, and it draws text.

export type PanelState = 'idle' | 'busy' | 'done' | 'failed';

export type PanelBlock =
  | { k: 'fields'; rows: [label: string, value: string][] }
  | { k: 'status'; state: PanelState; text: string }
  | { k: 'buttons'; items: { id: string; label: string; tone?: 'danger' }[] }
  | { k: 'choice'; id: string; label: string; options: { id: string; label: string }[] };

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
    const seen = { buttons: 0, choice: 0 };
    for (const raw of ui.blocks) {
      const block = readBlock(raw, ids);
      if (!block) continue;
      if ((block.k === 'buttons' || block.k === 'choice') && ++seen[block.k] > PANEL_LIMITS.perKind) return null;
      blocks.push(block);
    }
    return blocks.length > 0 ? { blocks } : null;
  } catch {
    // Broken, or JSON.parse refusing something: either way there is no panel.
    return null;
  }
}
