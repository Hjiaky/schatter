// Self-check for src/lib/keys.ts: `node scripts/keys.check.mjs`.
import assert from 'node:assert/strict';
import { KEYS, REPEATS, isWriting, keyAction, keyTypes, tookKey, writes } from '../src/lib/keys.ts';

/** A key press as a browser reports it: `mods` like "ctrl+shift", `key` what it types. */
const press = (mods, key, code = /^[a-z]$/i.test(key) ? `Key${key.toUpperCase()}` : key) => ({
  key,
  code,
  ctrlKey: mods.includes('ctrl'),
  shiftKey: mods.includes('shift'),
  altKey: mods.includes('alt'),
  metaKey: mods.includes('meta'),
});
const desktop = (mods, key, code) => keyAction(press(mods, key, code), true);
const browser = (mods, key, code) => keyAction(press(mods, key, code), false);

// The desktop app has native's keys (native/src/ui.rs, Client::key).
assert.equal(desktop('ctrl', 'j'), 'voice');
assert.equal(desktop('ctrl+shift', 'J'), 'nextVoice');
assert.equal(desktop('ctrl', 'm'), 'mute');
assert.equal(desktop('ctrl', 'd'), 'deafen');
assert.equal(desktop('ctrl', 'g'), 'gate');
assert.equal(desktop('ctrl', 'e'), 'eph');
assert.equal(desktop('ctrl+shift', 'S'), 'share');
assert.equal(desktop('ctrl+shift', 'W'), 'watch');
assert.equal(desktop('ctrl', 'Tab'), 'nextChannel');
assert.equal(desktop('ctrl', 'PageDown'), 'nextServer');
assert.equal(desktop('ctrl', ',', 'Comma'), 'settings');
assert.equal(desktop('ctrl+shift', 'P'), 'game');
assert.equal(desktop('ctrl+shift', 'O'), 'invite');
assert.equal(desktop('ctrl+shift', 'G'), 'joinGame');
assert.equal(desktop('ctrl+shift', 'K'), 'gameSound');
// The stand-ins of a browser are not the desktop app's.
assert.equal(desktop('alt+shift', 'J'), null);
assert.equal(desktop('alt+shift', 'PageDown'), null);

// In a browser no key of the browser's own is taken: every Ctrl key but Ctrl+, is left to it,
// and Alt+Shift stands in.
for (const [mods, key] of [
  ['ctrl', 'Tab'],
  ['ctrl', 'PageDown'],
  ['ctrl', 'j'],
  ['ctrl', 'm'],
  ['ctrl', 'd'],
  ['ctrl', 'g'],
  ['ctrl', 'e'],
  ['ctrl+shift', 'S'],
  ['ctrl+shift', 'W'],
  ['ctrl+shift', 'J'],
  ['ctrl+shift', 'K'],
  ['ctrl+shift', 'P'],
  ['ctrl+shift', 'O'],
  ['ctrl+shift', 'G'],
  ['alt+shift', 'Tab'],
]) {
  assert.equal(browser(mods, key), null, `${mods}+${key} is the browser's`);
}
assert.ok(KEYS.every((k) => k.browser === null || k.browser === 'Ctrl+,' || k.browser.startsWith('Alt+Shift+')));
assert.equal(browser('alt+shift', 'J'), 'voice');
assert.equal(browser('alt+shift', 'N'), 'nextVoice');
assert.equal(browser('alt+shift', 'M'), 'mute');
assert.equal(browser('alt+shift', 'D'), 'deafen');
assert.equal(browser('alt+shift', 'G'), 'gate');
assert.equal(browser('alt+shift', 'E'), 'eph');
assert.equal(browser('alt+shift', 'S'), 'share');
assert.equal(browser('alt+shift', 'W'), 'watch');
assert.equal(browser('alt+shift', 'P'), 'game');
assert.equal(browser('alt+shift', 'O'), 'invite');
assert.equal(browser('alt+shift', 'A'), 'joinGame');
assert.equal(browser('alt+shift', 'K'), 'gameSound');
assert.equal(browser('alt+shift', 'PageDown'), 'nextServer');
assert.equal(browser('ctrl', ',', 'Comma'), 'settings');

// Every action has its key in the desktop app; no key does two things in either place.
for (const where of ['desktop', 'browser']) {
  const bound = KEYS.map((k) => k[where]).filter(Boolean);
  assert.equal(new Set(bound).size, bound.length, `a key twice in the ${where}`);
}
assert.ok(KEYS.every((k) => k.desktop));
assert.ok([...REPEATS].every((a) => KEYS.some((k) => k.action === a)));

// Only the modifiers named: more or fewer is another key.
assert.equal(desktop('ctrl+shift', 'M'), null);
assert.equal(desktop('', 'j'), null);
assert.equal(desktop('shift', 'J'), null);
assert.equal(desktop('ctrl+shift', 'Tab'), null);
// AltGr is Ctrl and Alt together on Windows, and types: Ctrl+Alt+E is a € there.
assert.equal(desktop('ctrl+alt', 'e'), null);
assert.equal(browser('ctrl+alt+shift', 'J'), null);
// Super (Command on a Mac) is the system's.
assert.equal(desktop('ctrl+meta', 'm'), null);
assert.equal(browser('meta', 'j'), null);

// A letter is the one the layout types: Ctrl and the key that types M on a French keyboard (at
// the place of the US ;) mutes; the key at the US M's place, which types , there, does not mute.
assert.equal(desktop('ctrl', 'm', 'Semicolon'), 'mute');
assert.equal(desktop('ctrl', ',', 'KeyM'), 'settings');
// Where a key types no Latin letter, its place counts: Ctrl and the key that types ь in a
// Russian layout is Ctrl+M; on a Mac, Alt+Shift+J types Ô.
assert.equal(desktop('ctrl', 'ь', 'KeyM'), 'mute');
assert.equal(browser('alt+shift', 'Ô', 'KeyJ'), 'voice');
assert.equal(browser('alt+shift', '„', 'KeyW'), 'watch');
// Keys with no action, and what is not a key at all.
assert.equal(desktop('ctrl', 'x'), null);
assert.equal(desktop('ctrl', 'Control', 'ControlLeft'), null);
assert.equal(desktop('ctrl', '', ''), null);
assert.equal(desktop('ctrl', 'Unidentified', ''), null);

// The key to talk writes while one writes, and is not the key to talk there.
const field = (tagName, more = {}) => ({ tagName, ...more });
for (const at of [field('TEXTAREA'), field('INPUT', { type: 'text' }), field('INPUT', { type: 'search' }), field('DIV', { isContentEditable: true })]) {
  for (const key of ['`', '~', 'a', ' ', 'ß', '😀', 'Dead', 'Enter', 'Backspace', 'ArrowLeft'])
    assert.equal(isWriting({ key }, at), true, `${key} in ${at.tagName}`);
  // One that writes nothing talks there too.
  for (const key of ['F8', 'Control', 'Shift', 'Alt', 'CapsLock', 'Pause', 'Insert']) assert.equal(isWriting({ key }, at), false, `${key} in ${at.tagName}`);
}
for (const at of [null, field('BODY'), field('BUTTON'), field('INPUT', { type: 'range' }), field('INPUT', { type: 'checkbox' })])
  assert.equal(isWriting({ key: '`' }, at), false, 'nothing is written there');

// Heard while another program is in front, a key that writes sends while one writes there: the settings say so.
for (const code of ['Backquote', 'KeyV', 'Digit1', 'Space', 'Enter', 'ShiftLeft', 'AltRight', 'IntlBackslash', 'Numpad0', 'ArrowUp']) assert.equal(writes(code), true, code);
for (const code of ['F1', 'F8', 'F24', 'ControlLeft', 'AltLeft', 'MetaLeft', 'CapsLock', 'ScrollLock', 'Insert', 'PageUp', '']) assert.equal(writes(code), false, code);
// What a key types is the layout's to say; a browser that cannot say it, or fails to, says nothing.
const board = (keyboard) => Object.defineProperty(globalThis, 'navigator', { value: { keyboard }, configurable: true });
board({ getLayoutMap: async () => new Map([['Backquote', '^'], ['KeyZ', 'y']]) });
assert.equal(await keyTypes('Backquote'), '^');
assert.equal(await keyTypes('KeyZ'), 'y');
assert.equal(await keyTypes('F8'), null);
board({ getLayoutMap: () => Promise.reject(new Error('no')) });
assert.equal(await keyTypes('KeyZ'), null);
board(undefined);
assert.equal(await keyTypes('KeyZ'), null);
// The desktop's word for the key it uses: the one asked for, another, or not to be told. The native
// client's test has the same.
for (const [asked, used, took] of [
  [['F8'], 'F8', 'same'],
  [['F8'], ' f8 ', 'same'],
  [['F8'], 'Press F8', 'same'],
  [['F8'], 'Drücke F8', 'same'],
  [['F8'], 'F9', 'other'],
  [['F8'], 'Ctrl+F8', 'other'],
  [['F8'], 'Press <Control>F8', 'other'],
  [['F8'], "F9 (the desktop's own)", 'other'],
  [['F8'], 'XF8', 'unsure'],
  // By the name it was asked for: what is written on the key is in the language of the settings.
  [['Leertaste', ' ', 'space'], 'space', 'same'],
  [['Leertaste', ' ', 'space'], 'Press space', 'same'],
  [['Space', null, undefined], 'Espacio', 'unsure'],
  [['`', '^', 'dead_circumflex'], 'dead_circumflex', 'same'],
  [['`', '^', 'dead_circumflex'], 'Dead circumflex', 'same'],
  [['`', '^', 'dead_circumflex'], '^', 'same'],
  [['`', '^', 'dead_circumflex'], 'x', 'other'],
  [['`', null, 'grave'], 'grave', 'same'],
]) assert.equal(tookKey(asked, used), took, `${asked}: ${used}`);
console.log(`keys ok: ${KEYS.length} actions`);
