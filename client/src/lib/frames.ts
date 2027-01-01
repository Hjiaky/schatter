// What a server sends, read as from a server that lies (fix-10: R16-4, R11-3, R16-12, R17-5).
//
// A frame is JSON from somewhere else. Before any of it is used it is read here into the shape
// `protocol.ts` names: every field of the right type, ids in the form the server makes them,
// times in range, no line breaks where a signed string has fields, names held to the server's
// own rules, and every list to an end. A frame that does not read is dropped whole; a list in it
// keeps what reads and leaves out the rest, so one bad member does not cost the whole member list.
// Frames whose fields the connection already reads strictly where it uses them (`eph`,
// `eph_piece`, `poke`, `table`, `table_data`, `cases`, `case_opened`, `case_crafted`, `reactions`)
// are only held to their outer form here.
import { isLayer } from './layers';
import { isEncrypted } from './mls/exit';
import { MAX_STILL_TEXT } from './still';
import {
  HISTORY_PAGE,
  MAX_CHANNEL_NAME_LEN,
  MAX_NAME_LEN,
  nameProblem,
  screenTitleOk,
  type AuditEntry,
  type Ban,
  type Channel,
  type ChannelKind,
  type Dm,
  type Ephemeral,
  type FileEntry,
  type FileRef,
  type Group,
  type InviteInfo,
  type Member,
  type MemberInfo,
  type MemberName,
  type Message,
  type NotifyLevel,
  type OwnDevice,
  type Perm,
  type Presence,
  type Role,
  type ServerInfo,
  type ServerMsg,
  type SignedAct,
  type Sound,
  type Soundboard,
  type VoiceLink,
  type VoiceState,
} from './protocol';

type Obj = Record<string, unknown>;

/** Unix ms, as `proto::MAX_TIME_MS` holds them. */
export const MAX_TIME_MS = 8_640_000_000_000_000;
/** A user's id: their Ed25519 key, lower-case hex. */
export const USER_ID = /^[0-9a-f]{64}$/;
export const SIG = /^[0-9a-f]{128}$/;
/** A channel's id, as servers make them (`random_hex`, and the 24 digits of a conversation). */
export const CHANNEL_ID = /^[0-9a-f]{1,64}$/;
/** An id a client chose for a message, an action or an upload: `proto::valid_id`. */
export const MSG_ID = /^[0-9A-Za-z]{16,40}$/;
/** Any other id or code a server names (groups, sounds, files, invites, audit entries): one short line. */
const SHORT = /^[0-9A-Za-z_.:-]{1,64}$/;
const HASH = /^[0-9a-f]{64}$/;
/** The longest description a server's offer or answer may be: the core's and voice.svelte.ts's `MAX_SDP`. */
const MAX_SDP = 512 * 1024;
const COLOR = /^#[0-9a-fA-F]{6}$/;

/** Characters of a message's text or `meta` this client takes at most: far above what a server allows. */
export const MAX_TEXT = 64 * 1024;
/** Elements of a list in one frame, where the frame itself says nothing smaller. */
const MAX_LIST = 5000;
/** Messages one `history` or `messages` frame is read for: more than one page is not asked for. */
export const MAX_PAGE = 4 * HISTORY_PAGE;

const ROLES: Role[] = ['member', 'regular', 'mod', 'admin', 'owner'];
const KINDS: ChannelKind[] = ['text', 'voice', 'dm'];
const PERMS: Perm[] = ['view', 'send', 'react', 'mention_everyone', 'manage_messages', 'speak', 'share', 'attach'];
const LEVELS: NotifyLevel[] = ['all', 'mentions', 'none'];

const isObj = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v);
const str = (v: unknown, max: number): string | undefined => (typeof v === 'string' && v.length <= max ? v : undefined);
/** What a join of ours was called. A name we cannot have given is one all the same: that of another call. */
const callOf = (f: Obj): string | undefined =>
  f.call === undefined || f.call === null ? undefined : typeof f.call === 'string' && /^[0-9A-Za-z]{16,40}$/.test(f.call) ? f.call : '';
/** One line: no line break, as every field of a signed string but its last has to be. */
const line = (v: unknown, max: number): string | undefined => {
  const s = str(v, max);
  return s !== undefined && !/[\n\r]/.test(s) ? s : undefined;
};
const id = (v: unknown, form: RegExp): string | undefined => (typeof v === 'string' && form.test(v) ? v : undefined);
const int = (v: unknown, min = 0, max = Number.MAX_SAFE_INTEGER): number | undefined =>
  Number.isSafeInteger(v) && (v as number) >= min && (v as number) <= max ? (v as number) : undefined;
const time = (v: unknown): number | undefined => int(v, 0, MAX_TIME_MS);
const num = (v: unknown): number | undefined => (typeof v === 'number' && Number.isFinite(v) ? v : undefined);
const bool = (v: unknown): boolean | undefined => (typeof v === 'boolean' ? v : undefined);
/** An optional field: absent or null stays absent; present, it has to read. */
const opt = <T>(v: unknown, read: (v: unknown) => T | undefined): { ok: boolean; value?: T } => {
  if (v === undefined || v === null) return { ok: true };
  const value = read(v);
  return value === undefined ? { ok: false } : { ok: true, value };
};
/** What of a list reads, the first `max` of it; undefined where it is no list. */
const layerOf = (v: unknown) => (isLayer(v) ? v : undefined);
const list = <T>(v: unknown, read: (v: unknown) => T | undefined, max = MAX_LIST): T[] | undefined => {
  if (!Array.isArray(v)) return undefined;
  const out: T[] = [];
  for (const x of v.slice(0, max)) {
    const r = read(x);
    if (r !== undefined) out.push(r);
  }
  return out;
};
const userId = (v: unknown) => id(v, USER_ID);
const channelId = (v: unknown) => id(v, CHANNEL_ID);
const msgId = (v: unknown) => id(v, MSG_ID);
const shortId = (v: unknown) => id(v, SHORT);
const role = (v: unknown): Role | undefined => (ROLES.includes(v as Role) ? (v as Role) : undefined);

/** A name as the server would have taken it; else what to show instead. */
export function readName(v: unknown, max: number, instead: string): string {
  return typeof v === 'string' && v.length <= 4 * max && nameProblem(v, max) === null ? v.trim() : instead;
}
const shortOf = (s: string) => `${s.slice(0, 8)}…`;

/** Lengths the server says it holds names to, or the protocol's own; never below those. */
export interface NameLimits {
  name: number;
  channel: number;
  server: number;
}
export const NAME_LIMITS: NameLimits = { name: MAX_NAME_LEN, channel: MAX_CHANNEL_NAME_LEN, server: 48 };
function limitsOf(info: ServerInfo | null | undefined): NameLimits {
  const l = info?.limits as Obj | undefined;
  const told = (v: unknown, or: number) => Math.max(or, int(v, 1, 1000) ?? or);
  return { name: told(l?.name, NAME_LIMITS.name), channel: told(l?.channel_name, NAME_LIMITS.channel), server: told(l?.server_name, NAME_LIMITS.server) };
}

export function readServerInfo(v: unknown): ServerInfo | undefined {
  if (!isObj(v)) return undefined;
  const sid = userId(v.id);
  const version = line(v.version, 64);
  if (!sid || version === undefined) return undefined;
  const features = Array.isArray(v.features) ? (list(v.features, (f) => line(f, 64), 256) ?? []) : undefined;
  const limits: Obj = {};
  if (isObj(v.limits)) for (const [k, n] of Object.entries(v.limits)) if (/^[a-z_]{1,32}$/.test(k) && int(n) !== undefined) limits[k] = n;
  const info: ServerInfo = { id: sid, name: '', open: v.open === true, version };
  const build = line(v.build, 128);
  if (build !== undefined) info.build = build;
  if (features) info.features = features;
  if (isObj(v.limits)) info.limits = limits as unknown as ServerInfo['limits'];
  if (typeof v.member_invites === 'boolean') info.member_invites = v.member_invites;
  if (typeof v.guests === 'boolean') info.guests = v.guests;
  const icon = id(v.icon, HASH);
  if (icon) info.icon = icon;
  // Read further where it is used (`desktopOffer`).
  if (isObj(v.desktop)) info.desktop = v.desktop as unknown as ServerInfo['desktop'];
  if (isObj(v.native)) info.native = v.native as unknown as ServerInfo['native'];
  info.name = readName(v.name, limitsOf(info).server, '');
  return info;
}

/** A member, with a name the server would have taken, else the short id. */
export function readMember(v: unknown, limits: NameLimits = NAME_LIMITS): Member | undefined {
  if (!isObj(v)) return undefined;
  const uid = userId(v.id);
  if (!uid) return undefined;
  const m: Member = { id: uid, name: readName(v.name, limits.name, shortOf(uid)), role: role(v.role) ?? 'member', online: v.online === true };
  if (v.gone === true) m.gone = true;
  if (v.bot === true) m.bot = true;
  const until = time(v.muted_until);
  if (until !== undefined) m.muted_until = until;
  const groups = list(v.groups, shortId, 256);
  if (groups) m.groups = groups;
  const avatar = id(v.avatar, HASH);
  if (avatar) m.avatar = avatar;
  // `card` and `skin` are read by `mendMember` (cases.ts), as they come.
  if (v.card !== undefined) m.card = v.card as string;
  if (v.skin !== undefined) m.skin = v.skin as Member['skin'];
  // Whether they signed it is looked at where it is used.
  if (isObj(v.dm_key)) {
    const key = need({ enc: int(v.dm_key.enc, 1, 255)!, ts: time(v.dm_key.ts)!, sig: id(v.dm_key.sig, SIG)! });
    if (key) m.dm_key = key;
  }
  return m;
}

function readMemberName(v: unknown, limits: NameLimits): MemberName | undefined {
  if (!isObj(v)) return undefined;
  const uid = userId(v.id);
  if (!uid) return undefined;
  const m: MemberName = { id: uid, name: readName(v.name, limits.name, shortOf(uid)) };
  if (v.gone === true) m.gone = true;
  if (v.bot === true) m.bot = true;
  return m;
}

export function readChannel(v: unknown, limits: NameLimits = NAME_LIMITS): Channel | undefined {
  if (!isObj(v)) return undefined;
  const cid = channelId(v.id);
  const kind = KINDS.includes(v.kind as ChannelKind) ? (v.kind as ChannelKind) : undefined;
  const position = int(v.position, -1e9, 1e9);
  // Of an encrypted one we are not in, the server says no more than that it is there.
  const last = v.last_seq === undefined && isEncrypted(v.id) ? 0 : int(v.last_seq);
  if (!cid || !kind || position === undefined || last === undefined) return undefined;
  // An encrypted channel is a text channel, whatever a server calls it: no other can be one yet.
  if (isEncrypted(cid) && kind !== 'text') return undefined;
  const c: Channel = { id: cid, name: kind === 'dm' ? '' : readName(v.name, limits.channel, shortOf(cid)), kind, position, last_seq: last };
  const read = opt(v.read_seq, (x) => int(x));
  if (!read.ok) return undefined;
  if (read.value !== undefined) c.read_seq = read.value;
  else if (v.read_seq === null) c.read_seq = null;
  const mentions = int(v.mentions);
  if (mentions !== undefined) c.mentions = mentions;
  const topic = str(v.topic, 4 * 1024);
  if (topic !== undefined) c.topic = topic;
  if (v.can !== undefined) {
    const can = list(v.can, (p) => (PERMS.includes(p as Perm) ? (p as Perm) : undefined), 32);
    if (!can) return undefined;
    c.can = can;
  }
  if (v.restricted === true) c.restricted = true;
  if (v.guests === true) c.guests = true;
  const peer = userId(v.peer);
  if (peer) c.peer = peer;
  const archived = int(v.archived);
  if (archived !== undefined) c.archived = archived;
  return c;
}

export function readDm(v: unknown): Dm | undefined {
  if (!isObj(v)) return undefined;
  const channel = channelId(v.channel);
  const peer = userId(v.peer);
  const last = int(v.last_seq);
  const read = opt(v.read_seq, (x) => int(x));
  if (!channel || !peer || last === undefined || !read.ok) return undefined;
  const dm: Dm = { channel, peer, last_seq: last, read_seq: read.value ?? null };
  const archived = int(v.archived);
  if (archived !== undefined) dm.archived = archived;
  return dm;
}

function readGroup(v: unknown, limits: NameLimits): Group | undefined {
  if (!isObj(v)) return undefined;
  const gid = shortId(v.id);
  if (!gid) return undefined;
  // A colour goes into a style: only `#rrggbb`, what the server's `check_color` takes.
  return { id: gid, name: readName(v.name, limits.name, shortOf(gid)), color: id(v.color, COLOR) ?? null };
}

function readSound(v: unknown, limits: NameLimits): Sound | undefined {
  if (!isObj(v)) return undefined;
  const sid = shortId(v.id);
  const r = role(v.role);
  const file = id(v.file, HASH) ?? shortId(v.file);
  if (!sid || !r || !file) return undefined;
  const s: Sound = { id: sid, name: readName(v.name, limits.name, shortOf(sid)), role: r, file };
  const color = id(v.color, COLOR);
  if (color) s.color = color;
  return s;
}

function readSoundboard(v: unknown, limits: NameLimits): Soundboard | undefined {
  if (!isObj(v) || !isObj(v.slots)) return undefined;
  const slot = (x: unknown) => int(x, 0, 1000);
  const [member, mod, admin] = [slot(v.slots.member), slot(v.slots.mod), slot(v.slots.admin)];
  const sounds = list(v.sounds, (x) => readSound(x, limits), 1000);
  if (member === undefined || mod === undefined || admin === undefined || !sounds) return undefined;
  return { slots: { member, mod, admin }, sounds };
}

export function readVoiceState(v: unknown): VoiceState | undefined {
  if (!isObj(v)) return undefined;
  const user = userId(v.user);
  const channel = v.channel === null ? null : channelId(v.channel);
  if (!user || channel === undefined) return undefined;
  const st: VoiceState = { user, channel, muted: v.muted === true, deafened: v.deafened === true, screen: v.screen === true };
  if (v.gagged === true) st.gagged = true;
  if (v.listen_only === true) st.listen_only = true;
  const viewers = list(v.viewers, userId, 1000);
  if (viewers) st.viewers = viewers;
  // What a share is called is shown beside a name. A title no server takes from a sharer (no
  // text, too long, more than a line, turned around), or of someone who shares nothing, is left
  // out: they are then shown as sharing without one.
  if (st.screen && channel !== null && screenTitleOk(v.title)) st.title = v.title;
  if (v.camera === true && channel !== null) {
    st.camera = true;
    const watch = list(v.camera_viewers, userId, 1000);
    if (watch) st.camera_viewers = watch;
  }
  return st;
}

function readFileRef(v: unknown): FileRef | undefined {
  if (!isObj(v)) return undefined;
  const fid = shortId(v.id);
  const h = id(v.h, HASH);
  const n = line(v.n, 1024);
  return fid && h && n !== undefined ? { id: fid, h, n } : undefined;
}

function readFileEntry(v: unknown): FileEntry | undefined {
  if (!isObj(v)) return undefined;
  const fid = shortId(v.id);
  const folder = line(v.folder, 4096);
  const name = line(v.name, 1024);
  const hash = id(v.hash, HASH);
  const size = int(v.size);
  const mime = line(v.mime, 256);
  const uploader = userId(v.uploader);
  const ts = time(v.ts);
  const msg = msgId(v.msg);
  if (!fid || folder === undefined || name === undefined || !hash || size === undefined || mime === undefined || !uploader || ts === undefined || !msg) {
    return undefined;
  }
  const e: FileEntry = { id: fid, folder, name, hash, size, mime, uploader, ts, msg };
  const thumb = id(v.thumb, HASH);
  if (thumb) e.thumb = thumb;
  return e;
}

/** A file in the list of all channels: one that does not say which channel it is in is left out. */
function readPlacedFile(v: unknown): FileEntry | undefined {
  const e = readFileEntry(v);
  const channel = isObj(v) ? channelId(v.channel) : undefined;
  return e && channel ? { ...e, channel } : undefined;
}

/**
 * A message, held to what its author's signature can cover: ids the server would have taken,
 * times in range, and one-line fields. A message that does not read is left out; one whose
 * signature does not hold reads, and is shown as not verified.
 */
export function readMessage(v: unknown): Message | undefined {
  if (!isObj(v)) return undefined;
  const seq = int(v.seq);
  const mid = msgId(v.id);
  const channel = channelId(v.channel);
  const author = userId(v.author);
  const content = str(v.content, MAX_TEXT);
  const ts = time(v.ts);
  const at = time(v.at);
  const sig = line(v.sig, 256);
  if (seq === undefined || !mid || !channel || !author || content === undefined || ts === undefined || at === undefined || sig === undefined) {
    return undefined;
  }
  const m: Message = { seq, id: mid, channel, author, content, ts, at, sig };
  const meta = opt(v.meta, (x) => line(x, MAX_TEXT));
  if (!meta.ok) return undefined;
  if (meta.value !== undefined) m.meta = meta.value;
  if (v.edit !== undefined && v.edit !== null) {
    const edit = readEdit(v.edit);
    if (!edit) return undefined;
    m.edit = edit;
  }
  if (v.reactions !== undefined) {
    // The server's count: an emoji of at most 64 characters, a whole number, at most 20 of them.
    const seen = new Set<string>();
    m.reactions = (list(v.reactions, (r) => {
      if (!isObj(r)) return undefined;
      const e = str(r.e, 64);
      const n = int(r.n, 1, 1_000_000);
      if (!e || n === undefined || seen.has(e)) return undefined;
      seen.add(e);
      return { e, n, me: r.me === true };
    }) ?? []).slice(0, 20);
  }
  if (v.ping === true) m.ping = true;
  if (v.files !== undefined) m.files = list(v.files, readFileRef, 64) ?? [];
  return m;
}

function readEdit(v: unknown): { ts: number; sig: string } | undefined {
  if (!isObj(v)) return undefined;
  const ts = time(v.ts);
  const sig = line(v.sig, 256);
  return ts !== undefined && sig !== undefined ? { ts, sig } : undefined;
}

function readPresence(v: unknown): Presence | undefined {
  if (!isObj(v)) return undefined;
  const user = userId(v.user);
  const joined = time(v.joined_at);
  const devices = int(v.devices, 0, 1_000_000);
  if (!user || joined === undefined || devices === undefined) return undefined;
  const p: Presence = { user, joined_at: joined, devices };
  const since = time(v.online_since);
  if (since !== undefined) p.online_since = since;
  const active = time(v.active_at);
  if (active !== undefined) p.active_at = active;
  if (isObj(v.voice)) {
    const x = v.voice;
    const link = { since: time(x.since), bytes_up: int(x.bytes_up), bytes_down: int(x.bytes_down), rate_up: int(x.rate_up), rate_down: int(x.rate_down) };
    if (Object.values(link).every((n) => n !== undefined)) {
      const voice = link as VoiceLink;
      for (const k of ['rtt', 'loss_up', 'loss_down'] as const) {
        const n = num(x[k]);
        if (n !== undefined && n >= 0) voice[k] = n;
      }
      p.voice = voice;
    }
  }
  return p;
}

function readMemberInfo(v: unknown, limits: NameLimits): MemberInfo | undefined {
  if (!isObj(v)) return undefined;
  const user = userId(v.user);
  const joined = time(v.joined_at);
  const status = line(v.status, 64);
  if (!user || joined === undefined || status === undefined) return undefined;
  return {
    user,
    name: readName(v.name, limits.name, shortOf(user)),
    status,
    joined_at: joined,
    invite: line(v.invite, 64) ?? null,
    invited_by: userId(v.invited_by) ?? null,
  };
}

function readInvite(v: unknown): InviteInfo | undefined {
  if (!isObj(v)) return undefined;
  const code = shortId(v.code);
  const by = userId(v.created_by);
  const at = time(v.created_at);
  const uses = int(v.uses);
  if (!code || !by || at === undefined || uses === undefined) return undefined;
  return { code, created_by: by, created_at: at, uses, max_uses: int(v.max_uses) ?? null, expires_at: time(v.expires_at) ?? null };
}

function readBan(v: unknown, limits: NameLimits): Ban | undefined {
  if (!isObj(v)) return undefined;
  const user = userId(v.user);
  const by = userId(v.by);
  const at = time(v.at);
  if (!user || !by || at === undefined) return undefined;
  const name = typeof v.name === 'string' ? readName(v.name, limits.name, shortOf(user)) : null;
  return { user, name, by, at, until: time(v.until) ?? null, reason: str(v.reason, 4 * 1024) ?? null };
}

/** Devices of one person that are read: a server allows ten. */
const MAX_OWN_DEVICES = 32;

function readDevice(v: unknown): OwnDevice | undefined {
  if (!isObj(v)) return undefined;
  const d = need({ user: userId(v.user)!, key: id(v.key, HASH)!, kind: id(v.kind, /^[a-z]{1,16}$/)!, ts: time(v.ts)!, sig: id(v.sig, SIG)! });
  const seen = time(v.seen);
  // `package` is for the module.
  const out = d && { ...d, ...(typeof v.package === 'string' ? { package: v.package } : {}) };
  return !out ? undefined : seen === undefined ? out : { ...out, seen };
}

function readAct(v: unknown): SignedAct | undefined {
  if (!isObj(v)) return undefined;
  return need({ user: userId(v.user)!, id: msgId(v.id)!, ts: time(v.ts)!, act: line(v.act, MAX_TEXT)!, sig: id(v.sig, SIG)! }) ?? undefined;
}

function readAudit(v: unknown): AuditEntry | undefined {
  if (!isObj(v)) return undefined;
  const seq = int(v.seq);
  const aid = shortId(v.id);
  const actor = userId(v.actor);
  const ts = time(v.ts);
  const at = time(v.at);
  const act = line(v.act, MAX_TEXT);
  const sig = v.sig === null || v.sig === undefined ? null : line(v.sig, 256);
  if (seq === undefined || !aid || !actor || ts === undefined || at === undefined || act === undefined || sig === undefined) return undefined;
  return { seq, id: aid, actor, ts, at, act, sig };
}

function readLists(v: unknown): Partial<Record<Perm, string[]>> | undefined {
  if (!isObj(v)) return undefined;
  const out: Partial<Record<Perm, string[]>> = {};
  for (const p of PERMS) {
    if (v[p] === undefined) continue;
    const subjects = list(v[p], (s) => line(s, 80), 1000);
    if (!subjects) return undefined;
    out[p] = subjects;
  }
  return out;
}

/** Fields of `ready` and of a frame read by its own type, each of which must read. */
const need = <T extends object>(o: T): T | null => (Object.values(o).some((x) => x === undefined) ? null : o);

/**
 * The frame `raw` as this client can use it, or null when it does not read. `info` is what the
 * server said of itself last, for the lengths it holds names to.
 */
export function readFrame(raw: unknown, info: ServerInfo | null = null): ServerMsg | null {
  if (!isObj(raw) || typeof raw.t !== 'string') return null;
  const f = raw;
  const limits = limitsOf(info);
  switch (f.t) {
    case 'challenge': {
      const server = readServerInfo(f.server);
      // The server's nonce is 32 random bytes, as it holds ours to (R11-6).
      return need({ t: 'challenge' as const, v: int(f.v, 0, 1_000_000)!, server: server!, nonce: id(f.nonce, HASH)!, sig: id(f.sig, SIG)! });
    }
    case 'ready': {
      const server = readServerInfo(f.server);
      const lim = limitsOf(server);
      const me = readMember(f.me, lim);
      const channels = list(f.channels, (c) => readChannel(c, lim), 1000);
      const members = list(f.members, (m) => readMember(m, lim), 100_000);
      const voice = list(f.voice, readVoiceState, 10_000);
      if (!server || !me || !channels || !members || !voice) return null;
      const prefs: Record<string, NotifyLevel> = {};
      if (isObj(f.prefs)) {
        for (const [scope, level] of Object.entries(f.prefs).slice(0, 2000)) {
          if ((scope === 'server' || CHANNEL_ID.test(scope)) && LEVELS.includes(level as NotifyLevel)) prefs[scope] = level as NotifyLevel;
        }
      }
      const out: Extract<ServerMsg, { t: 'ready' }> = { t: 'ready', me, server, channels, members, voice, prefs };
      const key = line(f.file_key, 256);
      if (key !== undefined) out.file_key = key;
      out.groups = list(f.groups, (g) => readGroup(g, lim), 1000) ?? [];
      out.dms = list(f.dms, readDm, 10_000) ?? [];
      out.blocked = list(f.blocked, userId, 10_000) ?? [];
      if (typeof f.dm_open === 'boolean') out.dm_open = f.dm_open;
      const board = readSoundboard(f.soundboard, lim);
      if (board) out.soundboard = board;
      if (isObj(f.storage) && int(f.storage.used) !== undefined && int(f.storage.quota) !== undefined) {
        out.storage = { used: f.storage.used as number, quota: f.storage.quota as number };
      }
      out.cases = f.cases;
      out.cases_group = f.cases_group;
      const call = callOf(f);
      if (call !== undefined) out.call = call;
      return out;
    }
    case 'error': {
      const code = line(f.code, 64);
      if (code === undefined) return null;
      const out: Extract<ServerMsg, { t: 'error' }> = { t: 'error', code, message: (str(f.message, 100_000) ?? '').slice(0, 500) };
      const ref = line(f.ref, 128);
      if (ref !== undefined) out.ref = ref;
      const call = callOf(f);
      if (call !== undefined) out.call = call;
      return out;
    }
    case 'message': {
      const m = readMessage(f.m);
      return m ? { t: 'message', m } : null;
    }
    case 'history': {
      const channel = channelId(f.channel);
      const messages = list(f.messages, readMessage, MAX_PAGE);
      if (!channel || !messages) return null;
      return { t: 'history', channel, messages, more: f.more === true, more_after: f.more_after === true };
    }
    case 'messages': {
      const channel = channelId(f.channel);
      const messages = list(f.messages, readMessage, MAX_PAGE);
      const gone = list(f.gone, msgId, MAX_PAGE) ?? [];
      if (!channel || !messages) return null;
      return { t: 'messages', channel, messages, gone };
    }
    case 'edited': {
      const meta = opt(f.meta, (x) => line(x, MAX_TEXT));
      const out = need({ t: 'edited' as const, channel: channelId(f.channel)!, id: msgId(f.id)!, content: str(f.content, MAX_TEXT)!, edit: readEdit(f.edit)! });
      if (!out || !meta.ok) return null;
      return meta.value === undefined ? out : { ...out, meta: meta.value };
    }
    case 'reaction':
      return need({
        t: 'reaction' as const,
        channel: channelId(f.channel)!,
        id: msgId(f.id)!,
        user: userId(f.user)!,
        // The emoji is the last field of what is signed; the server holds it to 64 characters.
        emoji: str(f.emoji, 64)!,
        on: bool(f.on)!,
        ts: time(f.ts)!,
        sig: id(f.sig, SIG)!,
      });
    case 'reactions': {
      const rid = msgId(f.id);
      if (!rid || !Array.isArray(f.items)) return null;
      return { t: 'reactions', id: rid, items: f.items.slice(0, MAX_LIST) };
    }
    case 'deleted': {
      const channel = channelId(f.channel);
      const did = msgId(f.id);
      if (!channel || !did) return null;
      // What makes it signed is checked where it is used; absent, it is not signed.
      return { t: 'deleted', channel, id: did, by: userId(f.by) ?? '', ts: time(f.ts) ?? -1, sig: id(f.sig, SIG) ?? '' };
    }
    case 'purged':
      return need({ t: 'purged' as const, user: userId(f.user)!, since_seq: int(f.since_seq)! });
    case 'read':
      return need({ t: 'read' as const, channel: channelId(f.channel)!, seq: int(f.seq)! });
    case 'notify': {
      const scope = f.scope === 'server' ? 'server' : channelId(f.scope);
      const level = f.level === null || f.level === undefined ? null : LEVELS.includes(f.level as NotifyLevel) ? (f.level as NotifyLevel) : undefined;
      if (!scope || level === undefined) return null;
      return { t: 'notify', scope, level };
    }
    case 'acl': {
      const channel = f.channel === '' ? '' : channelId(f.channel);
      const lists = readLists(f.lists);
      if (channel === undefined || !lists) return null;
      return { t: 'acl', channel, lists };
    }
    case 'dm': {
      const dm = readDm(f.dm);
      return dm ? { t: 'dm', dm } : null;
    }
    case 'dm_settings': {
      const blocked = list(f.blocked, userId, 10_000);
      if (!blocked || typeof f.dm_open !== 'boolean') return null;
      return { t: 'dm_settings', blocked, dm_open: f.dm_open };
    }
    case 'member': {
      const member = readMember(f.member, limits);
      return member ? { t: 'member', member } : null;
    }
    case 'members': {
      const members = list(f.members, (m) => readMemberName(m, limits), 50);
      return members ? { t: 'members', members } : null;
    }
    case 'channel': {
      const channel = readChannel(f.channel, limits);
      return channel ? { t: 'channel', channel } : null;
    }
    case 'channel_deleted':
      return need({ t: 'channel_deleted' as const, id: channelId(f.id)! });
    // Encrypted channels. The module reads these to the last byte (mls/src/wire.rs); here they are
    // held to naming a channel that can be one, and what the page itself uses is read.
    case 'mls_ready': {
      const devices = list(f.devices, readDevice, MAX_OWN_DEVICES);
      return devices && Array.isArray(f.channels) ? { ...f, t: 'mls_ready', devices, channels: f.channels.filter((c) => isObj(c) && isEncrypted(c.channel)) } : null;
    }
    case 'mls_device': {
      const device = readDevice(f);
      return device ? { ...f, t: 'mls_device', ...device, gone: f.gone === true } : null;
    }
    case 'mls_gone': {
      const act = readAct(f.act);
      return isEncrypted(f.channel) ? { t: 'mls_gone', channel: f.channel as string, ...(act ? { act } : {}) } : null;
    }
    case 'mls_state':
    case 'mls_packages':
    case 'mls_group':
    case 'mls_log':
    case 'mls_commit':
    case 'mls_welcome':
    case 'mls_due':
    case 'mls_stale':
    case 'mls_restart':
    case 'mls_bad':
      return isEncrypted(f.channel) ? { ...f, t: f.t, channel: f.channel as string } : null;
    case 'server': {
      const server = readServerInfo(f.server);
      return server ? { t: 'server', server } : null;
    }
    case 'invite':
      return need({ t: 'invite' as const, code: shortId(f.code)! });
    case 'acted':
      return need({ t: 'acted' as const, id: line(f.id, 64)! });
    case 'invites': {
      const invites = list(f.invites, readInvite, 1000);
      return invites ? { t: 'invites', invites } : null;
    }
    case 'bans': {
      const bans = list(f.bans, (b) => readBan(b, limits), 1000);
      return bans ? { t: 'bans', bans } : null;
    }
    case 'audit': {
      const entries = list(f.entries, readAudit, 200);
      if (!entries) return null;
      const out: Extract<ServerMsg, { t: 'audit' }> = { t: 'audit', entries, more: f.more === true };
      const next = int(f.next);
      if (next !== undefined) out.next = next;
      return out;
    }
    case 'member_info': {
      const info2 = readMemberInfo(f.info, limits);
      return info2 ? { t: 'member_info', info: info2 } : null;
    }
    case 'presence': {
      const presence = readPresence(f.presence);
      return presence ? { t: 'presence', presence } : null;
    }
    case 'voice_state': {
      const state = readVoiceState(f.state);
      return state ? { t: 'voice_state', state } : null;
    }
    case 'files': {
      // The list of all channels names none, and each of its files says where it is.
      if (f.channel === '') {
        const entries = list(f.entries, readPlacedFile, MAX_LIST);
        return entries ? { t: 'files', channel: '', entries, more: f.more === true } : null;
      }
      const channel = channelId(f.channel);
      const entries = list(f.entries, readFileEntry, MAX_LIST);
      return channel && entries ? { t: 'files', channel, entries } : null;
    }
    case 'file_changed': {
      const channel = channelId(f.channel);
      const msg = msgId(f.msg);
      const files = list(f.files, readFileRef, 64);
      return channel && msg && files ? { t: 'file_changed', channel, msg, files } : null;
    }
    case 'file_ticket':
      return need({ t: 'file_ticket' as const, id: line(f.id, 64)!, url: line(f.url, 4096)! });
    case 'poked':
      return need({ t: 'poked' as const, id: line(f.id, 64)! });
    case 'eph_sent':
      return need({ t: 'eph_sent' as const, id: line(f.id, 64)!, to: int(f.to)!, relay: bool(f.relay)! });
    case 'eph_ack':
      return need({ t: 'eph_ack' as const, id: line(f.id, 64)! });
    case 'eph_end':
      return need({ t: 'eph_end' as const, id: line(f.id, 64)!, reason: line(f.reason, 64)! });
    case 'eph_piece':
      return need({ t: 'eph_piece' as const, id: line(f.id, 64)!, file: int(f.file, 0, 64)!, at: int(f.at)!, data: str(f.data, 1024 * 1024)! });
    case 'eph':
      // Read field by field where it is used (`onEph`).
      return isObj(f.e) ? { t: 'eph', e: f.e as unknown as Ephemeral } : null;
    case 'poke':
      return need({ t: 'poke' as const, from: userId(f.from)!, id: line(f.id, 64)!, ts: time(f.ts)!, text: str(f.text, 1024)!, sig: id(f.sig, SIG)! });
    case 'table':
      return need({ t: 'table' as const, id: line(f.id, 64)!, channel: channelId(f.channel)!, users: (Array.isArray(f.users) ? f.users : undefined)! });
    case 'table_data':
      return need({ t: 'table_data' as const, id: line(f.id, 64)!, from: userId(f.from)!, data: str(f.data, 8192)! });
    case 'voice_answer': {
      const sdp = str(f.sdp, MAX_SDP);
      const call = callOf(f);
      return sdp === undefined ? null : call === undefined ? { t: 'voice_answer', sdp } : { t: 'voice_answer', sdp, call };
    }
    case 'voice_offer': {
      const sdp = str(f.sdp, MAX_SDP);
      if (sdp === undefined) return null;
      const out: Extract<ServerMsg, { t: 'voice_offer' }> = { t: 'voice_offer', sdp };
      if (f.screen !== undefined && f.screen !== null) {
        if (!isObj(f.screen)) return null;
        const video = line(f.screen.video, 64);
        const audio = opt(f.screen.audio, (x) => line(x, 64));
        if (video === undefined || !audio.ok) return null;
        out.screen = audio.value === undefined ? { video } : { video, audio: audio.value };
      }
      if (f.camera !== undefined && f.camera !== null) {
        const video = isObj(f.camera) ? line(f.camera.video, 64) : undefined;
        if (video === undefined) return null;
        out.camera = { video };
      }
      const call = callOf(f);
      if (call !== undefined) out.call = call;
      return out;
    }
    case 'screen_codecs':
    case 'camera_codecs': {
      const accepts = list(f.accepts, (c) => line(c, 64), 64);
      return accepts ? { t: f.t, accepts } : null;
    }
    case 'layers_wanted': {
      const layers = list(f.layers, layerOf, 3);
      return (f.kind === 'screen' || f.kind === 'camera') && layers?.length ? { t: 'layers_wanted', kind: f.kind, layers } : null;
    }
    case 'layer_shown': {
      const [user, layer, layers] = [userId(f.user), layerOf(f.layer), list(f.layers, layerOf, 3)];
      if (!user || !layer || !layers?.includes(layer) || (f.kind !== 'screen' && f.kind !== 'camera')) return null;
      return { t: 'layer_shown', user, kind: f.kind, layer, layers };
    }
    case 'line': {
      const lost = int(f.lost, 0, 100);
      return lost === undefined ? null : { t: 'line', lost };
    }
    // What the picture is, is looked at where it is taken (`still.ts`).
    case 'camera_snap':
      return need({ t: 'camera_snap' as const, user: userId(f.user)!, data: str(f.data, MAX_STILL_TEXT)! });
    case 'voice_closed': {
      const reason = line(f.reason, 64) ?? '';
      const call = callOf(f);
      return call === undefined ? { t: 'voice_closed', reason } : { t: 'voice_closed', reason, call };
    }
    case 'cases':
      return { t: 'cases', cases: f.cases, add: f.add, drop: f.drop, gained: f.gained, by: f.by };
    case 'case_opened':
    case 'case_crafted':
      return { t: f.t, item: f.item };
    default:
      return null;
  }
}
