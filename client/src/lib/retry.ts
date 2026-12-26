// How a server connection tries again after an attempt failed. Kept apart from the connection
// (server.svelte.ts) so that `scripts/retry.check.mjs` can run it without a browser.

/** Attempts in a row that do not reach the server before it says so, and from then on only tries now and then. */
export const RETRY_LIMIT = 8;
/** The wait before the first attempt again; it doubles after each one. */
export const RETRY_FIRST_MS = 1000;
/** The longest wait between two attempts. */
export const RETRY_MOST_MS = 30_000;
/** The wait between two attempts once it has given up on coming back soon. */
export const RETRY_SLOW_MS = 5 * 60_000;
/** How long one attempt may take to be let in: a host that never answers ends it here. */
export const CONNECT_TIMEOUT_MS = 15_000;

/**
 * What to do after `failures` attempts in a row did not reach the server (1 after the first):
 * wait `delay` milliseconds and try again, or say that it cannot be reached (`null`) and go on
 * with `slowRetry`. The wait doubles from a second up to half a minute, a quarter more or less at random, so
 * that the clients of a server that went down do not all come back at the same moment.
 */
export function nextRetry(failures: number, random: () => number = Math.random): number | null {
  if (!Number.isFinite(failures) || failures >= RETRY_LIMIT) return null;
  const step = Math.max(0, Math.floor(failures) - 1);
  const base = Math.min(RETRY_MOST_MS, RETRY_FIRST_MS * 2 ** Math.min(step, 16));
  return aboutThat(base, random);
}

/**
 * The wait after a server was given up on: an update or a restart of it takes longer than the
 * quick attempts do, and whoever has the app in the tray would hear nothing until they looked.
 */
export function slowRetry(random: () => number = Math.random): number {
  return aboutThat(RETRY_SLOW_MS, random);
}

/** `base`, a quarter more or less. */
function aboutThat(base: number, random: () => number): number {
  const drawn = random();
  const r = Number.isFinite(drawn) ? Math.min(1, Math.max(0, drawn)) : 0.5;
  return Math.round(base * (0.75 + r * 0.5));
}
