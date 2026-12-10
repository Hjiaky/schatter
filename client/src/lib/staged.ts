// Files attached in a composer and not sent yet, by server and channel. They wait in their channel
// while the person looks elsewhere, as drafts do, and their uploads go on. Nothing here touches the
// DOM, so Node can import it (`node scripts/staged.check.mjs`).

import type { MetaFile } from './protocol';

/** Channels, on all servers together, that files may wait in at a time. */
export const STAGED_CHANNELS = 20;

/** A file in a composer. It uploads as soon as it is added. */
export interface StagedFile {
  file: File;
  spoiler: boolean;
  sent: number;
  of: number;
  done?: MetaFile;
  error?: string;
  stop: AbortController;
}

const keyOf = (base: string, channel: string) => `${base}\n${channel}`;

/**
 * The lists by channel. The map is given so that the page can watch it (a `SvelteMap`). A list is
 * replaced, never changed in place; an empty one is not kept. Whatever leaves, other than by
 * being sent, has its upload stopped.
 */
export class Staged<T extends { stop: AbortController }> {
  private lists: Map<string, readonly T[]>;

  constructor(lists: Map<string, readonly T[]> = new Map()) {
    this.lists = lists;
  }

  of(base: string, channel: string): readonly T[] {
    return this.lists.get(keyOf(base, channel)) ?? [];
  }

  /** Whether files can be added there: it holds some already, or few channels do. */
  room(base: string, channel: string): boolean {
    return this.lists.has(keyOf(base, channel)) || this.lists.size < STAGED_CHANNELS;
  }

  /** False, and nothing kept, where there is no room. */
  add(base: string, channel: string, item: T): boolean {
    if (!this.room(base, channel)) return false;
    this.lists.set(keyOf(base, channel), [...this.of(base, channel), item]);
    return true;
  }

  remove(base: string, channel: string, item: T): void {
    const key = keyOf(base, channel);
    const list = this.of(base, channel);
    if (!list.includes(item)) return;
    item.stop.abort();
    const rest = list.filter((x) => x !== item);
    if (rest.length) this.lists.set(key, rest);
    else this.lists.delete(key);
  }

  /** Everything of one channel goes: sent, or given up. */
  clear(base: string, channel: string): void {
    for (const item of this.of(base, channel)) item.stop.abort();
    this.lists.delete(keyOf(base, channel));
  }

  /** The server is gone: what waited for it is let go of. */
  forget(base: string): void {
    for (const [key, list] of [...this.lists]) {
      if (key.slice(0, key.indexOf('\n')) !== base) continue;
      for (const item of list) item.stop.abort();
      this.lists.delete(key);
    }
  }
}
