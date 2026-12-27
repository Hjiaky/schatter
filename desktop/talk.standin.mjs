// A session bus with a desktop's GlobalShortcuts portal on it, for the checks: as much of both as
// the key to talk speaks with (talk.check.mjs, ../e2e/talk.mjs). It is also a bus that can lie, and
// one other programs' services can be put on (keyring.check.mjs).
import { mkdtempSync, rmSync } from 'node:fs';
import net from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { message, parse } from './dbus.js';

const [CALL, RETURN, ERROR, SIGNAL] = [1, 2, 3, 4];
const OWNER = ':1.1';
const PORTAL_PATH = '/org/freedesktop/portal/desktop';
const SHORTCUTS = 'org.freedesktop.portal.GlobalShortcuts';

/**
 * `there`: whether the portal is; `answer(id)`: what the desktop says to a shortcut asked for, by
 * default what it calls the key; null for no. `early`: answers come before the call returns.
 * `also(m, answerTo, refuse)`: another service; true for a call it took, whatever it does with it.
 */
export async function startBus({ there = true, answer = () => 'F9', early = false, also = () => false } = {}) {
  const dir = mkdtempSync(path.join(tmpdir(), 'schatter-bus-'));
  const file = path.join(dir, 'bus');
  const bus = { env: { DBUS_SESSION_BUS_ADDRESS: `unix:path=${file}` }, asked: [], apps: [], there, answer, early, clients: new Set(), locked: false, flags: [] };
  let serial = 0;
  let names = 1;
  const server = net.createServer((socket) => {
    const me = { name: `:1.${++names}`, socket, session: null, id: null };
    bus.clients.add(me);
    socket.on('close', () => bus.clients.delete(me));
    socket.on('error', () => {});
    me.signal = (sender, at, iface, member, sig, body) =>
      socket.write(message(SIGNAL, ++serial, { path: at, interface: iface, member, to: me.name, sender }, sig, body));
    const answerTo = (m, sig, body) => socket.write(message(RETURN, ++serial, { reply: m.serial, to: me.name, sender: m.to }, sig, body));
    const refuse = (m, error) => socket.write(message(ERROR, ++serial, { error, reply: m.serial, to: me.name, sender: m.to }));
    const question = (m, results, code = 0) => {
      const token = (m.member === 'CreateSession' ? m.body()[0] : m.body()[3]).get('handle_token');
      const at = `${PORTAL_PATH}/request/${me.name.slice(1).replace('.', '_')}/${token}`;
      const say = () => me.signal(OWNER, at, 'org.freedesktop.portal.Request', 'Response', 'ua{sv}', [code, results]);
      if (bus.early) say();
      answerTo(m, 'o', [at]);
      if (!bus.early) setTimeout(say, 50);
    };
    const take = (m) => {
      if (m.type !== CALL) return;
      if (m.member === 'Hello') return answerTo(m, 's', [me.name]);
      if (m.to === 'org.freedesktop.DBus' && m.member === 'AddMatch') return answerTo(m);
      if (m.member === 'GetNameOwner' && m.body()[0] === 'org.freedesktop.portal.Desktop' && bus.there) return answerTo(m, 's', [OWNER]);
      if (m.member === 'GetActive') {
        bus.flags.push(m.flags);
        // One of the desktops; the others' names nobody has.
        if (m.to === 'org.mate.ScreenSaver' && m.path === '/org/mate/ScreenSaver' && m.interface === m.to) return answerTo(m, 'b', [bus.locked]);
        return refuse(m, 'org.freedesktop.DBus.Error.ServiceUnknown');
      }
      if (also(m, answerTo, refuse)) return;
      if (m.to !== 'org.freedesktop.portal.Desktop' || !bus.there) return refuse(m, 'org.freedesktop.DBus.Error.ServiceUnknown');
      if (m.member === 'Get' && m.body()[0] === SHORTCUTS) return answerTo(m, 'v', [['u', 1]]);
      if (m.member === 'Register') {
        bus.apps.push(m.body()[0]);
        return answerTo(m);
      }
      if (m.interface === SHORTCUTS && m.member === 'CreateSession') {
        me.session = `${PORTAL_PATH}/session/${me.name.slice(1).replace('.', '_')}/${m.body()[0].get('session_handle_token')}`;
        return question(m, { session_handle: ['s', me.session] });
      }
      if (m.interface === SHORTCUTS && m.member === 'BindShortcuts') {
        const [of, [[id, about]]] = m.body();
        me.id = id;
        bus.asked.push({ id, wish: about.get('preferred_trigger'), words: about.get('description'), ours: of === me.session });
        const called = bus.answer(id);
        if (called === null) return question(m, {}, 1);
        return question(m, { shortcuts: ['a(sa{sv})', [[id, { description: ['s', 'x'], trigger_description: ['s', called] }]]] });
      }
      refuse(m, 'org.freedesktop.DBus.Error.UnknownMethod');
    };
    let rest = Buffer.alloc(0);
    let open = false;
    socket.on('data', (part) => {
      rest = Buffer.concat([rest, part]);
      while (!open) {
        const line = rest.indexOf('\r\n');
        if (line < 0) return;
        const said = rest.subarray(0, line).toString('latin1').replace(/^\0/, '');
        rest = rest.subarray(line + 2);
        if (said.startsWith('AUTH EXTERNAL ')) socket.write(bus.refuses ? 'REJECTED EXTERNAL\r\n' : 'OK 0123456789abcdef0123456789abcdef\r\n');
        else if (said === 'BEGIN') open = true;
        else socket.write(said.startsWith('AUTH') ? 'REJECTED EXTERNAL\r\n' : 'ERROR\r\n');
      }
      for (let m; (m = parse(rest)); ) {
        // A call's own number is what its answer names.
        m.flags = rest[2];
        m.serial = rest[0] === 0x6c ? rest.readUInt32LE(8) : rest.readUInt32BE(8);
        rest = rest.subarray(m.length);
        take(m);
      }
    });
  });
  await new Promise((r) => server.listen(file, r));

  /** Who holds a session with the portal: the watch of a key, if one runs. */
  bus.holder = () => [...bus.clients].find((c) => c.id !== null) ?? null;
  /** The desktop, or whoever `by` names, says what the key does. */
  bus.key = (down, { by = OWNER, id = null, session = null } = {}) => {
    const c = bus.holder();
    c.signal(by, PORTAL_PATH, SHORTCUTS, down ? 'Activated' : 'Deactivated', 'osta{sv}', [session ?? c.session, id ?? c.id, 7n, {}]);
  };
  bus.lock = (on) => {
    for (const c of bus.clients) c.signal(':1.9', '/org/gnome/ScreenSaver', 'org.gnome.ScreenSaver', 'ActiveChanged', 'b', [on]);
  };
  bus.closed = () => {
    const c = bus.holder();
    c.signal(OWNER, c.session, 'org.freedesktop.portal.Session', 'Closed', 'a{sv}', [{}]);
  };
  /** The portal's program ends. */
  bus.gone = () => {
    const c = bus.holder();
    c.signal('org.freedesktop.DBus', '/org/freedesktop/DBus', 'org.freedesktop.DBus', 'NameOwnerChanged', 'sss', ['org.freedesktop.portal.Desktop', OWNER, '']);
  };
  bus.stop = () => {
    for (const c of bus.clients) c.socket.destroy();
    server.close();
    rmSync(dir, { recursive: true, force: true });
  };
  return bus;
}
