// The thread the encrypted channels of one server live on, for as long as one connection lasts.
//
// A browser may have several windows open on the same server, and together they are one device: one
// state, one place in each group. So one of them leads, the one that holds the lock: it has the
// module and the storage. The others ask it over a channel between the windows and are told what it
// tells its own page. When it goes, its lock falls to the next, which reads what was stored and goes
// on; what was asked and not answered it does itself.
import { Desk, type Ask, type Said } from './desk.ts';
import { MlsModule } from './module.ts';
import { openShelf, shelfName } from './shelf.ts';
import { ed25519 } from '@noble/curves/ed25519.js';

export type ToWorker =
  | { t: 'open'; module: WebAssembly.Module; server: string; user: string; secret: string; kind: string }
  | { t: 'frame'; frame: { t: string } & Record<string, unknown> }
  | { t: 'ask'; n: number; ask: Ask };
export type FromWorker = Said | { t: 'answer'; n: number; ok?: unknown; no?: string } | { t: 'over'; why: 'storage' | 'ended'; message: string };

type Between =
  | { k: 'lead'; by: string; key: string; to?: string }
  | { k: 'who'; from: string }
  | { k: 'said'; said: Said; to?: string }
  | { k: 'ask'; from: string; n: number; ask: Ask }
  | { k: 'frame'; frame: { t: string } }
  | { k: 'answer'; to: string; n: number; ok?: unknown; no?: string };

/** What the server may say to only one of a device's connections, and what is as true a little later. */
const PASSED_ON = ['mls_due', 'mls_welcome', 'mls_bad', 'mls_commit'];

const say = (m: FromWorker) => (self as unknown as { postMessage(m: FromWorker): void }).postMessage(m);
const me = Array.from(crypto.getRandomValues(new Uint8Array(8)), (b) => b.toString(16).padStart(2, '0')).join('');

let desk: Desk | null = null;
let between: BroadcastChannel;
/** The device's key, once this page has said to the server that it is that one. */
let greeted = '';
/** The window that leads, once it was heard of: what is asked goes to it, and to each once. */
let leader = '';
const waiting = new Map<number, Ask>();
const pass = (m: Between) => between.postMessage(m);

function over(e: unknown): void {
  const message = e instanceof Error ? e.message : String(e);
  say({ t: 'over', why: e instanceof Error && e.name === 'StorageError' ? 'storage' : 'ended', message });
}

/** What the desk can be asked beside what the module answers. */
function done(on: Desk, ask: Ask): Promise<unknown> {
  if (ask.f === 'renew') return on.renew();
  if (ask.f === 'note') return on.note(ask.channel as string, ask.name as string);
  if (ask.f === 'accept') return on.accept(ask.channel as string, ask.shown as string[]);
  if (ask.f === 'ended') return on.ended(ask.channel as string, ask.ts as number);
  return on.ask(ask);
}

async function answer(on: Desk, n: number, ask: Ask, to?: string): Promise<void> {
  let said: { ok?: unknown; no?: string };
  try {
    said = { ok: await done(on, ask) };
  } catch (e) {
    said = { no: e instanceof Error ? e.message : String(e) };
  }
  if (to) pass({ k: 'answer', to, n, ...said });
  else if (waiting.delete(n)) say({ t: 'answer', n, ...said });
  if (on.over && ask.f !== 'renew') over(on.over);
}

async function lead(o: Extract<ToWorker, { t: 'open' }>): Promise<void> {
  const secret = Uint8Array.from(o.secret.match(/../g) ?? [], (b) => parseInt(b, 16));
  const sign = (text: string) => Array.from(ed25519.sign(new TextEncoder().encode(text), secret), (b) => b.toString(16).padStart(2, '0')).join('');
  const tell = (said: Said) => {
    say(said);
    // What is to be sent goes out over this page's connection, and once.
    if (said.t === 'device') pass({ k: 'lead', by: me, key: said.key });
    else if (said.t !== 'send') pass({ k: 'said', said });
  };
  const on = new Desk(() => new MlsModule(o.module, sign), { server: o.server, user: o.user, kind: o.kind }, await openShelf(o.server, o.user, o.secret), tell);
  desk = on;
  await on.start();
  for (const [n, ask] of waiting) void answer(on, n, ask);
}

function heard(m: Between): void {
  if (desk) {
    if (m.k === 'who') for (const said of desk.state()) pass(said.t === 'device' ? { k: 'lead', by: me, key: said.key, to: m.from } : { k: 'said', said, to: m.from });
    else if (m.k === 'ask') void answer(desk, m.n, m.ask, m.from);
    else if (m.k === 'frame') void desk.frame(m.frame).catch(() => {});
    return;
  }
  if ('to' in m && m.to && m.to !== me) return;
  if (m.k === 'lead') {
    if (leader === m.by) return;
    leader = m.by;
    say({ t: 'device', key: m.key });
    if (greeted !== m.key) say({ t: 'send', frame: { t: 'mls_hello', key: m.key } });
    greeted = m.key;
    for (const [n, ask] of waiting) pass({ k: 'ask', from: me, n, ask });
  } else if (m.k === 'said') say(m.said);
  else if (m.k === 'answer' && waiting.delete(m.n)) say({ t: 'answer', n: m.n, ...('no' in m ? { no: m.no } : { ok: m.ok }) });
}

onmessage = (e: MessageEvent<ToWorker>) => {
  const m = e.data;
  if (m.t === 'open') {
    const name = shelfName(m.server, m.user);
    between = new BroadcastChannel(name);
    between.onmessage = (e: MessageEvent<Between>) => heard(e.data);
    // Held until this thread ends, which lets go of it whatever ended it.
    navigator.locks.request(name, () => lead(m).then(() => new Promise(() => {}))).catch(over);
    pass({ k: 'who', from: me });
  } else if (m.t === 'ask') {
    waiting.set(m.n, m.ask);
    if (desk) void answer(desk, m.n, m.ask);
    else if (leader) pass({ k: 'ask', from: me, n: m.n, ask: m.ask });
  } else if (desk) {
    const on = desk;
    void on.frame(m.frame as { t: string }).catch(() => on.over && over(on.over));
  } else if (PASSED_ON.includes(m.frame.t)) pass({ k: 'frame', frame: m.frame });
};
