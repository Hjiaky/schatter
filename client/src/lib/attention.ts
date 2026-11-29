// When the window asks for attention: the taskbar icon blinks in the desktop app, the tab's title
// in a browser. Pure, so that `scripts/attention.check.mjs` can hold it to its rules.

/**
 * What may make it blink. `join`, `leave` and `stream` are about the voice channel we are in;
 * `dm` is a direct message to us, `poke` a poke.
 */
export type AttentionTrigger = 'join' | 'dm' | 'poke' | 'stream' | 'leave';
export const ATTENTION_TRIGGERS: readonly AttentionTrigger[] = ['join', 'dm', 'poke', 'stream', 'leave'];

export type AttentionPrefs = Record<AttentionTrigger, boolean>;

/** Someone coming into the call, a direct message and a poke blink; the rest only if asked for. */
export const ATTENTION_DEFAULTS: Readonly<AttentionPrefs> = { join: true, dm: true, poke: true, stream: false, leave: false };

/** The choices as stored, whatever was stored: a switch that is not a boolean is its default. */
export function attentionPrefs(stored: unknown): AttentionPrefs {
  const given = typeof stored === 'object' && stored !== null && !Array.isArray(stored) ? (stored as Record<string, unknown>) : {};
  const prefs = { ...ATTENTION_DEFAULTS };
  for (const k of ATTENTION_TRIGGERS) {
    const v = Object.hasOwn(given, k) ? given[k] : undefined;
    if (typeof v === 'boolean') prefs[k] = v;
  }
  return prefs;
}

/**
 * Whether this event makes the window blink: only while it is not in front, only for a trigger
 * that is switched on, and never for what is muted (a conversation set to notify about nothing).
 */
export function shouldBlink(trigger: AttentionTrigger, prefs: AttentionPrefs, focused: boolean, muted = false): boolean {
  if (focused || muted) return false;
  return Object.hasOwn(prefs, trigger) && prefs[trigger] === true;
}

/** How long the tab's title stays in each of its two looks while it blinks, in milliseconds. */
export const BLINK_MS = 1000;

/** The tab's title: how many mentions wait, and in the other half of a blink, what it says instead. */
export function tabTitle(mentions: number, blinking: boolean, alert: string): string {
  if (blinking) return `● ${alert}`;
  return mentions > 0 ? `(${mentions}) Schatter` : 'Schatter';
}
