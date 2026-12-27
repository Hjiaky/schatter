// The key to talk while another program is in front: a game, mostly.
//
// The key is only looked at, never taken: the program in front goes on getting it. So nothing is
// grabbed and nothing hooks the keyboard. On X11 and on Windows a timer asks every few
// milliseconds whether this one key is down (`XQueryKeymap`, `GetAsyncKeyState`), through koffi,
// which calls a system library without a module to compile. Under Wayland no program may ask
// that; there the desktop is asked to say so (the GlobalShortcuts portal, over D-Bus: dbus.js),
// where it can, and it is the desktop that then keeps the key from others. What other keys do is
// not looked at, and nothing is written down.
//
// It runs only while it is needed: the page asks for it with push to talk, switched on for other
// programs, in a call; and where the key is looked at, only while the window is not in front.
// The native client does the same (native/src/elsewhere.rs). A microphone must not stay open
// because something here went wrong, so:
//   - whatever ends it lets go of the key;
//   - a key found down counts only once it was seen up: one held while it began, or while the
//     screen was locked, has to be pressed anew;
//   - what cannot be asked is a key let go;
//   - while the key is held that is said again and again, and the page shuts the microphone once
//     it no longer hears it (`heldElsewhere` in client/src/lib/voice.svelte.ts).
import { connect } from './dbus.js';

/** How often the key is looked at. */
const EVERY_MS = 12;
/** How long to wait before what failed is tried again. */
const AGAIN_MS = 1000;
/** How often a key that is held is said to be held. */
const BEAT_MS = 250;

// Which key is meant is said by its place (`KeyboardEvent.code`), as the page keeps it: Backquote
// is the key left of the 1, whatever it types.

/** The number of each key on Linux (input-event-codes.h); an X server's keycode is 8 more. */
const EVDEV = (() => {
  const keys = {};
  const row = (from, names) => names.split(' ').forEach((name, i) => (keys[name] = from + i));
  row(1, 'Escape Digit1 Digit2 Digit3 Digit4 Digit5 Digit6 Digit7 Digit8 Digit9 Digit0 Minus Equal Backspace');
  row(15, 'Tab KeyQ KeyW KeyE KeyR KeyT KeyY KeyU KeyI KeyO KeyP BracketLeft BracketRight Enter ControlLeft');
  row(30, 'KeyA KeyS KeyD KeyF KeyG KeyH KeyJ KeyK KeyL Semicolon Quote Backquote ShiftLeft Backslash');
  row(44, 'KeyZ KeyX KeyC KeyV KeyB KeyN KeyM Comma Period Slash ShiftRight NumpadMultiply AltLeft Space CapsLock');
  row(59, 'F1 F2 F3 F4 F5 F6 F7 F8 F9 F10 NumLock ScrollLock Numpad7 Numpad8 Numpad9 NumpadSubtract');
  row(75, 'Numpad4 Numpad5 Numpad6 NumpadAdd Numpad1 Numpad2 Numpad3 Numpad0 NumpadDecimal');
  row(86, 'IntlBackslash F11 F12 IntlRo');
  row(96, 'NumpadEnter ControlRight NumpadDivide PrintScreen AltRight');
  row(102, 'Home ArrowUp PageUp ArrowLeft ArrowRight End ArrowDown PageDown Insert Delete');
  row(125, 'MetaLeft MetaRight ContextMenu');
  row(183, 'F13 F14 F15 F16 F17 F18 F19 F20 F21 F22 F23 F24');
  return Object.assign(keys, { NumpadEqual: 117, Pause: 119, NumpadComma: 121, IntlYen: 124 });
})();

/** The X server's number of a key, or null for one it has no fixed number for. */
export const xKeycode = (code) => (Object.hasOwn(EVDEV, code) ? EVDEV[code] + 8 : null);

/**
 * Windows' numbers of the keys that have the same one on every layout. The pad's Enter is not among
 * them: its number is that of the large one, so each line ended in another program would talk.
 */
const VIRTUAL = (() => {
  const keys = {
    Backspace: 0x08, Tab: 0x09, Enter: 0x0d, Pause: 0x13, CapsLock: 0x14, Escape: 0x1b, Space: 0x20,
    PageUp: 0x21, PageDown: 0x22, End: 0x23, Home: 0x24, ArrowLeft: 0x25, ArrowUp: 0x26, ArrowRight: 0x27, ArrowDown: 0x28,
    PrintScreen: 0x2c, Insert: 0x2d, Delete: 0x2e, MetaLeft: 0x5b, MetaRight: 0x5c, ContextMenu: 0x5d,
    NumpadMultiply: 0x6a, NumpadAdd: 0x6b, NumpadSubtract: 0x6d, NumpadDecimal: 0x6e, NumpadDivide: 0x6f,
    NumLock: 0x90, ScrollLock: 0x91, ShiftLeft: 0xa0, ShiftRight: 0xa1, ControlLeft: 0xa2, ControlRight: 0xa3, AltLeft: 0xa4, AltRight: 0xa5,
  };
  for (let n = 0; n < 10; n++) keys[`Numpad${n}`] = 0x60 + n;
  for (let n = 1; n <= 24; n++) keys[`F${n}`] = 0x6f + n;
  return keys;
})();
/** `MAPVK_VSC_TO_VK_EX`: from a key's place to its number on a layout. */
const PLACE_TO_KEY = 3;

/**
 * Windows' number of a key, or 0 for none. What a key types moves its number with it: the key
 * between T and U is Z on a German layout and Y on an American one. `keyAt` asks the layout in
 * use for the key at a place, which for these keys is counted as Linux does.
 */
export function virtualKey(code, keyAt) {
  if (Object.hasOwn(VIRTUAL, code)) return VIRTUAL[code];
  const place = code === 'IntlRo' ? 0x73 : code === 'IntlYen' ? 0x7d : Object.hasOwn(EVDEV, code) && EVDEV[code] <= 86 ? EVDEV[code] : 0;
  return place ? keyAt(place) : 0;
}

/** The names of keys that type a sign, for the portal (xkbcommon's). */
const SIGNS = {
  ' ': 'space', '!': 'exclam', '"': 'quotedbl', '#': 'numbersign', $: 'dollar', '%': 'percent', '&': 'ampersand', "'": 'apostrophe',
  '(': 'parenleft', ')': 'parenright', '*': 'asterisk', '+': 'plus', ',': 'comma', '-': 'minus', '.': 'period', '/': 'slash',
  ':': 'colon', ';': 'semicolon', '<': 'less', '=': 'equal', '>': 'greater', '?': 'question', '@': 'at', '[': 'bracketleft',
  '\\': 'backslash', ']': 'bracketright', _: 'underscore', '`': 'grave', '{': 'braceleft', '|': 'bar', '}': 'braceright', '~': 'asciitilde',
  // Where these are typed alone they wait for a letter.
  '^': 'dead_circumflex', '´': 'dead_acute',
};
const NAMED = {
  Escape: 'Escape', Backspace: 'BackSpace', Tab: 'Tab', Enter: 'Return', Space: 'space', CapsLock: 'Caps_Lock', NumLock: 'Num_Lock',
  ScrollLock: 'Scroll_Lock', Pause: 'Pause', PrintScreen: 'Print', ContextMenu: 'Menu', Insert: 'Insert', Delete: 'Delete', Home: 'Home', End: 'End',
  PageUp: 'Page_Up', PageDown: 'Page_Down', ArrowLeft: 'Left', ArrowUp: 'Up', ArrowRight: 'Right', ArrowDown: 'Down',
  ShiftLeft: 'Shift_L', ShiftRight: 'Shift_R', ControlLeft: 'Control_L', ControlRight: 'Control_R', AltLeft: 'Alt_L', AltRight: 'Alt_R',
  MetaLeft: 'Super_L', MetaRight: 'Super_R', NumpadEnter: 'KP_Enter', NumpadAdd: 'KP_Add', NumpadSubtract: 'KP_Subtract',
  NumpadMultiply: 'KP_Multiply', NumpadDivide: 'KP_Divide', NumpadDecimal: 'KP_Decimal',
};
/** The signs of an American layout, for a page that cannot say what a key types. */
const US = {
  Backquote: '`', Minus: '-', Equal: '=', BracketLeft: '[', BracketRight: ']', Backslash: '\\', Semicolon: ';', Quote: "'", Comma: ',',
  Period: '.', Slash: '/', IntlBackslash: '<',
};

/** A key as the portal is asked for it: by its place, and by what it types there if the page knew. */
export function trigger(code, types = null) {
  if (Object.hasOwn(NAMED, code)) return NAMED[code];
  if (/^F([1-9]|1\d|2[0-4])$/.test(code)) return code;
  const pad = code.match(/^Numpad(\d)$/)?.[1];
  if (pad) return `KP_${pad}`;
  const char = types || code.match(/^(?:Key|Digit)(.)$/)?.[1].toLowerCase() || (Object.hasOwn(US, code) ? US[code] : '');
  if (/^[a-z0-9]$/.test(char)) return char;
  if (Object.hasOwn(SIGNS, char)) return SIGNS[char];
  return char ? `U${char.codePointAt(0).toString(16).toUpperCase().padStart(4, '0')}` : code;
}

/** Whether a key that is looked at counts as held. `down` is null where that could not be asked. */
export function press() {
  let fresh = false;
  return (down, locked) => {
    if (down === null || locked) return (fresh = false);
    if (!down) fresh = true;
    return down && fresh;
  };
}

/** The session is a Wayland one, also for an app that runs in it through XWayland. */
export function isWayland(env) {
  const type = (env.XDG_SESSION_TYPE ?? '').trim().toLowerCase();
  return type === 'wayland' || (type !== 'x11' && !!env.WAYLAND_DISPLAY?.trim());
}

/**
 * The system's keyboard, asked for one key: `down()` is true, false or null (it could not be
 * asked), `has` whether there is such a key. Throws where there is no keyboard to ask.
 */
async function keyboard(code) {
  const { default: koffi } = await import('koffi');
  if (process.platform === 'win32') {
    const user32 = koffi.load('user32.dll');
    const state = user32.func('int16_t __stdcall GetAsyncKeyState(int key)');
    const front = user32.func('intptr_t __stdcall GetForegroundWindow()');
    const threadOf = user32.func('uint32_t __stdcall GetWindowThreadProcessId(intptr_t window, void *process)');
    const layoutOf = user32.func('intptr_t __stdcall GetKeyboardLayout(uint32_t thread)');
    const map = user32.func('uint32_t __stdcall MapVirtualKeyExW(uint32_t code, uint32_t how, intptr_t layout)');
    // By the layout of the program in front, at every look: it may be another than ours.
    const key = () => virtualKey(code, (place) => map(place, PLACE_TO_KEY, layoutOf(threadOf(front(), null))));
    return {
      has: key() !== 0,
      down: () => {
        const k = key();
        return k !== 0 && (state(k) & 0x8000) !== 0;
      },
      close: () => {},
    };
  }
  const x11 = koffi.load('libX11.so.6');
  const open = x11.func('void *XOpenDisplay(const char *name)');
  const query = x11.func('int XQueryKeymap(void *display, _Out_ uint8_t *keys)');
  const close = x11.func('int XCloseDisplay(void *display)');
  const display = open(null);
  if (!display) throw new Error('no display');
  const key = xKeycode(code);
  // One bit for each of 256 keys.
  const keys = new Uint8Array(32);
  return {
    has: key !== null,
    down: () => {
      if (key === null) return false;
      query(display, keys);
      return (keys[key >> 3] & (1 << (key & 7))) !== 0;
    },
    close: () => close(display),
  };
}

const PORTAL = 'org.freedesktop.portal.Desktop';
const PORTAL_PATH = '/org/freedesktop/portal/desktop';
const SHORTCUTS = 'org.freedesktop.portal.GlobalShortcuts';
/** Every desktop says that the screen was locked under a name of its own, and by this signal. */
const LOCK_RULE = "type='signal',member='ActiveChanged'";
const isLock = (m) => m.member === 'ActiveChanged' && String(m.interface).endsWith('.ScreenSaver') && m.signature === 'b';
/** Who can be asked whether the screen is locked already, each on the path its name spells. */
const LOCKERS = ['freedesktop', 'gnome', 'cinnamon', 'mate', 'xfce'].map((who) => `org.${who}.ScreenSaver`);

/**
 * Hears of the lock of the screen on a bus: `heard(m)` is true for a signal that was about it,
 * `ask(bus)` listens from there on and asks how it stands, for a lock that came before anyone
 * listened. What is said after the question is newer than the answer to it, and counts.
 */
function lockOn(lock) {
  let told = false;
  return {
    heard: (m) => {
      if (!isLock(m)) return false;
      told = true;
      lock(m.body()[0]);
      return true;
    },
    ask: async (bus) => {
      await bus.match(LOCK_RULE);
      for (const name of LOCKERS)
        void bus.askRunning(name, `/${name.replaceAll('.', '/')}`, name, 'GetActive').then(
          ([on]) => on === true && !told && lock(true),
          () => {},
        );
    },
  };
}

/** What the desktop calls the key is shown, cut short. */
const CALLED_MAX = 60;

/** Whether this desktop has the portal, and something behind it. */
async function portalThere(env) {
  let bus;
  try {
    bus = await connect({ env });
    const [version] = await bus.call(PORTAL, PORTAL_PATH, 'org.freedesktop.DBus.Properties', 'Get', 'ss', [SHORTCUTS, 'version']);
    return version > 0;
  } catch {
    return false;
  } finally {
    bus?.close();
  }
}

/**
 * Asks the desktop for the key, and hears of it for as long as the returned `close` is not
 * called. `heard(true | false)` says what the key does, `lock` that the screen was locked or not.
 * `stands` says what became of it: `on` with what the desktop calls its key, `refused`, or `gone`
 * for a portal or a bus that went away.
 */
function portal({ key, appId, description, env, heard, lock, stands }) {
  let bus = null;
  let over = false;
  const locks = lockOn(lock);
  const end = (how) => {
    if (over) return;
    over = true;
    bus?.close();
    stands(how);
  };
  const run = async () => {
    let owner = null;
    let session = null;
    const id = `talk-${key.code}`;
    // Answers come as signals, on an object of its own for each question; one may come before
    // the call that names it returns.
    const answers = new Map();
    const early = new Map();
    bus = await connect({
      env,
      ended: () => end('gone'),
      heard: (m) => {
        if (locks.heard(m)) return;
        if (m.interface === 'org.freedesktop.DBus') {
          if (m.sender === 'org.freedesktop.DBus' && m.member === 'NameOwnerChanged' && m.body()[0] === PORTAL) end('gone');
          return;
        }
        // Everyone on the bus can write to us: only the portal is heard.
        if (!owner || m.sender !== owner) return;
        if (m.interface === 'org.freedesktop.portal.Request' && m.member === 'Response') {
          const [code, results] = m.body();
          if (answers.has(m.path)) answers.get(m.path)([code, results]);
          else if (early.size < 8) early.set(m.path, [code, results]);
        } else if (m.interface === 'org.freedesktop.portal.Session' && m.member === 'Closed' && session && m.path === session) end('refused');
        else if (m.interface === SHORTCUTS && session && m.signature === 'osta{sv}') {
          const [of, which] = m.body();
          if (of !== session || which !== id) return;
          if (m.member === 'Activated') heard(true);
          else if (m.member === 'Deactivated') heard(false);
        }
      },
    });
    if (over) return bus.close();
    // Whose app this is, for one the desktop did not start itself: it remembers by that what the
    // person allowed. Not every desktop asks.
    await bus.call(PORTAL, PORTAL_PATH, 'org.freedesktop.host.portal.Registry', 'Register', 'sa{sv}', [appId, {}]).catch(() => {});
    await bus.match(`type='signal',sender='${PORTAL}'`);
    await bus.match(`type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0='${PORTAL}'`);
    await locks.ask(bus);
    owner = await bus.ownerOf(PORTAL);
    const ask = async (method, sig, body) => {
      const [question] = await bus.call(PORTAL, PORTAL_PATH, SHORTCUTS, method, sig, body);
      const [code, results] = early.get(question) ?? (await new Promise((yes) => answers.set(question, yes)));
      return code === 0 ? results : null;
    };
    const made = await ask('CreateSession', 'a{sv}', [{ handle_token: ['s', 'schatter_session'], session_handle_token: ['s', 'schatter_talk'] }]);
    if (!made) return end('refused');
    session = made.get('session_handle');
    if (typeof session !== 'string') return end('refused');
    // The key is in the shortcut's name: a desktop that remembers one asks again for another,
    // rather than holding on to the one before.
    const wish = { description: ['s', description], preferred_trigger: ['s', trigger(key.code, key.types)] };
    const bound = await ask('BindShortcuts', 'oa(sa{sv})sa{sv}', [session, [[id, wish]], '', { handle_token: ['s', 'schatter_bind'] }]);
    const list = bound?.get('shortcuts');
    const about = Array.isArray(list) ? list.find((s) => s?.[0] === id)?.[1] : null;
    const called = about?.get?.('trigger_description');
    // Known, and without a key: the person left it empty.
    if (!about || (typeof called === 'string' && !called.trim())) return end('refused');
    if (over) return;
    // eslint-disable-next-line no-control-regex
    stands('on', typeof called === 'string' ? called.replace(/[\u0000-\u001f\u007f]/g, ' ').slice(0, CALLED_MAX) : '');
  };
  run().catch(() => end('gone'));
  return {
    close: () => {
      over = true;
      bus?.close();
    },
  };
}

/**
 * The key to talk for one window. `front()` says whether it is in front, `tell({ held, state,
 * key })` hears what the key does and how it stands with it: `off`, `asked` (the desktop was
 * asked and has not answered), `on`, `refused`; `key` is what the desktop calls the key it chose.
 */
export function talkKey({ front, tell, appId = '', env = process.env, platform = process.platform, open = keyboard }) {
  /** What the page asked for: the key, and whether it is in a call. */
  let want = null;
  let way = null;
  /** What runs: ends it. Null while nothing does. */
  let stop = null;
  let locked = false;
  const now = { held: false, state: 'off', key: '', asked: '' };
  let said = 0;

  const say = (held, state = now.state, key = now.key, asked = key && now.asked) => {
    const changed = held !== now.held || state !== now.state || key !== now.key;
    if (!changed && !(held && Date.now() - said >= BEAT_MS)) return;
    Object.assign(now, { held, state, key, asked });
    said = Date.now();
    tell({ ...now });
  };
  const lock = (on) => {
    locked = on === true;
    if (locked) say(false);
  };

  const ways = async () => {
    if (platform === 'win32') return open('Space').then((k) => (k.close(), 'look'), () => 'none');
    if (platform !== 'linux') return null;
    if (isWayland(env)) return (await portalThere(env)) ? 'portal' : 'none';
    return open('Space').then((k) => (k.close(), 'look'), () => 'none');
  };

  // Looks at the key until it is stopped.
  const look = (key) => {
    let over = false;
    let timer = null;
    let keys = null;
    let bus = null;
    const held = press();
    const round = async () => {
      let down = null;
      try {
        if (!keys) {
          const opened = await open(key.code);
          if (over) return opened.close();
          keys = opened;
        }
        down = keys.down();
      } catch {
        // It is opened anew; until then the key is let go.
        try {
          keys?.close();
        } catch {}
        keys = null;
      }
      if (over) return;
      const there = keys?.has === true;
      // The window may be in front again before its event says so: it hears the key itself.
      say(held(there && !front() ? down : null, locked), there ? 'on' : 'refused');
      timer = setTimeout(round, down === null ? AGAIN_MS : EVERY_MS);
    };
    // The lock of the screen, where the desktop says it. Windows says that nothing is down then,
    // and tells the app besides (`lock`).
    if (platform === 'linux') {
      const locks = lockOn((on) => over || lock(on));
      connect({ env, heard: locks.heard }).then(
        (b) => (over ? b.close() : ((bus = b), locks.ask(b).catch(() => {}))),
        () => {},
      );
    }
    void round();
    return () => {
      over = true;
      clearTimeout(timer);
      keys?.close();
      bus?.close();
    };
  };

  // Hears it from the desktop, and asks anew when its portal went away.
  const hear = (key) => {
    let over = false;
    let timer = null;
    let on = null;
    const beat = setInterval(() => now.held && say(true), BEAT_MS / 2);
    const begin = () => {
      say(false, 'asked', '');
      on = portal({
        key,
        appId,
        env,
        description: key.words,
        heard: (down) => over || say(down && !locked),
        lock,
        stands: (how, called = '') => {
          if (over) return;
          if (how === 'on') return say(false, 'on', called, trigger(key.code, key.types));
          // Refused: asking on would only bring its question again.
          say(false, how === 'refused' ? 'refused' : 'asked', '');
          if (how === 'gone') timer = setTimeout(begin, AGAIN_MS);
        },
      });
    };
    begin();
    return () => {
      over = true;
      clearInterval(beat);
      clearTimeout(timer);
      on.close();
    };
  };

  let runs = '';
  /** Whether a key that is looked at is one this keyboard has: said also while nothing runs, for the settings. */
  let known = true;
  let knownOf = '';
  const learn = async (code) => {
    if (way !== 'look' || knownOf === code) return;
    knownOf = code;
    known = true;
    const has = await open(code).then((k) => (k.close(), k.has), () => false);
    if (knownOf === code) known = has;
  };
  const tend = () => {
    const needed = want?.call && (way === 'portal' || (way === 'look' && !front())) ? `${way} ${want.code}` : '';
    const rest = want && !known ? 'refused' : 'off';
    if (needed === runs) return void (needed || say(false, rest, ''));
    stop?.();
    stop = null;
    // That it was unlocked is not heard on Linux while nothing listens; whether it is locked is
    // asked as soon as something does.
    if (platform === 'linux') locked = false;
    runs = needed;
    say(false, rest, '');
    if (needed) stop = way === 'look' ? look(want) : hear(want);
  };

  let asked = null;
  return {
    /** How the key can be heard here: `look`, `portal`, `none`, or null on a system this is not for. */
    way: () => (asked ??= ways().then((w) => ((way = w), tend(), w))),
    /** The key to hear, `{ code, types, call, words }`, or null for none. */
    async set(given) {
      want = given;
      if (want) {
        await this.way();
        await learn(given.code);
      }
      tend();
    },
    /** The window came to the front, or left it: what was held in one is not held on in the other. */
    turned() {
      say(false);
      tend();
    },
    lock,
    stop() {
      want = null;
      tend();
    },
  };
}

/**
 * What the page asks for, held to what it may be: it is sent over from a page, and goes on to the
 * desktop's own dialog. Null for no key, or for what is not one.
 */
export function keyOf(given) {
  if (typeof given !== 'object' || given === null || typeof given.code !== 'string' || !/^[A-Za-z0-9]{1,24}$/.test(given.code)) return null;
  const types = typeof given.types === 'string' && [...given.types].length === 1 && !/[\p{C}\p{Z}]/u.test(given.types) ? given.types : null;
  // eslint-disable-next-line no-control-regex
  const words = typeof given.words === 'string' ? given.words.replace(/[\u0000-\u001f\u007f]/g, ' ').slice(0, 80) : '';
  return { code: given.code, types, call: given.call === true, words: words || 'Push to talk' };
}
