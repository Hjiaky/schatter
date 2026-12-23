// Who sees a channel, as one choice instead of a list: what the channel's `view` list comes to
// where the server knows guest mode (feature `guests`), and the list a choice stands for.

/** `default`: the server's own list for all channels, where it has one. `custom`: named people and groups. */
export type Visible = 'default' | 'all' | 'regular' | 'mod' | 'custom';

/** The choices that are one entry of a list. */
const SUBJECT = { all: 'r:member', regular: 'r:regular', mod: 'r:mod' } as const;

/**
 * What a channel's list comes to. `own`: its own, `fallback`: the server's for all channels.
 * Without either, everyone sees it, or with guest mode on, members and up.
 */
export function visibleOf(own: string[] | undefined, fallback: string[] | undefined, guestMode: boolean): Visible {
  if (!own?.length) return fallback?.length ? 'default' : guestMode ? 'regular' : 'all';
  // Whoever else is named beside everyone is named for nothing.
  if (own.includes(SUBJECT.all)) return 'all';
  if (own.length > 1) return 'custom';
  return own[0] === SUBJECT.regular ? 'regular' : own[0] === SUBJECT.mod ? 'mod' : 'custom';
}

/** The list that makes a channel visible like that; `null` takes the list away. */
export function subjectsFor(choice: Visible, chosen: string[]): string[] | null {
  if (choice === 'default') return null;
  if (choice === 'custom') return chosen.length ? chosen : null;
  return [SUBJECT[choice]];
}
