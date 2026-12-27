// The window's keys, as the native client has them (native/README.md), kept apart from the DOM so
// that Node can check them (scripts/keys.check.mjs). What each one does is App.runKey.
//
// The desktop app has native's keys. A browser keeps some of them for itself: Ctrl+Tab,
// Ctrl+PageDown and Ctrl+Shift+W never reach a page, Firefox keeps Ctrl+Shift+P for a private
// window, and Ctrl+Shift+J and Ctrl+Shift+K open the developer consoles. In a browser Alt+Shift
// with the same key stands in for those, where nothing else has it; Alt+Shift+Tab is the
// system's, so the next channel has no key there. The rest (downloads, bookmark, search, find
// next) a page may take, and these do.

export type KeyAction =
  | 'voice'
  | 'nextVoice'
  | 'mute'
  | 'deafen'
  | 'gate'
  | 'eph'
  | 'share'
  | 'watch'
  | 'nextChannel'
  | 'nextServer'
  | 'settings'
  | 'game'
  | 'invite'
  | 'joinGame'
  | 'gameSound';

// In a browser every key is Alt+Shift and a letter, so that no key of the browser's own (Ctrl+J
// downloads, Ctrl+D a bookmark, Ctrl+G finds the next, …) is taken from it; where native's Shift
// tells two actions apart, the second has a letter of its own there (N for the next voice
// channel, A to accept a game's invitation). Only Ctrl+, is the same: no browser keeps it.
/** Each action's key in the desktop app, and in a browser (null: none). In native's order. */
export const KEYS: readonly { action: KeyAction; desktop: string; browser: string | null }[] = [
  { action: 'voice', desktop: 'Ctrl+J', browser: 'Alt+Shift+J' },
  { action: 'nextVoice', desktop: 'Ctrl+Shift+J', browser: 'Alt+Shift+N' },
  { action: 'mute', desktop: 'Ctrl+M', browser: 'Alt+Shift+M' },
  { action: 'deafen', desktop: 'Ctrl+D', browser: 'Alt+Shift+D' },
  { action: 'gate', desktop: 'Ctrl+G', browser: 'Alt+Shift+G' },
  { action: 'eph', desktop: 'Ctrl+E', browser: 'Alt+Shift+E' },
  { action: 'share', desktop: 'Ctrl+Shift+S', browser: 'Alt+Shift+S' },
  { action: 'watch', desktop: 'Ctrl+Shift+W', browser: 'Alt+Shift+W' },
  { action: 'nextChannel', desktop: 'Ctrl+Tab', browser: null },
  { action: 'game', desktop: 'Ctrl+Shift+P', browser: 'Alt+Shift+P' },
  { action: 'invite', desktop: 'Ctrl+Shift+O', browser: 'Alt+Shift+O' },
  { action: 'joinGame', desktop: 'Ctrl+Shift+G', browser: 'Alt+Shift+A' },
  { action: 'gameSound', desktop: 'Ctrl+Shift+K', browser: 'Alt+Shift+K' },
  { action: 'nextServer', desktop: 'Ctrl+PageDown', browser: 'Alt+Shift+PageDown' },
  { action: 'settings', desktop: 'Ctrl+,', browser: 'Ctrl+,' },
];

/** Held down, these go on stepping; every other one does its work once per press. */
export const REPEATS: ReadonlySet<KeyAction> = new Set(['nextChannel', 'nextServer']);

/** What of a KeyboardEvent the keys are told apart by. */
export interface Press {
  key: string;
  code: string;
  ctrlKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
  metaKey: boolean;
}

/**
 * The key pressed, as the keys above name it. A letter is the one the key types, so that a
 * layout's letters count where they are; where it types a letter of another script, or Alt
 * makes it type something else (on a Mac), the one at its place on a US keyboard.
 */
function named(e: Press): string {
  if (/^[a-z]$/i.test(e.key)) return e.key.toUpperCase();
  const other = /^\p{L}$/u.test(e.key) || e.altKey;
  return other && /^Key[A-Z]$/.test(e.code) ? e.code.slice(3) : e.key;
}

function matches(binding: string, e: Press): boolean {
  // "Ctrl+," ends in its key; a key is never empty.
  const at = binding.lastIndexOf('+', binding.length - 2);
  const mods = binding.slice(0, at + 1);
  const key = binding.slice(at + 1);
  // Ctrl and Alt together is AltGr on Windows, which types; Super is the system's.
  return (
    e.ctrlKey === mods.includes('Ctrl+') &&
    e.altKey === mods.includes('Alt+') &&
    e.shiftKey === mods.includes('Shift+') &&
    !e.metaKey &&
    named(e) === key
  );
}

/** Keys that change what stands in a text field, or where in it one writes, besides those that type a character. */
const EDITS = new Set(['Dead', 'Process', 'Enter', 'Backspace', 'Delete', 'ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'Home', 'End']);
/** Fields of a form that are not written in. */
const NOT_WRITTEN = new Set(['button', 'checkbox', 'color', 'file', 'image', 'radio', 'range', 'reset', 'submit']);

/**
 * Whether a key is for the text field it was pressed in. The key to talk is then no key to talk:
 * a backtick in a message would open the microphone. One that writes nothing (F8, Ctrl on its
 * own) talks there as everywhere.
 */
export function isWriting(e: Pick<Press, 'key'>, target: EventTarget | null): boolean {
  const at = target as Partial<HTMLInputElement> | null;
  const field =
    at?.tagName === 'TEXTAREA' || (at?.tagName === 'INPUT' && !NOT_WRITTEN.has(at.type ?? '')) || at?.isContentEditable === true;
  return field && ([...e.key].length === 1 || EDITS.has(e.key));
}

/**
 * Whether a key, by its place, is one that is used in writing: heard while another program is in
 * front, it sends while one writes there, which the settings say. F8, Ctrl or Caps Lock are not;
 * Shift is, for its capitals, and AltGr.
 */
export function writes(code: string): boolean {
  return (
    /^(Key[A-Z]|Digit\d|Numpad.*|Arrow.*|Bracket.*|Intl.*|Shift.*)$/.test(code) ||
    ['Backquote', 'Minus', 'Equal', 'Backslash', 'Semicolon', 'Quote', 'Comma', 'Period', 'Slash', 'Space', 'Enter', 'Tab', 'Backspace', 'Delete', 'Home', 'End', 'AltRight'].includes(code)
  );
}

/** What the key at a place types on the layout in use, or null where the browser cannot say. */
export async function keyTypes(code: string): Promise<string | null> {
  const board = (navigator as unknown as { keyboard?: { getLayoutMap?(): Promise<Map<string, string>> } }).keyboard;
  return (await board?.getLayoutMap?.().catch(() => null))?.get(code) ?? null;
}

/** The action of a key in the desktop app (`desktop`) or in a browser, if it has one. */
export function keyAction(e: Press, desktop: boolean): KeyAction | null {
  for (const k of KEYS) {
    const binding = desktop ? k.desktop : k.browser;
    if (binding && matches(binding, e)) return k.action;
  }
  return null;
}

/**
 * Whether the key a desktop says it uses is the one asked for: `same`, surely `other`, or not to be
 * told (`unsure`). `asked`: every name that one goes by, as the settings say it, as it types and as the
 * desktop was asked for it (xkbcommon's: `space`, `dead_circumflex`). What a desktop says is meant for
 * reading ("F8", "Press F8") and may be in any language. The native client has the same (`took`).
 */
export function tookKey(asked: (string | null | undefined)[], used: string): 'same' | 'other' | 'unsure' {
  const plain = (x: string) => x.trim().toLowerCase().replaceAll('_', ' ');
  const words = plain(used);
  const names = asked.map((x) => plain(x ?? '')).filter(Boolean);
  if (names.some((name) => words === name || words.endsWith(` ${name}`))) return 'same';
  // One sign, or a key with a number: those are called the same everywhere.
  return [...words].length === 1 || /(^|[^a-z0-9])f\d{1,2}([^a-z0-9]|$)/.test(words) ? 'other' : 'unsure';
}
