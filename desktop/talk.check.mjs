// Checks the key to talk while another program is in front without a window: which key is meant,
// when it counts as held, and what a desktop, or whoever else is on its bus, may say.
// `node talk.check.mjs`. With a window, a call and a terminal in front: ../e2e/talk.mjs.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import net from 'node:net';
import { busPath, connect, message, pack, parse, unpack } from './dbus.js';
import { isWayland, keyOf, press, talkKey, trigger, virtualKey, xKeycode } from './talk.js';
import { startBus } from './talk.standin.mjs';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function until(what, is) {
  for (const end = Date.now() + 5000; Date.now() < end; await sleep(10)) if (await is()) return;
  assert.fail(`never: ${what}`);
}

// ---- which key: the page says its place, so the layout does not matter to an X server.
for (const [code, number] of Object.entries({
  Escape: 9, Digit1: 10, Digit0: 19, Minus: 20, KeyQ: 24, KeyY: 29, KeyP: 33, Enter: 36, ControlLeft: 37, KeyA: 38, Quote: 48,
  Backquote: 49, ShiftLeft: 50, Backslash: 51, KeyZ: 52, KeyV: 55, Slash: 61, ShiftRight: 62, AltLeft: 64, Space: 65, CapsLock: 66,
  F1: 67, F8: 74, F10: 76, NumLock: 77, Numpad7: 79, Numpad5: 84, Numpad0: 90, NumpadDecimal: 91, IntlBackslash: 94, F11: 95, F12: 96,
  NumpadEnter: 104, ControlRight: 105, AltRight: 108, Home: 110, ArrowUp: 111, PageUp: 112, ArrowDown: 116, Insert: 118, Delete: 119,
  Pause: 127, MetaLeft: 133, ContextMenu: 135, F13: 191, F24: 202,
}))
  assert.equal(xKeycode(code), number, code);
for (const none of ['', 'Fn', 'toString', '__proto__', 'MediaPlayPause']) assert.equal(xKeycode(none), null, none);
if (process.platform === 'linux') {
  // The server's own tables say the same, where there are any: the name of each place.
  const names = { Backquote: 'TLDE', KeyZ: 'AB01', KeyY: 'AD06', Digit1: 'AE01', F8: 'FK08', IntlBackslash: 'LSGT', Space: 'SPCE', AltRight: 'RALT', Numpad7: 'KP7' };
  let table = '';
  try {
    table = execFileSync('sh', ['-c', 'cat /usr/share/X11/xkb/keycodes/evdev'], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] });
  } catch {
    // no such file: nothing to compare with
  }
  if (table) for (const [code, name] of Object.entries(names)) assert.match(table, new RegExp(`<${name}>\\s*=\\s*${xKeycode(code)};`), code);
}

// Windows numbers a key by what it types: from its place, through the layout in use.
const us = { 0x29: 0xc0, 0x2c: 0x5a, 0x15: 0x59, 0x27: 0xba, 0x02: 0x31 };
const de = { 0x29: 0xdc, 0x2c: 0x59, 0x15: 0x5a, 0x27: 0xc0, 0x02: 0x31 };
const on = (layout) => (place) => layout[place] ?? 0;
assert.equal(virtualKey('Backquote', on(us)), 0xc0); // ` ~
assert.equal(virtualKey('Backquote', on(de)), 0xdc); // ^ °
assert.equal(virtualKey('KeyZ', on(us)), 0x5a);
assert.equal(virtualKey('KeyZ', on(de)), 0x59); // Y is there
assert.equal(virtualKey('KeyY', on(de)), 0x5a);
assert.equal(virtualKey('Semicolon', on(de)), 0xc0); // Ö
assert.equal(virtualKey('Digit1', on(de)), 0x31);
const asked = () => assert.fail('asked the layout');
for (const [code, number] of Object.entries({ F8: 0x77, F24: 0x87, Space: 0x20, CapsLock: 0x14, ControlLeft: 0xa2, AltRight: 0xa5, Numpad7: 0x67, ArrowUp: 0x26 }))
  assert.equal(virtualKey(code, asked), number, code);
// The pad's Enter has the number of the large one: refused, rather than talking at each line written.
for (const none of ['', 'Fn', 'constructor', 'NumpadEnter']) assert.equal(virtualKey(none, asked), 0, none);

// The portal is asked for what the key types.
for (const [code, types, name] of [
  ['Backquote', '^', 'dead_circumflex'], ['Backquote', '`', 'grave'], ['Backquote', null, 'grave'], ['KeyY', 'z', 'z'], ['KeyY', null, 'y'],
  ['Semicolon', 'ö', 'U00F6'], ['Digit7', '7', '7'], ['F8', null, 'F8'], ['Space', ' ', 'space'], ['ControlLeft', null, 'Control_L'], ['Numpad3', '3', 'KP_3'],
])
  assert.equal(trigger(code, types), name, code);

// ---- when it is held
{
  const held = press();
  assert.equal(held(true, false), false, 'held as it began');
  assert.equal(held(false, false), false);
  assert.equal(held(true, false), true);
  assert.equal(held(null, false), false, 'could not be asked');
  assert.equal(held(true, false), false, 'and has to be pressed anew');
  held(false, false);
  assert.equal(held(true, false), true);
  assert.equal(held(true, true), false, 'the screen is locked');
  assert.equal(held(true, false), false);
}
assert.ok(isWayland({ XDG_SESSION_TYPE: 'wayland' }));
assert.ok(isWayland({ WAYLAND_DISPLAY: 'wayland-0' }));
assert.ok(isWayland({ XDG_SESSION_TYPE: 'tty', WAYLAND_DISPLAY: 'wayland-1' }));
assert.ok(!isWayland({ XDG_SESSION_TYPE: 'x11', WAYLAND_DISPLAY: 'wayland-0' }));
assert.ok(!isWayland({}));

// What the page asks for is held to what it may be.
assert.deepEqual(keyOf({ code: 'F8', types: null, call: true, words: 'a\u0000b' }), { code: 'F8', types: null, call: true, words: 'a b' });
assert.deepEqual(keyOf({ code: 'F8', types: 'xx', call: 1, words: 7 }), { code: 'F8', types: null, call: false, words: 'Push to talk' });
assert.equal(keyOf({ code: 'F8', types: '\u0007' }).types, null);
assert.equal(keyOf({ code: 'F8', words: 'x'.repeat(9999) }).words.length, 80);
for (const bad of [null, undefined, 7, 'F8', {}, { code: 7 }, { code: '' }, { code: '../x' }, { code: 'x'.repeat(25) }, []]) assert.equal(keyOf(bad), null);

// ---- a key that is looked at, on a keyboard of the check's own
{
  let down = false;
  let broken = false;
  let front = true;
  let opened = 0;
  const told = [];
  const talk = talkKey({
    platform: 'win32',
    front: () => front,
    tell: (t) => told.push(t),
    open: async (code) => {
      opened++;
      return {
        has: code !== 'Fn',
        down: () => {
          if (broken) throw new Error('no answer');
          return down;
        },
        close: () => opened--,
      };
    },
  });
  const now = () => told.at(-1);
  const key = { code: 'KeyV', types: 'v', call: true, words: 'Talk' };
  assert.equal(await talk.way(), 'look');
  assert.equal(opened, 0, 'asked, and let go of again');
  await talk.set(key);
  assert.equal(opened, 0, 'the window is in front: nothing looks');
  front = false;
  talk.turned();
  await until('looked at', () => now()?.state === 'on');
  assert.equal(now().held, false);
  down = true;
  await until('held', () => now().held);
  const said = told.length;
  await sleep(700);
  assert.ok(told.length - said >= 2 && told.length - said <= 4, `said again ${told.length - said} times`);
  // In front again, before its event says so.
  front = true;
  await until('let go for the window in front', () => !now().held);
  talk.turned();
  await sleep(50);
  assert.equal(opened, 0, 'nothing looks any more');
  front = false;
  talk.turned();
  await sleep(100);
  assert.equal(now().held, false, 'held since before: to be pressed anew');
  down = false;
  await sleep(50);
  down = true;
  await until('held anew', () => now().held);
  // It cannot be asked.
  broken = true;
  await until('let go for want of an answer', () => !now().held);
  assert.equal(now().state, 'refused');
  broken = false;
  await until('opened again', () => now().state === 'on');
  assert.equal(now().held, false);
  down = false;
  await sleep(50);
  down = true;
  await until('held after that', () => now().held);
  // Locked and unlocked, the call over, another key, none.
  talk.lock(true);
  assert.equal(now().held, false);
  await sleep(50);
  talk.lock(false);
  await sleep(50);
  assert.equal(now().held, false);
  down = false;
  await sleep(50);
  down = true;
  await until('held after the lock', () => now().held);
  await talk.set({ ...key, call: false });
  assert.deepEqual(now(), { held: false, state: 'off', key: '', asked: '' });
  await sleep(50);
  assert.equal(opened, 0);
  await talk.set({ ...key, code: 'Fn' });
  await until('no such key', () => now().state === 'refused');
  // Said in the settings too, where nothing looks: the window is in front.
  front = true;
  talk.turned();
  assert.equal(now().state, 'refused');
  await talk.set(key);
  assert.equal(now().state, 'off');
  front = false;
  down = false;
  talk.turned();
  await sleep(50);
  down = true;
  await until('held at the end', () => now().held);
  talk.stop();
  assert.equal(now().held, false);
  await sleep(50);
  assert.equal(opened, 0);
}

// ---- D-Bus: what is written is read again, and what is wrong ends nothing but the connection
{
  const values = [true, 7, 'ü', '/a/b', 9n, { a: ['s', 'x'], b: ['a(sa{sv})', [['id', { t: ['u', 3] }]]] }, [['k', { v: ['b', false] }]]];
  const [b, u, s, o, t, dict, list] = unpack('buosta{sv}a(sa{sv})'.replace('uos', 'uso'), pack('busota{sv}a(sa{sv})', values));
  assert.deepEqual([b, u, s, o, t], values.slice(0, 5));
  assert.equal(dict.get('a'), 'x');
  assert.equal(dict.get('b')[0][1].get('t'), 3);
  assert.equal(list[0][1].get('v'), false);
  const m = message(4, 1, { path: '/x', interface: 'a.b', member: 'C', sender: ':1.5' }, 's', ['hello']);
  assert.deepEqual([parse(m).member, parse(m).sender, parse(m).body()[0], parse(m).length], ['C', ':1.5', 'hello', m.length]);
  for (let n = 0; n < m.length; n++) assert.equal(parse(m.subarray(0, n)), null, 'not all there yet');
  // Every byte of it changed in turn, and noise: an error or a message, and an end.
  const reads = (buf) => {
    try {
      parse(buf)?.body();
    } catch (e) {
      assert.ok(e instanceof Error);
    }
  };
  for (let at = 0; at < m.length; at++)
    for (const v of [0, 1, 0x28, 0x61, 0x76, 0x7f, 0xff]) {
      const bad = Buffer.from(m);
      bad[at] = v;
      reads(bad);
    }
  let x = 1;
  for (let i = 0; i < 20_000; i++) {
    const bad = Buffer.from(m);
    for (let k = 0; k < 4; k++) bad[(x = (x * 1103515245 + 12345) >>> 0) % bad.length] = x >>> 24;
    reads(bad);
  }
  // Lists of nothing, and values within values without end.
  assert.throws(() => unpack('a()', pack('u', [0xffffff])));
  assert.throws(() => unpack('v', Buffer.from('\x01v\0'.repeat(100), 'latin1')));
  assert.throws(() => unpack('au', pack('u', [0xffffffff])));
  assert.throws(() => parse(Buffer.concat([Buffer.from([0x6c, 4, 0, 1]), pack('uuu', [0x7fffffff, 1, 0])])));
}
assert.equal(busPath({ DBUS_SESSION_BUS_ADDRESS: 'tcp:host=x;unix:path=/run/a%20b,guid=1' }), '/run/a b');
assert.equal(busPath({ DBUS_SESSION_BUS_ADDRESS: 'unix:abstract=/tmp/x' }), '\0/tmp/x');
assert.equal(busPath({ DBUS_SESSION_BUS_ADDRESS: 'autolaunch:' }), null);
assert.equal(busPath({ XDG_RUNTIME_DIR: '/run/user/1' }), '/run/user/1/bus');
assert.equal(busPath({}), null);

if (process.platform === 'linux') {
  // ---- the desktop's portal
  for (const early of [false, true]) {
    const bus = await startBus({ early });
    const told = [];
    const now = () => told.at(-1);
    const talk = talkKey({ platform: 'linux', env: { ...bus.env, XDG_SESSION_TYPE: 'wayland' }, front: () => true, tell: (t) => told.push(t), appId: 'schatter-desktop', open: asked });
    const key = { code: 'Backquote', types: '^', call: true, words: 'Push-to-Talk' };
    assert.equal(await talk.way(), 'portal');
    await talk.set({ ...key, call: false });
    await sleep(100);
    assert.equal(bus.holder(), null, 'nothing is asked outside a call');
    await talk.set(key);
    assert.equal(now().state, 'asked');
    await until('the key', () => now().state === 'on');
    assert.equal(now().key, 'F9');
    assert.equal(now().asked, 'dead_circumflex', 'by the name it was asked for');
    assert.deepEqual(bus.asked, [{ id: 'talk-Backquote', wish: 'dead_circumflex', words: 'Push-to-Talk', ours: true }]);
    assert.deepEqual(bus.apps, ['schatter-desktop']);
    bus.key(true);
    await until('held', () => now().held);
    const said = told.length;
    await sleep(700);
    assert.ok(told.length - said >= 2, 'said again while it is held');
    bus.key(false);
    await until('let go', () => !now().held);
    // Not the portal, another shortcut, another session.
    bus.key(true, { by: ':1.7' });
    bus.key(true, { id: 'talk-KeyA' });
    bus.key(true, { session: '/org/freedesktop/portal/desktop/session/1_99/x' });
    await sleep(100);
    assert.equal(now().held, false, 'someone else was heard');
    // The window turned, and the screen was locked, with the key held.
    bus.key(true);
    await until('held', () => now().held);
    talk.turned();
    assert.equal(now().held, false);
    await sleep(400);
    assert.equal(now().held, false, 'not said again by itself');
    bus.key(true);
    await until('held', () => now().held);
    bus.lock(true);
    await until('let go for the lock', () => !now().held);
    bus.key(true);
    await sleep(100);
    assert.equal(now().held, false);
    bus.lock(false);
    // The portal ends and is there again; then the bus itself ends.
    await sleep(50);
    bus.key(true);
    await until('held', () => now().held);
    bus.gone();
    await until('let go with the portal', () => !now().held && now().state === 'asked');
    await until('asked anew', () => now().state === 'on');
    assert.equal(bus.asked.length, 2);
    bus.key(true);
    await until('held', () => now().held);
    bus.holder().socket.destroy();
    await until('let go with the bus', () => !now().held);
    await until('asked anew', () => now().state === 'on');
    // Another key is another shortcut; the one before is over.
    await talk.set({ ...key, code: 'F8', types: null });
    await until('the other key', () => bus.holder()?.id === 'talk-F8' && now().state === 'on');
    assert.equal(bus.asked.at(-1).wish, 'F8');
    assert.equal([...bus.clients].length, 1);
    // The desktop takes it back: said, and not asked again.
    bus.key(true);
    await until('held', () => now().held);
    const times = bus.asked.length;
    bus.closed();
    await until('taken back', () => now().state === 'refused' && !now().held);
    await sleep(1200);
    assert.equal(bus.asked.length, times);
    // Switched off and on it asks once more: this time the person says no, then gives it no key.
    for (const says of [null, '  ']) {
      bus.answer = () => says;
      await talk.set(null);
      assert.equal(now().state, 'off');
      await talk.set(key);
      await until('refused', () => now().state === 'refused');
    }
    await talk.set(null);
    await until('the bus left', () => bus.clients.size === 0);
    bus.stop();
  }
  // ---- a lock that came before anyone listened: asked for, and nobody is started for it
  {
    const bus = await startBus();
    bus.locked = true;
    let down = false;
    const told = [];
    const now = () => told.at(-1);
    const looks = async () => ({ has: true, down: () => down, close: () => {} });
    const key = { code: 'F8', types: null, call: true, words: 'Talk' };
    const talk = talkKey({ platform: 'linux', env: { ...bus.env, XDG_SESSION_TYPE: 'x11' }, front: () => false, tell: (t) => told.push(t), open: looks });
    await talk.set(key);
    await until('the lock asked for', () => bus.flags.length === 5);
    assert.ok(bus.flags.every((f) => f === 2), 'a locker would have been started');
    await sleep(100);
    down = true;
    await sleep(100);
    assert.equal(now().held, false, 'it talks on a screen that was locked before');
    bus.lock(false);
    down = false;
    await sleep(100);
    down = true;
    await until('held once it is unlocked', () => now().held);
    await talk.set(null);
    // The same where the desktop says the key.
    const portal = talkKey({ platform: 'linux', env: { ...bus.env, XDG_SESSION_TYPE: 'wayland' }, front: () => true, tell: (t) => told.push(t), open: asked });
    await portal.set(key);
    await until('the key', () => now().state === 'on');
    bus.key(true);
    await sleep(100);
    assert.equal(now().held, false, 'it talks on a screen that was locked before');
    bus.lock(false);
    bus.key(true);
    await until('held once it is unlocked', () => now().held);
    await portal.set(null);
    bus.stop();
  }
  // No portal, a bus that refuses, no bus: no way, and it says so.
  const none = async (env) => talkKey({ platform: 'linux', env: { ...env, XDG_SESSION_TYPE: 'wayland' }, front: () => false, tell: () => {}, open: asked }).way();
  const bare = await startBus({ there: false });
  assert.equal(await none(bare.env), 'none');
  bare.refuses = true;
  assert.equal(await none(bare.env), 'none');
  bare.stop();
  assert.equal(await none(bare.env), 'none');
  assert.equal(await none({}), 'none');
  // One that never stops talking before it says anything, and one that talks nonsense after.
  for (const talks of ['x'.repeat(5000), 'OK 1\r\n' + 'nonsense that is no message at all, and long enough to be read as one']) {
    const liar = net.createServer((s) => (s.on('error', () => {}), s.write(talks)));
    const where = `\0schatter-liar-${process.pid}`;
    await new Promise((r) => liar.listen(where, r));
    await assert.rejects(connect({ env: { DBUS_SESSION_BUS_ADDRESS: `unix:abstract=${where.slice(1)}` } }));
    liar.close();
  }
  // One that is silent, before it lets us in or at Hello, and one whose answer cannot be read:
  // each is an answer all the same, soon, and no connection is left behind.
  for (const [says, why] of [
    [() => {}, 'takes the connection and is silent'],
    [(s, sent) => sent.includes('AUTH') && s.write('OK 1\r\n'), 'does not answer Hello'],
    [(s, sent) => (sent.includes('AUTH') ? s.write('OK 1\r\n') : s.write(message(3, 1, { reply: 1, error: 'org.example.No' }))), 'refuses Hello'],
    [(s, sent) => (sent.includes('AUTH') ? s.write('OK 1\r\n') : s.write(Buffer.concat([message(2, 1, { reply: 1 }, 's', ['x']).subarray(0, -6), Buffer.from([0xff, 0xff, 0xff, 0xff, 0, 0])]))), 'answers what is none'],
  ]) {
    const open = new Set();
    const mute = net.createServer((s) => (open.add(s), s.on('close', () => open.delete(s)), s.on('error', () => {}), s.on('data', (d) => says(s, d.toString('latin1')))));
    const where = `schatter-mute-${process.pid}`;
    await new Promise((r) => mute.listen(`\0${where}`, r));
    const began = Date.now();
    const answer = await Promise.race([connect({ env: { DBUS_SESSION_BUS_ADDRESS: `unix:abstract=${where}` }, patience: 300 }).then(() => 'in', () => 'refused'), sleep(3000)]);
    assert.equal(answer, 'refused', why);
    assert.ok(Date.now() - began < 1500, why);
    await until(`the connection to one that ${why} is closed`, () => open.size === 0);
    mute.close();
  }
  // A real bus, where there is one to start: it takes us in, and passes on what the desktop says.
  const daemon = spawn('dbus-daemon', ['--session', '--nofork', '--print-address'], { stdio: ['ignore', 'pipe', 'ignore'] });
  const address = await new Promise((yes) => (daemon.stdout.once('data', (d) => yes(String(d).trim())), daemon.once('error', () => yes(null))));
  if (address) {
    const env = { DBUS_SESSION_BUS_ADDRESS: address };
    const heard = [];
    const one = await connect({ env, heard: (m) => heard.push(m) });
    await one.match("type='signal',member='ActiveChanged'");
    assert.equal(await one.ownerOf('org.freedesktop.DBus'), 'org.freedesktop.DBus');
    await assert.rejects(one.ownerOf('org.example.Nobody'), { message: 'org.freedesktop.DBus.Error.NameHasNoOwner' });
    execFileSync('dbus-send', ['--session', '--type=signal', '/org/freedesktop/ScreenSaver', 'org.freedesktop.ScreenSaver.ActiveChanged', 'boolean:true'], { env: { ...process.env, ...env } });
    await until('the lock', () => heard.some((m) => m.member === 'ActiveChanged' && m.body()[0] === true));
    assert.equal(await none(env), 'none');
    one.close();
    daemon.kill();
  } else console.log('no dbus-daemon here: not tried against a real bus');
}
if (process.platform === 'win32') {
  // Windows itself: the library loads and answers, for keys it has to look up on the layout too.
  const told = [];
  const talk = talkKey({ front: () => false, tell: (t) => told.push(t) });
  assert.equal(await talk.way(), 'look');
  for (const code of ['F8', 'Backquote', 'KeyZ']) {
    await talk.set({ code, types: null, call: true, words: '' });
    await until(`${code} looked at`, () => told.at(-1)?.state === 'on');
    await sleep(100);
    assert.equal(told.at(-1).held, false, code);
    await talk.set(null);
  }
}
console.log('the key to talk: ok');
process.exit(0);
