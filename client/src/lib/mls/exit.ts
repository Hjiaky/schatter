// The last look at whatever leaves this client for an encrypted channel, by whoever made it
// (docs/design/channel-encryption.md, §4.6): the same rule as mls/src/exit.rs, and held to it by
// mls/tests/vectors/exit.json. It stands here and not in the module, because it has to hold on a
// server that says it has no such channels, and there the module is never loaded.
//
// The id alone decides, never what a server says of the channel.
import { SEALED_SIZES, fromBase64, object, toBase64 } from '../dm.ts';

type Obj = Record<string, unknown>;

/** The form of what is sealed in a channel (`enc` in a message's `meta`): `proto::CHANNEL_ENC`. */
export const CHANNEL_ENC = 2;
/** Bytes a seal adds: its nonce and its tag. */
const SEAL_LEN = 40;
const MSG_ID = /^[0-9A-Za-z]{16,40}$/;

/** Whether `id` is that of an encrypted channel: 32 hex digits, which no other channel has. */
export const isEncrypted = (id: unknown): boolean => typeof id === 'string' && /^[0-9a-f]{32}$/.test(id);

/** What may name such a channel, each with all the fields it has, and carries nothing that was written. */
const BARE: Record<string, string[]> = {
  acl_get: ['channel'],
  delete: ['channel', 'id', 'ts', 'sig'],
  history: ['channel', 'before', 'after', 'around', 'limit'],
  messages_get: ['channel', 'ids'],
  mls_bad: ['channel', 'generation', 'epoch', 'hash'],
  mls_commit: ['channel', 'generation', 'epoch', 'commit', 'info', 'welcome', 'act'],
  mls_group: ['channel'],
  mls_log: ['channel', 'generation', 'epoch'],
  mls_packages: ['channel', 'users'],
  mls_restart: ['channel', 'generation', 'state', 'sig', 'act'],
  notify_set: ['scope', 'level'],
  react: ['channel', 'id', 'emoji', 'on', 'ts', 'sig'],
  read: ['channel', 'seq'],
};
/** The fields of what goes only sealed, and of an action: one that makes a channel has the state of its group beside it. */
const SEALED = ['channel', 'id', 'ts', 'ttl', 'content', 'meta', 'sig'];
const ACT = ['user', 'id', 'ts', 'act', 'sig', 'state'];
/** Actions that may. */
const ACTS = new Set(['acl_set', 'channel_create', 'channel_delete', 'channel_update']);
/** Kinds whose `id` is that of something else: a message, an action, a file. Of every other kind it may be a channel's. */
const OWN_ID = new Set([
  'act', 'case_drop', 'case_wear', 'delete', 'edit', 'eph', 'eph_cancel', 'eph_piece', 'file_begin', 'file_cancel', 'poke', 'react',
  'reactions_get', 'send', 'sound_delete', 'sound_update', 'table_join', 'table_leave', 'table_send',
]);
/** Fields that hold something else, which may look like a channel's id all the same. Any field that is not here counts. */
const OTHER = new Set([
  'call', 'claim', 'code', 'content', 'data', 'file', 'host', 'ids', 'invite', 'key', 'meta', 'name', 'nonce', 're', 'reason', 'sdp', 'sig',
  'text', 'title', 'topic',
]);

const isObj = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v);
/** Whether something in `map`, which is of the kind `kind`, is the id of an encrypted channel. */
const names = (kind: string, map: Obj): boolean => Object.entries(map).some(([key, value]) => isEncrypted(key) || isNamed(value, key === 'id' ? OWN_ID.has(kind) : OTHER.has(key)));
/** In a field that holds something `other`: that goes for a text and a list of them, not for what has fields of its own. */
const isNamed = (v: unknown, other: boolean): boolean => (Array.isArray(v) ? v.some((x) => isNamed(x, other)) : isObj(v) ? names('', v) : !other && isEncrypted(v));
/** Whether `map` has no field but these and its kind: another would carry out what nobody looked at. */
const only = (map: Obj, fields: string[]): boolean => Object.keys(map).every((k) => k === 't' || fields.includes(k));

/** A stretch of a channel's life: the group's generation, and its epoch. They rise together. */
export interface At {
  generation: number;
  epoch: number;
}
/** Less than 0 where `a` is before `b`. */
export const compareAt = (a: At, b: At): number => a.generation - b.generation || a.epoch - b.epoch;

/** What stands outside of a sealed message; null for anything that is none, or has more beside it. */
export function readOuter(meta: unknown): { at: At; of?: At } | null {
  const m = typeof meta === 'string' ? object(meta) : null;
  if (!m || m.enc !== CHANNEL_ENC || Object.keys(m).some((k) => !['enc', 'ep', 'g', 'k', 'oep', 'og', 're'].includes(k))) return null;
  if (typeof m.k !== 'string' || !/^[0-9a-f]{32}$/.test(m.k)) return null;
  if (m.re !== undefined && !(typeof m.re === 'string' && MSG_ID.test(m.re))) return null;
  const whole = (v: unknown, most = Number.MAX_SAFE_INTEGER) => Number.isSafeInteger(v) && (v as number) >= 0 && (v as number) <= most;
  const at = (g: unknown, ep: unknown): At | null => (whole(g, 0xffff_ffff) && whole(ep) ? { generation: g as number, epoch: ep as number } : null);
  const now = at(m.g, m.ep);
  if (!now) return null;
  if (m.og === undefined && m.oep === undefined) return { at: now };
  const of = at(m.og, m.oep);
  return of && compareAt(of, now) <= 0 ? { at: now, of } : null;
}

/** Whether the content is what a seal can be, beside nothing but what may stand outside. */
function isSealed(frame: Obj, edit: boolean): boolean {
  const outer = readOuter(frame.meta);
  if (!outer || (outer.of !== undefined) !== edit || typeof frame.content !== 'string') return false;
  try {
    const bytes = fromBase64(frame.content);
    return SEALED_SIZES.includes(bytes.length - SEAL_LEN) && toBase64(bytes) === frame.content;
  } catch {
    return false;
  }
}

/** Made as an encrypted one, or its id would be a promise nobody keeps. */
const actMay = (act: unknown): boolean => isObj(act) && ACTS.has(act.k as string) && (act.k !== 'channel_create' || act.enc === CHANNEL_ENC);

/** Whether `frame`, as it would be sent, may go. */
export function mayLeave(frame: unknown): boolean {
  if (!isObj(frame)) return !isNamed(frame, false);
  const kind = typeof frame.t === 'string' ? frame.t : '';
  const named = names(kind, frame);
  if (kind === 'act' || Object.hasOwn(frame, 'act')) {
    // Signed as text: read as what it says.
    const around = isObj(frame.act) ? frame.act : kind === 'act' ? frame : null;
    const text = isObj(frame.act) ? frame.act.act : frame.act;
    let act: unknown;
    try {
      act = JSON.parse(typeof text === 'string' ? text : '');
    } catch {
      // Nobody takes what does not read, and nobody can say what is in it.
      return false;
    }
    const about = isObj(act) ? names(typeof act.k === 'string' ? act.k : '', act) : isNamed(act, false);
    if ((about || named) && !(actMay(act) && around && only(around, ACT))) return false;
  }
  if (kind === 'act' || !named) return true;
  if (kind === 'send' || kind === 'eph') return only(frame, SEALED) && isSealed(frame, false);
  if (kind === 'edit') return only(frame, SEALED) && isSealed(frame, true);
  return Object.hasOwn(BARE, kind) && only(frame, BARE[kind]);
}
