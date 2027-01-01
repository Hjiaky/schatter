import { addEntry, markAllRead, markReadWhere, parseInbox, reactionTakenBack, removeWhere, unreadCount, type InboxEntry } from './inbox';
import { isEncrypted } from './mls/exit';
import { loadJson, saveJson } from './util';

const KEY = 'schatter.inbox';

/**
 * The notifications behind the bell, of every server, newest first. Kept in this browser for the
 * identity they were meant for; another identity starts with none.
 */
export class Inbox {
  entries = $state<InboxEntry[]>([]);
  private user: string;

  constructor(user: string) {
    this.user = user;
    const stored = loadJson<{ user?: unknown; entries?: unknown } | null>(KEY, null);
    if (stored && typeof stored === 'object' && stored.user === user) this.entries = parseInbox(stored.entries);
  }

  get unread(): number {
    return unreadCount(this.entries);
  }

  /** Another identity: what was meant for the one before is not shown to it. */
  setUser(user: string): void {
    if (user === this.user) return;
    this.user = user;
    this.set([]);
  }

  add(entry: Omit<InboxEntry, 'key'>): void {
    this.set(addEntry(this.entries, entry));
  }

  /** A reaction was taken back before it was looked at, or after: it no longer is. */
  takeBack(base: string, msg: string, from: string, emoji: string): void {
    this.set(reactionTakenBack(this.entries, base, msg, from, emoji));
  }

  /** What was said to us in a channel is read once the channel is; reactions are looked at one by one. */
  channelRead(base: string, channel: string): void {
    this.set(markReadWhere(this.entries, (e) => e.base === base && e.channel === channel && (e.kind === 'mention' || e.kind === 'dm')));
  }

  markRead(key: string): void {
    this.set(markReadWhere(this.entries, (e) => e.key === key));
  }

  markAllRead(): void {
    this.set(markAllRead(this.entries));
  }

  /** The message is gone, and with it what there was to say about it. */
  gone(base: string, msg: string): void {
    this.set(removeWhere(this.entries, (e) => e.base === base && e.msg === msg && e.kind !== 'poke'));
  }

  forgetServer(base: string): void {
    this.set(removeWhere(this.entries, (e) => e.base === base));
  }

  clear(): void {
    this.set([]);
  }

  private set(next: InboxEntry[]): void {
    if (next === this.entries) return;
    this.entries = next;
    // What was written in an encrypted channel is in this storage only sealed: here it would lie open.
    const kept = $state.snapshot(next).map((e) => (isEncrypted(e.channel) ? { ...e, text: '' } : e));
    saveJson(KEY, { user: this.user, entries: kept });
  }
}
