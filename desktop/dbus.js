// Speaks to the session bus of a Linux desktop: calls a method, hears signals. Only what the key
// to talk needs of D-Bus (talk.js); the packages for it bring a dozen others into the process
// that may do everything here, for five messages.
//
// Everyone who is logged in can write to this connection. What arrives is held to its own lengths
// before it is read, and one that is wrong ends the connection.
import net from 'node:net';
import path from 'node:path';

/** The longest message taken, and how deep a value may be nested. What is awaited here is small. */
const MESSAGE_MAX = 1 << 20;
const DEPTH_MAX = 16;
/** How long a call waits for its answer. (What a person is asked comes later, as a signal.) */
const ANSWER_MS = 10_000;

const ALIGN = { y: 1, g: 1, v: 1, n: 2, q: 2, b: 4, i: 4, u: 4, s: 4, o: 4, a: 4, x: 8, t: 8, d: 8, '(': 8, '{': 8 };

/** The first whole type of a signature. */
function first(sig) {
  let at = 0;
  while (sig[at] === 'a') at++;
  if (sig[at] === '(' || sig[at] === '{') {
    const from = at;
    let open = 0;
    do {
      if ('({'.includes(sig[at])) open++;
      else if (')}'.includes(sig[at])) open--;
      at++;
    } while (open && at < sig.length);
    // One that holds nothing takes no room: a list of them would never end.
    if (open || at - from < 3) throw new Error('a signature that does not end, or holds nothing');
    return sig.slice(0, at);
  }
  if (!ALIGN[sig[at]]) throw new Error('a signature of no type');
  return sig.slice(0, at + 1);
}
function types(sig) {
  const list = [];
  for (let rest = sig; rest; rest = rest.slice(list.at(-1).length)) list.push(first(rest));
  return list;
}

/** Writes `values` as `sig` says, little end first. A variant is given as `[signature, value]`. */
export function pack(sig, values, at = 0) {
  const out = [];
  const pad = (n) => {
    while ((at + out.length) % n) out.push(0);
  };
  const uint = (v, bytes) => {
    pad(bytes);
    for (let n = BigInt(v), i = 0; i < bytes; i++, n >>= 8n) out.push(Number(n & 255n));
  };
  const one = (type, v) => {
    switch (type[0]) {
      case 'y': return uint(v, 1);
      case 'b': return uint(v ? 1 : 0, 4);
      case 'u': return uint(v, 4);
      case 't': return uint(v, 8);
      case 's':
      case 'o': {
        const text = Buffer.from(v);
        uint(text.length, 4);
        return void out.push(...text, 0);
      }
      case 'g': return void out.push(v.length, ...Buffer.from(v), 0);
      case 'v': {
        one('g', v[0]);
        return one(v[0], v[1]);
      }
      case 'a': {
        const of = type.slice(1);
        uint(0, 4);
        const length = out.length - 4;
        pad(ALIGN[of[0]]);
        const start = out.length;
        for (const item of of[0] === '{' ? Object.entries(v) : v) one(of, item);
        const size = out.length - start;
        for (let i = 0; i < 4; i++) out[length + i] = (size >>> (8 * i)) & 255;
        return;
      }
      case '(':
      case '{': {
        pad(8);
        return types(type.slice(1, -1)).forEach((t, i) => one(t, v[i]));
      }
      default: throw new Error(`no way to write ${type}`);
    }
  };
  types(sig).forEach((t, i) => one(t, values[i]));
  return Buffer.from(out);
}

/** Reads what `sig` says from `buf`. A variant comes as its value, a dictionary as a Map. */
export function unpack(sig, buf, little = true) {
  let at = 0;
  const pad = (n) => (at = Math.ceil(at / n) * n);
  const take = (n) => {
    if (n > buf.length - at) throw new Error('a message shorter than it says');
    at += n;
    return at - n;
  };
  const uint = (bytes) => {
    pad(bytes);
    const from = take(bytes);
    if (bytes === 1) return buf[from];
    if (bytes === 2) return little ? buf.readUInt16LE(from) : buf.readUInt16BE(from);
    if (bytes === 4) return little ? buf.readUInt32LE(from) : buf.readUInt32BE(from);
    return little ? buf.readBigUInt64LE(from) : buf.readBigUInt64BE(from);
  };
  const text = (n) => {
    const from = take(n + 1);
    return buf.toString('utf8', from, from + n);
  };
  const one = (type, depth) => {
    if (depth > DEPTH_MAX) throw new Error('a value nested too deep');
    switch (type[0]) {
      case 'y': return uint(1);
      case 'b': return uint(4) === 1;
      case 'n': return (uint(2) << 16) >> 16;
      case 'q': return uint(2);
      case 'i': return uint(4) | 0;
      case 'u': return uint(4);
      case 'x': return BigInt.asIntN(64, uint(8));
      case 't': return uint(8);
      case 'd': {
        pad(8);
        const from = take(8);
        return little ? buf.readDoubleLE(from) : buf.readDoubleBE(from);
      }
      case 's':
      case 'o': return text(uint(4));
      case 'g': return text(uint(1));
      case 'v': {
        const of = text(uint(1));
        if (first(of) !== of) throw new Error('a variant of more than one type');
        return one(of, depth + 1);
      }
      case 'a': {
        const size = uint(4);
        const of = type.slice(1);
        pad(ALIGN[of[0]]);
        const end = at + size;
        if (end > buf.length) throw new Error('a list longer than its message');
        const list = [];
        while (at < end) list.push(one(of, depth + 1));
        if (at !== end) throw new Error('a list that ends within an entry');
        return of[0] === '{' ? new Map(list) : list;
      }
      default: {
        pad(8);
        return types(type.slice(1, -1)).map((t) => one(t, depth + 1));
      }
    }
  };
  return types(sig).map((t) => one(t, 0));
}

/** The fields of a message's header by their number, and what each is. */
const FIELDS = { path: [1, 'o'], interface: [2, 's'], member: [3, 's'], error: [4, 's'], reply: [5, 'u'], to: [6, 's'], sender: [7, 's'], signature: [8, 'g'] };
const NAMES = Object.fromEntries(Object.entries(FIELDS).map(([name, [n]]) => [n, name]));
const [CALL, RETURN, ERROR, SIGNAL] = [1, 2, 3, 4];

/** No program is to be started for a call that asks one that may not run. */
const NO_AUTO_START = 2;

/** A message as it goes over the bus: `fields` by the names above. */
export function message(type, serial, fields, sig = '', body = [], flags = 0) {
  const packed = sig ? pack(sig, body) : Buffer.alloc(0);
  const list = Object.entries({ ...fields, ...(sig ? { signature: sig } : {}) }).map(([name, v]) => [FIELDS[name][0], [FIELDS[name][1], v]]);
  const head = pack('yyyyuua(yv)', [0x6c, type, flags, 1, packed.length, serial, list]);
  return Buffer.concat([head, Buffer.alloc((8 - (head.length % 8)) % 8), packed]);
}

/** The message `buf` begins with, and its length; null while it is not all there. */
export function parse(buf) {
  if (buf.length < 16) return null;
  if (buf[0] !== 0x6c && buf[0] !== 0x42) throw new Error('no message');
  const little = buf[0] === 0x6c;
  const u32 = (at) => (little ? buf.readUInt32LE(at) : buf.readUInt32BE(at));
  const head = Math.ceil((16 + u32(12)) / 8) * 8;
  const length = head + u32(4);
  if (length > MESSAGE_MAX) throw new Error('a message too long');
  if (buf.length < length) return null;
  const fields = unpack('yyyyuua(yv)', buf.subarray(0, head), little)[6];
  const m = { type: buf[1], length };
  for (const [n, v] of fields) if (NAMES[n]) m[NAMES[n]] = v;
  // Read when it is looked at: most of what a bus says is not for us.
  m.body = () => (m.signature ? unpack(m.signature, buf.subarray(head, length), little) : []);
  return m;
}

/** Where the session bus listens, as `net.connect` takes it; null for none that can be reached so. */
export function busPath(env = process.env) {
  for (const one of (env.DBUS_SESSION_BUS_ADDRESS ?? '').split(';')) {
    const [kind, rest = ''] = one.split(/:(.*)/s);
    if (kind !== 'unix') continue;
    const args = Object.fromEntries(rest.split(',').map((a) => a.split(/=(.*)/s)));
    const plain = (v) => v.replace(/%([0-9a-f]{2})/gi, (_, h) => String.fromCharCode(parseInt(h, 16)));
    if (args.path) return plain(args.path);
    if (args.abstract) return `\0${plain(args.abstract)}`;
  }
  return !env.DBUS_SESSION_BUS_ADDRESS && env.XDG_RUNTIME_DIR ? path.join(env.XDG_RUNTIME_DIR, 'bus') : null;
}

/**
 * Connects to the session bus. `heard` gets each signal in the order they come, `ended` is called
 * once when the connection is over, whoever ended it. `call(to, path, interface, member, signature,
 * body)` resolves to what the answer holds, or rejects with the name of its error. Nothing here is
 * waited for longer than `patience`: a bus that takes the connection and is silent is no bus.
 */
export async function connect({ heard = () => {}, ended = () => {}, env = process.env, patience = ANSWER_MS } = {}) {
  const where = busPath(env);
  if (!where) throw new Error('no session bus');
  const socket = net.connect(where);
  const waiting = new Map();
  let serial = 0;
  let over = false;
  const end = (why) => {
    if (over) return;
    over = true;
    socket.destroy();
    for (const { no, timer } of waiting.values()) clearTimeout(timer), no(new Error(why));
    waiting.clear();
    ended(why);
  };
  const call = (to, at, iface, member, sig = '', body = [], flags = 0) =>
    new Promise((yes, no) => {
      if (over) return no(new Error('the bus is gone'));
      const id = ++serial;
      waiting.set(id, { yes, no, timer: setTimeout(() => (waiting.delete(id), no(new Error('no answer'))), patience) });
      socket.write(message(CALL, id, { path: at, interface: iface, member, to }, sig, body, flags));
    });

  let rest = Buffer.alloc(0);
  const read = () => {
    for (let m; !over && (m = parse(rest)); ) {
      rest = rest.subarray(m.length);
      if (m.type === SIGNAL) heard(m);
      else if (m.type === RETURN || m.type === ERROR) {
        const asked = waiting.get(m.reply);
        if (!asked) continue;
        // Read first: what cannot be read ends the connection, and with it this call too.
        const answer = m.type === RETURN ? m.body() : null;
        waiting.delete(m.reply);
        clearTimeout(asked.timer);
        if (answer) asked.yes(answer);
        else asked.no(new Error(String(m.error ?? 'refused')));
      }
    }
  };
  // Who we are the bus sees from the socket; it is only told to look.
  const late = setTimeout(() => end('the bus does not answer'), patience);
  await new Promise((yes, no) => {
    let open = false;
    socket.on('connect', () => socket.write(`\0AUTH EXTERNAL ${Buffer.from(String(process.getuid())).toString('hex')}\r\n`));
    socket.on('data', (part) => {
      rest = Buffer.concat([rest, part]);
      try {
        if (open) return read();
        const line = rest.indexOf('\r\n');
        if (line < 0 && rest.length < 1024) return;
        if (line < 0 || !rest.subarray(0, line).toString('latin1').startsWith('OK ')) throw new Error('the bus refused');
        rest = rest.subarray(line + 2);
        open = true;
        socket.write('BEGIN\r\n');
        read();
        yes();
      } catch (e) {
        no(e);
        end(e.message);
      }
    });
    socket.on('error', (e) => (no(e), end(e.message)));
    socket.on('close', () => (no(new Error('closed')), end('closed')));
  }).finally(() => clearTimeout(late));
  const BUS = 'org.freedesktop.DBus';
  const bus = {
    call,
    close: () => end('closed'),
    /** Asks the bus for the signals a rule describes. */
    match: (rule) => call(BUS, '/org/freedesktop/DBus', BUS, 'AddMatch', 's', [rule]),
    /** Asks a program for something only if it runs already: a bus would start it otherwise. */
    askRunning: (to, at, iface, member) => call(to, at, iface, member, '', [], NO_AUTO_START),
    ownerOf: async (name) => (await call(BUS, '/org/freedesktop/DBus', BUS, 'GetNameOwner', 's', [name]))[0],
  };
  try {
    await call(BUS, '/org/freedesktop/DBus', BUS, 'Hello');
  } catch (e) {
    // Nobody but us holds the connection yet.
    end('refused');
    throw e;
  }
  return bus;
}
