// The list of notifications behind the bell: what was said to us or done to what we wrote, on
// every server. It is the client's own: it is made of frames every client gets anyway (messages
// that mention us, direct messages, pokes, reactions in channels we may view) and kept in this
// browser. Nothing here touches the DOM or the app, so Node can import it
// (`node scripts/inbox.check.mjs`).

/** `mention`: a message that names us. `dm`: a direct message. `reaction`: to a message of ours. */
export type InboxKind = 'mention' | 'dm' | 'poke' | 'reaction';

export interface InboxEntry {
  /** What makes two entries the same one; see `entryKey`. */
  key: string;
  kind: InboxKind;
  /** The server's address, as the app keeps it. */
  base: string;
  /** Empty for a poke. */
  channel: string;
  /** The message it is about; empty for a poke. */
  msg: string;
  /** Who did it. */
  from: string;
  /** A reaction's emoji; empty otherwise. */
  emoji: string;
  /** A few words: what the message says, or the poke's line, or the message reacted to. */
  text: string;
  /** When it reached us, in milliseconds. */
  at: number;
  read: boolean;
}

/** Entries kept; an older one gives way to a newer. */
export const INBOX_MAX = 100;
/** Characters of `text`. */
export const SNIPPET_MAX = 140;

const KINDS: readonly InboxKind[] = ['mention', 'dm', 'poke', 'reaction'];
const ID = /^[\w-]{1,128}$/;
const USER = /^[0-9a-f]{64}$/;
const BASE = /^https?:\/\/[^\s]{1,250}$/;

/**
 * One entry per message for what is said to us; one per person, message and emoji for a
 * reaction, so that the same reaction given again is not two.
 */
export function entryKey(e: Pick<InboxEntry, 'kind' | 'base' | 'channel' | 'msg' | 'from' | 'emoji'>): string {
  if (e.kind === 'reaction') return `r ${e.base} ${e.msg} ${e.from} ${e.emoji}`;
  if (e.kind === 'poke') return `p ${e.base} ${e.msg}`;
  return `m ${e.base} ${e.msg}`;
}

/** At most `max` characters of one line, cut between characters, with an ellipsis where it was cut. */
export function snippet(text: string, max = SNIPPET_MAX): string {
  const line = text.replace(/\s+/g, ' ').trim();
  const chars = [...line];
  return chars.length <= max ? line : `${chars.slice(0, max - 1).join('')}…`;
}

/**
 * The list with `entry` added at the top, newest first. The same entry again takes the place of
 * the earlier one. What is beyond `max` goes from the server that has the most entries, its
 * oldest first, so that one server cannot push every other server's entries off the list
 * (fix-10: R16-9). What a server sent is not trusted to have the shape an entry needs: an entry
 * without it is not added.
 */
export function addEntry(list: InboxEntry[], entry: Omit<InboxEntry, 'key'>, now = Date.now(), max = INBOX_MAX): InboxEntry[] {
  const e = checkEntry(entry, now);
  if (!e) return list;
  const next = [e, ...list.filter((x) => x.key !== e.key)];
  const count = new Map<string, number>();
  for (const x of next) count.set(x.base, (count.get(x.base) ?? 0) + 1);
  while (next.length > Math.max(0, max)) {
    const most = Math.max(...count.values());
    let at = next.length - 1;
    while (at > 0 && count.get(next[at].base) !== most) at--;
    const [gone] = next.splice(at, 1);
    count.set(gone.base, most - 1);
  }
  return next;
}

/** The list without the entries `drop` picks; the same list if there were none. */
export function removeWhere(list: InboxEntry[], drop: (e: InboxEntry) => boolean): InboxEntry[] {
  return list.some(drop) ? list.filter((e) => !drop(e)) : list;
}

/** The list with the entries `pick` picks marked read; the same list if nothing changed. */
export function markReadWhere(list: InboxEntry[], pick: (e: InboxEntry) => boolean): InboxEntry[] {
  return list.some((e) => !e.read && pick(e)) ? list.map((e) => (!e.read && pick(e) ? { ...e, read: true } : e)) : list;
}

export const markAllRead = (list: InboxEntry[]): InboxEntry[] => markReadWhere(list, () => true);

export const unreadCount = (list: readonly InboxEntry[]): number => list.reduce((n, e) => n + (e.read ? 0 : 1), 0);

/** A reaction taken back: the entry for it goes, read or not; it no longer says what is so. */
export function reactionTakenBack(list: InboxEntry[], base: string, msg: string, from: string, emoji: string): InboxEntry[] {
  const key = entryKey({ kind: 'reaction', base, channel: '', msg, from, emoji });
  return removeWhere(list, (e) => e.key === key);
}

/** The entry, if it has the shape of one, with its words cut to size and its key. */
export function checkEntry(x: unknown, now = Date.now()): InboxEntry | null {
  if (!x || typeof x !== 'object') return null;
  const r = x as Record<string, unknown>;
  const str = (v: unknown, max: number): v is string => typeof v === 'string' && v.length <= max;
  if (!KINDS.includes(r.kind as InboxKind)) return null;
  const kind = r.kind as InboxKind;
  if (!str(r.base, 256) || !BASE.test(r.base)) return null;
  if (!str(r.from, 64) || !USER.test(r.from)) return null;
  if (!str(r.msg, 128) || !ID.test(r.msg)) return null;
  if (kind === 'poke' ? r.channel !== '' : !str(r.channel, 128) || !ID.test(r.channel)) return null;
  if (kind === 'reaction' ? !str(r.emoji, 64) || !r.emoji : r.emoji !== '') return null;
  if (!str(r.text, 100_000)) return null;
  if (typeof r.at !== 'number' || !Number.isFinite(r.at) || r.at < 0 || r.at > now + 60_000) return null;
  if (typeof r.read !== 'boolean') return null;
  const entry = {
    kind,
    base: r.base as string,
    channel: r.channel as string,
    msg: r.msg as string,
    from: r.from as string,
    emoji: r.emoji as string,
    text: snippet(r.text),
    at: r.at,
    read: r.read,
  };
  return { ...entry, key: entryKey(entry) };
}

/**
 * What browser storage held, as a list: anything of the wrong shape is left out, as is anything
 * from the future, and no more than `max` entries are taken. Storage is written by this app, but
 * also by older and newer versions of it, and by whoever can reach it.
 */
export function parseInbox(raw: unknown, now = Date.now(), max = INBOX_MAX): InboxEntry[] {
  if (!Array.isArray(raw)) return [];
  const out: InboxEntry[] = [];
  const seen = new Set<string>();
  for (const x of raw.slice(0, max * 2)) {
    if (out.length >= max) break;
    const e = checkEntry(x, now);
    if (!e || seen.has(e.key)) continue;
    seen.add(e.key);
    out.push(e);
  }
  return out.sort((a, b) => b.at - a.at);
}
