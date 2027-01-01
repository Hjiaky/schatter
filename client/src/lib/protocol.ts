// Wire protocol v1 — mirrors server/src/proto.rs.

import type { Layer } from './layers';

export type ChannelKind = 'text' | 'voice' | 'dm';
export type Role = 'member' | 'regular' | 'mod' | 'admin' | 'owner';

/** Higher outranks lower. A role this client does not know ranks lowest. */
export const rankOf = (role: Role): number => ({ member: 0, regular: 1, mod: 2, admin: 3, owner: 4 })[role] ?? 0;

export interface ServerInfo {
  id: string;
  name: string;
  open: boolean;
  version: string;
  /** Which build of the web client the server serves. Absent on older servers. */
  build?: string;
  /** What the server can do beyond protocol v1. Absent on older servers. */
  features?: string[];
  limits?: Limits;
  /** Whether every member may create invites, not only moderators. */
  member_invites?: boolean;
  /** Whether guest mode is on: whoever has the role `member` is a guest. Absent on servers without the feature `guests`. */
  guests?: boolean;
  /** The server's picture: `/api/avatar/{icon}`. */
  icon?: string;
  /** Desktop app packages this server hands out. */
  desktop?: Packages;
  /** The same of the native client, the one written in Rust. */
  native?: Packages;
}

interface Packages {
  version: string;
  linux?: DesktopPackage;
  windows?: DesktopPackage;
}

/** What a server allows, as it says so itself. The optional ones are missing on older servers. */
export interface Limits {
  /** Characters in a message. */
  content: number;
  /** Bytes of a message's `meta`. */
  meta: number;
  /** Characters in the name of a person, a group or a sound. */
  name: number;
  channel_name: number;
  /** Characters in the server's name, in a channel's topic, in a moderator's reason. */
  server_name?: number;
  topic?: number;
  reason?: number;
  avatar?: number;
  avatar_side?: number;
  upload?: number;
  upload_chunk?: number;
  files_per_msg?: number;
  screen_mbit?: number;
  /** kbit/s the server passes on of one camera (feature `camera`). */
  camera_kbit?: number;
  /** Bytes of a camera's still, pixels of its longer side, and seconds between two of them. */
  still?: number;
  still_side?: number;
  still_every?: number;
  /** Screens and cameras one can watch at once. */
  watched?: number;
  /** Bytes all files of one ephemeral message may have together, and of one piece of them. */
  eph_files?: number;
  eph_piece?: number;
  /** Bytes of the picture behind a card, and the most pixels it is wide and high (feature `card`). */
  card?: number;
  card_width?: number;
  card_height?: number;
  /** Unopened cases and items one member holds at most (feature `cases`). */
  cases?: number;
  items?: number;
  /** Minutes of counted time in voice that give a case, and the cases a UTC day gives at most. */
  case_minutes?: number;
  cases_daily?: number;
  /** Cases the owner gives with one action at most. */
  case_gift?: number;
  /** Items of one tier that are fused into one of the next (feature `case_craft`): exactly so many. */
  case_craft?: number;
}

export interface DesktopPackage {
  url: string;
  sha256: string;
  size: number;
  /** The release key's signature, 128 hex digits, where the operator put one beside the package. The app alone checks it. */
  sig?: string;
}

/** A package as it is handed to the app's main process, which checks all of it. */
export interface AppPackage {
  url: string;
  sha256: string;
  size: number;
  version: string;
  sig?: string;
}

// As in the app (desktop/update.js), which is handed what is read here.
const VERSION = /^\d{1,6}\.\d{1,6}\.\d{1,6}$/;
const MAX_PACKAGE_URL = 300;

/** Whether version `a` is above `b`, part by part as numbers (0.10.0 is above 0.9.0). False unless both are `n.n.n`. */
export function newerVersion(a: string, b: string): boolean {
  if (!VERSION.test(a) || !VERSION.test(b)) return false;
  const [x, y] = [a, b].map((v) => v.split('.').map(Number));
  const i = x.findIndex((n, k) => n !== y[k]);
  return i >= 0 && x[i] > y[i];
}

/** Whether the app (version `own`) should tell about `offered`; `noticed` is the newest it told about before, '' for none. */
export function shouldNotice(offered: string, own: string, noticed: string): boolean {
  return newerVersion(offered, own) && (noticed === '' || newerVersion(offered, noticed));
}

/**
 * The package this system can run, if the server offers one and says nothing odd about it. `base`
 * is the server's address, `kind` which of the two apps: the web client's, or the native one.
 */
export function desktopOffer(
  info: ServerInfo,
  base: string,
  kind: 'desktop' | 'native' = 'desktop',
): { version: string; href: string; sha256: string; size: number; sig?: string } | null {
  const d = info[kind];
  if (!d || typeof d.version !== 'string' || !VERSION.test(d.version)) return null;
  const ua = navigator.userAgent;
  const p = ua.includes('Windows') ? d.windows : ua.includes('Linux') && !ua.includes('Android') ? d.linux : undefined;
  if (!p || typeof p.url !== 'string' || p.url.length > MAX_PACKAGE_URL || !p.url.startsWith('/desktop/')) return null;
  if (typeof p.sha256 !== 'string' || !/^[0-9a-f]{64}$/i.test(p.sha256) || !Number.isFinite(p.size)) return null;
  const href = new URL(p.url, base);
  if (href.origin !== new URL(base).origin || href.href.length > MAX_PACKAGE_URL) return null;
  const sig = typeof p.sig === 'string' && /^[0-9a-f]{128}$/i.test(p.sig) ? { sig: p.sig } : {};
  return { version: d.version, href: href.href, sha256: p.sha256, size: p.size, ...sig };
}

/**
 * The same for the desktop app, which is told of a newer version by the servers it is connected
 * to: only by one reached over HTTPS. Over anything else, whoever sits on the way could offer a
 * package of their own, with a checksum to match.
 */
export function desktopUpdate(info: ServerInfo, base: string): ReturnType<typeof desktopOffer> {
  return /^https:\/\//i.test(base) ? desktopOffer(info, base) : null;
}

export interface Member {
  id: string;
  name: string;
  role: Role;
  online: boolean;
  /** Set in the `member` frame that says someone is no longer a member. */
  gone?: boolean;
  /** A program, not a person: an admin said so (feature `bot`). */
  bot?: boolean;
  /** Timed out until then (unix ms): may read, may not take part. */
  muted_until?: number;
  /** Ids of the groups the member is in. */
  groups?: string[];
  /** Their picture: `/api/avatar/{avatar}`. */
  avatar?: string;
  /** The picture they uploaded for the top of their card: `/api/avatar/{card}`. Shown rather than `skin` where both are there. */
  card?: string;
  /** The item they wear on their card. */
  skin?: WornSkin;
  /** Their signed statement that they have a client that opens sealed messages (feature `dm_enc`). */
  dm_key?: DmKey;
}

/** `sig` is the member's over `dmKeyPayload`. */
export interface DmKey {
  enc: number;
  ts: number;
  sig: string;
}

/**
 * What an item looks like follows from these three, in `skin.ts`. `tier` is a rank, 0 (the
 * commonest) to 4: what a tier is called is the client's alone. `seed` is 32 bits, `heat` 0 to
 * 1000 (per mille).
 */
export interface WornSkin {
  tier: number;
  seed: number;
  heat: number;
}

/** An item out of a case. */
export interface CaseItem extends WornSkin {
  id: string;
}

/** What we have of cases; told to us alone. */
export interface CaseState {
  /** Unopened cases. */
  n: number;
  /** Cases earned on this UTC day, of `limits.cases_daily`. */
  today: number;
  /** Milliseconds counted towards the next case, as of the frame that said so. */
  ms: number;
  /** The id of the item we wear. */
  worn?: string;
  /** Our items, oldest first. */
  items: CaseItem[];
}

/** A button of the server's soundboard. */
export interface Sound {
  id: string;
  name: string;
  color?: string;
  /** The lowest role that may play it. */
  role: Role;
  /** The sound file: `/api/file/{file}`. */
  file: string;
}

/** The soundboard as we get it: only the sounds our role may play. */
export interface Soundboard {
  /** How many sounds of their own each role may keep; the owner has as many as an admin. */
  slots: { member: number; mod: number; admin: number };
  sounds: Sound[];
}

/** How someone is connected right now. Times are unix ms. */
export interface Presence {
  user: string;
  joined_at: number;
  online_since?: number;
  active_at?: number;
  /** Connections they have open (tabs, devices). */
  devices: number;
  voice?: VoiceLink;
}

/** A voice connection as the server measures it. "Up" is from them to the server. */
export interface VoiceLink {
  since: number;
  /** Round trip in milliseconds. */
  rtt?: number;
  /** Share of packets lost, 0..1. */
  loss_up?: number;
  loss_down?: number;
  bytes_up: number;
  bytes_down: number;
  /** Bytes per second. */
  rate_up: number;
  rate_down: number;
}

export interface Ban {
  user: string;
  name: string | null;
  by: string;
  at: number;
  until: number | null;
  reason: string | null;
}

export interface InviteInfo {
  code: string;
  created_by: string;
  created_at: number;
  max_uses: number | null;
  uses: number;
  expires_at: number | null;
}

/** How someone got here; for moderators. */
export interface MemberInfo {
  user: string;
  name: string;
  status: string;
  joined_at: number;
  invite: string | null;
  invited_by: string | null;
}

export interface AuditEntry {
  seq: number;
  id: string;
  actor: string;
  ts: number;
  at: number;
  act: string;
  /** Null: an unsigned frame from an older client, or a logged deletion. */
  sig: string | null;
}

/** The name behind an id that is not in the member list. */
export interface MemberName {
  id: string;
  name: string;
  gone?: boolean;
  bot?: boolean;
}

/** What an `act` frame can state. Sent as compact JSON, signed as sent. */
export type Action =
  | { k: 'leave' }
  | { k: 'role'; user: string; role: Role }
  /** Says that a member is a program, or takes it back: admins, about someone below them (feature `bot`). */
  | { k: 'bot'; user: string; on: boolean }
  | { k: 'timeout'; user: string; until: number | null; reason?: string }
  | { k: 'kick'; user: string; reason?: string }
  | { k: 'ban'; user: string; until?: number; reason?: string; purge?: number; block_addr?: boolean }
  | { k: 'unban'; user: string }
  | { k: 'voice_mute'; user: string; on: boolean }
  | { k: 'voice_kick'; user: string }
  | { k: 'invite_revoke'; code: string }
  | { k: 'invite_create'; max_uses?: number; expires_in?: number }
  /** `view`: who may see it from the start, as an access list; without it, the default. */
  | { k: 'channel_create'; name: string; kind: ChannelKind; view?: string[] }
  /** An encrypted one (feature `mls`): `state` is the SHA-256 of its group's first state, which goes beside the action. */
  | { k: 'channel_create'; name: string; kind: 'text'; enc: 2; id: string; state: string }
  | { k: 'channel_delete'; id: string }
  | { k: 'channel_update'; id: string; name?: string; topic?: string; position?: number }
  | { k: 'acl_set'; channel: string; perm: Perm; subjects: string[] | null }
  | { k: 'group_create'; name: string; color?: string }
  /** Not sent from here, where a group is made and deleted but not renamed; another client may, and the audit log reads it. */
  | { k: 'group_update'; id: string; name?: string; color?: string }
  | { k: 'group_delete'; id: string }
  | { k: 'group_member'; group: string; user: string; on: boolean }
  | { k: 'server_update'; name?: string; invites_by?: 'mod' | 'member' }
  /** Tables (the relay of games) on or off: owner and admins, where the server lists `table_switch`. */
  | { k: 'tables'; on: boolean }
  /**
   * Guest mode on or off: the owner, where the server lists `guests`. With `on` it can make every
   * guest there is a member (`promote`) and create a voice channel for guests (`lobby`, its name).
   */
  | { k: 'guests'; on: boolean; promote?: boolean; lobby?: string }
  /** Cases on or off, and the group whose members earn them (`''`: none): the owner, where the server lists `cases_switch`. */
  | { k: 'cases'; on?: boolean; group?: string }
  /** The owner gives a member cases, at most `limits.case_gift` at once. */
  | { k: 'case_gift'; user: string; n: number }
  /** `from` is where the file is now: folder and name as one string (`/maps/a.zip`). */
  | { k: 'file_move'; file: string; from: string; folder: string; name: string }
  | { k: 'file_delete'; file: string; name: string };

/** An action with who signed it, as the server passes it on. */
export interface SignedAct {
  user: string;
  id: string;
  ts: number;
  act: string;
  sig: string;
}

/** One of one's own devices, and when it was last connected, where the server says it. */
export interface OwnDevice {
  user: string;
  key: string;
  kind: string;
  ts: number;
  sig: string;
  seen?: number;
}

export interface Channel {
  id: string;
  name: string;
  kind: ChannelKind;
  position: number;
  last_seq: number;
  /** How far we have read, as the server knows it; null if never. */
  read_seq?: number | null;
  /** Unread messages that ping us. */
  mentions?: number;
  topic?: string;
  /** What we may do here. Absent on servers without access lists: everything. */
  can?: Perm[];
  /** Whether not everyone can see this channel. */
  restricted?: boolean;
  /** Whether it is open to everyone, guests included. */
  guests?: boolean;
  /** For a direct-message conversation (`kind: 'dm'`): the other member. */
  peer?: string;
  /** For a conversation we put away: the newest message there was in it then. */
  archived?: number;
}

/** A direct-message conversation as the server lists it. */
export interface Dm {
  channel: string;
  peer: string;
  last_seq: number;
  read_seq: number | null;
  archived?: number;
}

export type Perm = 'view' | 'send' | 'react' | 'mention_everyone' | 'manage_messages' | 'speak' | 'share' | 'attach';

/** A named set of members, to put on access lists. */
export interface Group {
  id: string;
  name: string;
  color: string | null;
}

export type NotifyLevel = 'all' | 'mentions' | 'none';

/** What a message's `meta` can say. Sent as compact JSON, signed as sent. */
export interface MetaFields {
  /** Id of the message this one replies to. */
  re?: string;
  /** Members it pings. */
  at?: string[];
  all?: boolean;
  here?: boolean;
  /** Files of this message; signed with the rest. */
  files?: MetaFile[];
  /** Folder the files start in; `/` when missing. */
  dir?: string;
  /** Seconds after which the server deletes the files (feature `files_ttl`); the message stays. */
  ttl?: number;
  /** Commands a bot offers as buttons under the message (`commands.ts` reads them). */
  cmds?: string[];
  /** An invitation to a game at a table (`game/invitation.ts` reads it). */
  game?: { v: number; name: string; wasm: string; table: string; channel: string; seats: number };
}

/** A file as the author signed it. */
export interface MetaFile {
  h: string;
  n: string;
  s: number;
  m: string;
  w?: number;
  ht?: number;
  t?: string;
  sp?: true;
}

/** An ephemeral message: passed on to whoever was connected, stored by nobody. */
export interface Ephemeral {
  id: string;
  channel: string;
  author: string;
  /** Author's clock (unix ms) and how many seconds they want it shown; both signed. */
  ts: number;
  ttl: number;
  content: string;
  /** `{"files":[...]}`, signed with the rest. */
  meta?: string;
  sig: string;
  /** Server receive time (unix ms). */
  at: number;
}

/** A file as the server holds it. */
export interface FileRef {
  id: string;
  h: string;
  n: string;
}

/** A file as the browser lists it. */
export interface FileEntry {
  id: string;
  /** Which channel it is in; said only in the list of all channels. */
  channel?: string;
  folder: string;
  name: string;
  hash: string;
  thumb?: string;
  size: number;
  mime: string;
  uploader: string;
  ts: number;
  msg: string;
}

/** Bytes kept and the most the server takes; sent to admins. */
export interface Storage {
  used: number;
  quota: number;
}

export interface Message {
  seq: number;
  id: string;
  channel: string;
  author: string;
  content: string;
  /** Signed structured data, byte for byte as the author sent it. */
  meta?: string;
  ts: number;
  at: number;
  sig: string;
  /** Present on an edited message: its signature covers content and meta. */
  edit?: { ts: number; sig: string };
  /** Who reacted how often, as we see it. Asserted by the server. */
  reactions?: ReactionCount[];
  /** In history: whether the message pings us. */
  ping?: boolean;
  files?: FileRef[];
}

export interface ReactionCount {
  e: string;
  n: number;
  me: boolean;
}

export interface Reaction {
  user: string;
  emoji: string;
  ts: number;
  sig: string;
}

export interface VoiceState {
  user: string;
  channel: string | null;
  muted: boolean;
  deafened: boolean;
  /** Whether the user is sharing their screen in this channel. */
  screen: boolean;
  /**
   * Muted by a moderator: nothing they send is passed on. A server from before `listen_only`
   * says this for both.
   */
  gagged?: boolean;
  /** The channel lets them listen, not speak: nothing they send is passed on. */
  listen_only?: boolean;
  /** Who chose to watch this user's screen, by user id. Absent when nobody does. */
  viewers?: string[];
  /**
   * What they say their screen shows (feature `screen_title`): always `screenTitleOk`, and only
   * while `screen`. Their word and the server's that it is theirs; nobody signs it.
   */
  title?: string;
  /** Whether their camera is on in this channel (feature `camera`), and who chose to watch it. */
  camera?: boolean;
  camera_viewers?: string[];
}

/** Mids of the m-lines in a `voice_offer` that wait for our screen capture. */
export interface ScreenSlots {
  video: string;
  audio?: string;
}

/** The same for our camera, which has no sound: that is the microphone's. */
export interface CameraSlots {
  video: string;
}

export type ClientMsg =
  | { t: 'hello'; nonce: string }
  | { t: 'auth'; user: string; sig: string; name: string; host: string; invite?: string; claim?: string }
  | { t: 'send'; channel: string; id: string; ts: number; content: string; meta?: string; sig: string }
  | { t: 'act'; id: string; ts: number; act: string; sig: string; state?: unknown }
  /** Encrypted channels (feature `mls`). What the module makes itself goes out as it made it. */
  | { t: 'mls_hello' | 'mls_device' | 'mls_packages' | 'mls_group' | 'mls_log' | 'mls_commit' | 'mls_restart' | 'mls_bad'; [key: string]: unknown }
  | { t: 'mls_device_del'; key: string; ts: number; sig: string }
  | { t: 'members_get'; ids: string[] }
  | { t: 'delete'; channel: string; id: string; ts: number; sig: string }
  | { t: 'invite_list' }
  | { t: 'bans_get' }
  | { t: 'audit_get'; before?: number; limit?: number }
  | { t: 'member_info'; user: string }
  | { t: 'history'; channel: string; before?: number; after?: number; around?: string; limit?: number }
  | { t: 'messages_get'; channel: string; ids: string[] }
  | { t: 'edit'; channel: string; id: string; ts: number; content: string; meta?: string; sig: string }
  | { t: 'react'; channel: string; id: string; emoji: string; on: boolean; ts: number; sig: string }
  | { t: 'reactions_get'; id: string }
  /** `''` asks for the files of every channel (feature `files_all`, admins). */
  | { t: 'files_list'; channel: string }
  | { t: 'file_begin'; id: string; channel: string; size: number; sha256: string }
  | { t: 'file_cancel'; id: string }
  | { t: 'eph'; channel: string; id: string; ts: number; ttl: number; content: string; meta?: string; sig: string }
  | { t: 'eph_piece'; id: string; file: number; at: number; data: string }
  | { t: 'eph_cancel'; id: string }
  | { t: 'read'; channel: string; seq: number }
  | { t: 'acl_get'; channel: string }
  | { t: 'dm_open'; user: string }
  | { t: 'block'; user: string; on: boolean }
  | { t: 'dm_policy'; allow: 'everyone' | 'nobody' }
  | { t: 'poke'; to: string; id: string; ts: number; text: string; sig: string }
  | { t: 'dm_key'; enc: number; ts: number; sig: string }
  | { t: 'dm_archive'; channel: string; on: boolean; seq?: number }
  | { t: 'notify_set'; scope: string; level: NotifyLevel | null }
  | { t: 'set_name'; name: string }
  | { t: 'presence_get'; user: string }
  | { t: 'active' }
  | { t: 'set_avatar'; data?: string }
  | { t: 'set_icon'; data?: string }
  /** The picture behind the own card (feature `card`): base64 of a PNG, JPEG or GIF, or nothing to remove it. */
  | { t: 'set_card'; data?: string }
  /** Open one of our cases (feature `cases`). It says nothing else: the server rolls. */
  | { t: 'case_open' }
  /** Wear the item `id` of ours, or none. */
  | { t: 'case_wear'; id?: string }
  /** Throw the item `id` of ours away. */
  | { t: 'case_drop'; id: string }
  /** Fuse `limits.case_craft` items of ours, all of one tier and none of them worn, into one of the next (feature `case_craft`). The server rolls it. */
  | { t: 'case_craft'; ids: string[] }
  | { t: 'sound_add'; name: string; color?: string; role: Role; data: string }
  | { t: 'sound_update'; id: string; name: string; color?: string; role: Role }
  | { t: 'sound_delete'; id: string }
  | { t: 'sound_slots'; member: number; mod: number; admin: number }
  | { t: 'channel_create'; name: string; kind: ChannelKind }
  | { t: 'channel_delete'; id: string }
  | { t: 'server_rename'; name: string }
  | { t: 'invite_create'; max_uses?: number; expires_in?: number }
  | { t: 'set_role'; user: string; role: Role }
  /** `call` (feature `call`): our own name for this join, which comes back with all that is said of it. */
  | { t: 'voice_join'; channel: string; sdp: string; call?: string }
  | { t: 'voice_sdp'; sdp: string }
  | { t: 'voice_leave' }
  | { t: 'voice_state'; muted: boolean; deafened: boolean }
  /** `title` (feature `screen_title`): what the share shows, taken when a share starts. */
  /** `layers` (feature `simulcast`): the sizes we can send it in, the high one among them. */
  | { t: 'screen_start'; audio: boolean; title?: string; layers?: Layer[] }
  | { t: 'screen_stop' }
  /** What the running share shows (feature `screen_title`); empty for nothing any more. */
  | { t: 'screen_title'; title: string }
  | { t: 'screen_watch'; user: string; watch: boolean }
  /**
   * Feature `camera`. `watch` takes a screen too; for one `screen_watch` works with every server.
   * `layer` (feature `simulcast`): the largest size there is use for.
   */
  | { t: 'watch'; user: string; kind: 'camera' | 'screen'; on: boolean; layer?: Layer }
  | { t: 'camera_start'; layers?: Layer[] }
  | { t: 'camera_stop' }
  /** A still of our camera for everyone in the call: base64 of a JPEG (`still.ts`). */
  | { t: 'camera_snap'; data: string }
  /** Sit down at a table (feature `table`), making it if there is none, bound to `channel`. */
  | { t: 'table_join'; id: string; channel: string }
  | { t: 'table_leave'; id: string }
  /** Base64 of at most `MAX_TABLE_DATA` bytes, to everyone at the table, oneself included. */
  | { t: 'table_send'; id: string; data: string };

export type ServerMsg =
  | { t: 'challenge'; v: number; server: ServerInfo; nonce: string; sig: string }
  | {
      t: 'ready';
      me: Member;
      server: ServerInfo;
      channels: Channel[];
      members: Member[];
      voice: VoiceState[];
      prefs?: Record<string, NotifyLevel>;
      file_key?: string;
      groups?: Group[];
      dms?: Dm[];
      blocked?: string[];
      dm_open?: boolean;
      soundboard?: Soundboard;
      storage?: Storage;
      /** What we have of cases, with every item. As the server sent it: read with `readCases` (`cases.ts`) before anything is used. */
      cases?: unknown;
      /** The group whose members earn cases. */
      cases_group?: unknown;
      /** What the call was called that we are in now, on whichever connection (feature `call`). */
      call?: string;
    }
  | { t: 'error'; code: string; message: string; ref?: string; call?: string }
  | { t: 'message'; m: Message }
  | { t: 'eph'; e: Ephemeral }
  | { t: 'eph_sent'; id: string; to: number; relay: boolean }
  | { t: 'eph_piece'; id: string; file: number; at: number; data: string }
  | { t: 'eph_ack'; id: string }
  | { t: 'eph_end'; id: string; reason: string }
  | { t: 'file_ticket'; id: string; url: string }
  /** `channel` is `''` for the list of all channels; `more`: that list was cut at its newest. */
  | { t: 'files'; channel: string; entries: FileEntry[]; more?: boolean }
  | { t: 'file_changed'; channel: string; msg: string; files: FileRef[] }
  | { t: 'history'; channel: string; messages: Message[]; more: boolean; more_after?: boolean }
  | { t: 'messages'; channel: string; messages: Message[]; gone: string[] }
  | { t: 'edited'; channel: string; id: string; content: string; meta?: string; edit: { ts: number; sig: string } }
  | { t: 'reaction'; channel: string; id: string; user: string; emoji: string; on: boolean; ts: number; sig: string }
  | { t: 'reactions'; id: string; items: Reaction[] }
  | { t: 'read'; channel: string; seq: number }
  | { t: 'notify'; scope: string; level: NotifyLevel | null }
  | { t: 'acl'; channel: string; lists: Partial<Record<Perm, string[]>> }
  | { t: 'dm'; dm: Dm }
  | { t: 'dm_settings'; blocked: string[]; dm_open: boolean }
  | { t: 'poke'; from: string; id: string; ts: number; text: string; sig: string }
  | { t: 'poked'; id: string }
  /** Encrypted channels: read here only as far as the page uses them; the module reads them whole. */
  | { t: 'mls_ready'; devices: OwnDevice[]; channels: { channel: string }[]; [key: string]: unknown }
  | { t: 'mls_device'; user: string; key: string; kind: string; ts: number; sig: string; gone?: boolean; [key: string]: unknown }
  | { t: 'mls_stale'; channel: string; [key: string]: unknown }
  /** We are not in it any more, or it was deleted: with the action that did it. */
  | { t: 'mls_gone'; channel: string; act?: SignedAct }
  | { t: 'mls_state' | 'mls_packages' | 'mls_group' | 'mls_log' | 'mls_commit' | 'mls_welcome' | 'mls_due' | 'mls_restart' | 'mls_bad'; channel: string; [key: string]: unknown }
  | { t: 'member'; member: Member }
  | { t: 'channel'; channel: Channel }
  | { t: 'channel_deleted'; id: string }
  | { t: 'server'; server: ServerInfo }
  | { t: 'invite'; code: string }
  | { t: 'acted'; id: string }
  | { t: 'members'; members: MemberName[] }
  | { t: 'deleted'; channel: string; id: string; by: string; ts: number; sig: string }
  | { t: 'purged'; user: string; since_seq: number }
  | { t: 'invites'; invites: InviteInfo[] }
  | { t: 'bans'; bans: Ban[] }
  | { t: 'audit'; entries: AuditEntry[]; more: boolean; next?: number }
  | { t: 'member_info'; info: MemberInfo }
  | { t: 'presence'; presence: Presence }
  | { t: 'voice_state'; state: VoiceState }
  /** `call` here, in the offer, at the end and in a refusal: what the join was called that this is about. */
  | { t: 'voice_answer'; sdp: string; call?: string }
  | { t: 'voice_offer'; sdp: string; screen?: ScreenSlots; camera?: CameraSlots; call?: string }
  | { t: 'screen_codecs'; accepts: string[] }
  | { t: 'camera_codecs'; accepts: string[] }
  /** Which sizes of our screen or camera anyone looks at (feature `simulcast`). */
  | { t: 'layers_wanted'; kind: 'camera' | 'screen'; layers: Layer[] }
  /** We are now sent this size of the picture of `user`, of those it comes in. */
  | { t: 'layer_shown'; user: string; kind: 'camera' | 'screen'; layer: Layer; layers: Layer[] }
  /** Of a hundred packets the server sent us in the last second, how many were lost on the way. */
  | { t: 'line'; lost: number }
  /** The latest still of the camera of `user`, who is in our call. */
  | { t: 'camera_snap'; user: string; data: string }
  | { t: 'voice_closed'; reason: string; call?: string }
  /** Who sits at a table this client asked to sit at, in the order they sat down; none: it is over. */
  | { t: 'table'; id: string; channel: string; users: string[] }
  /** What `from` sent to a table; `from` is the server's word, `data` base64. */
  | { t: 'table_data'; id: string; from: string; data: string }
  /**
   * What we have of cases changed, told to all our devices: `cases` are the counts and what is worn now (no items),
   * `add` an item that is new, `drop` the id of one that is gone; `gained` cases are new, `by` time in voice (`time`)
   * or from the owner (`gift`). As the server sent it: read with `applyCases` (`cases.ts`). Our items come whole in
   * `ready` only.
   */
  | { t: 'cases'; cases?: unknown; add?: unknown; drop?: unknown; gained?: unknown; by?: unknown }
  /** What was in the case this connection asked to open; the `cases` frame after it puts the item with ours. As the server sent it. */
  | { t: 'case_opened'; item?: unknown }
  /** What the items this connection asked to fuse were made into; the `cases` frames after it change what we hold. As the server sent it. */
  | { t: 'case_crafted'; item?: unknown };

/** Bytes in one message at a table, and people at one (`core/src/wire.rs`). */
export const MAX_TABLE_DATA = 4096;
export const MAX_TABLE_USERS = 16;

export const PROTOCOL_VERSION = 1;
export const MAX_NAME_LEN = 32;
export const MAX_CHANNEL_NAME_LEN = 48;
export const MAX_CONTENT_LEN = 4000;
export const HISTORY_PAGE = 50;
/** Characters of the line a poke carries; the server holds everyone to it. */
export const MAX_POKE_LEN = 100;

/** The lengths, in characters, that a server allows where it does not say: those of the servers from before they said. */
const LENGTHS = {
  content: MAX_CONTENT_LEN,
  name: MAX_NAME_LEN,
  channel_name: MAX_CHANNEL_NAME_LEN,
  server_name: 48,
  topic: 200,
  reason: 200,
} as const;

/** How long something may be on the server that sent `info`: what it says, or else what servers allowed before they said. */
export function limitOf(info: ServerInfo | null | undefined, what: keyof typeof LENGTHS): number {
  const told: unknown = info?.limits?.[what];
  return typeof told === 'number' && Number.isInteger(told) && told > 0 ? told : LENGTHS[what];
}

/** Bytes of a message's `meta` on servers that do not say (`MAX_META_LEN`). */
const MAX_META_LEN = 4096;
/** How far a server's word on its own limits is followed: sixteen times what servers allow. */
const LIMIT_SLACK = 16;

/**
 * Whether a message someone else is said to have written is of a size a server takes from its
 * author: its text a string of at most twice the server's limit, since that counts characters
 * and a string here counts UTF-16 units, of which a character has up to two, and its `meta`, if
 * it has one, a string within twice the limit for that. What a server states is followed up to
 * `LIMIT_SLACK` times what servers allow and no further, or the server that sends too much
 * would be the one to say how much that is. Whatever is longer is shown nowhere: it was either
 * not checked by the server or made by it.
 */
export function messageFits(info: ServerInfo | null | undefined, content: unknown, meta: unknown): boolean {
  const told: unknown = info?.limits?.meta;
  const metaLimit = typeof told === 'number' && Number.isInteger(told) && told > 0 ? told : MAX_META_LEN;
  if (typeof content !== 'string' || content.length > 2 * Math.min(limitOf(info, 'content'), MAX_CONTENT_LEN * LIMIT_SLACK)) return false;
  return meta === undefined || meta === null || (typeof meta === 'string' && meta.length <= 2 * Math.min(metaLimit, MAX_META_LEN * LIMIT_SLACK));
}

/**
 * What a name is compared by to tell whether two people bear the same: its compatibility form
 * (a full-width or ligature letter is the letter), without regard to case, and with its white
 * space trimmed and run together. Letters of two scripts that only look alike stay different:
 * telling those apart takes the table of confusables, which is not here.
 */
export function nameKey(name: string): string {
  return name.normalize('NFKC').toUpperCase().toLowerCase().normalize('NFKC').replace(/\s+/gu, ' ').trim();
}

/**
 * The ids, of those given, whose name another of them bears as well. A name is not bound to a
 * key: anyone may take the name of someone else, and a server may give it to a key of its own.
 * Where that happens the names alone no longer say who is who, and each is shown with the
 * start of the key it belongs to.
 */
export function sharedNames(people: Iterable<readonly [id: string, name: unknown]>): Set<string> {
  const first = new Map<string, string>();
  const shared = new Set<string>();
  for (const [id, name] of people) {
    if (typeof name !== 'string') continue;
    const key = nameKey(name);
    const other = first.get(key);
    if (other === undefined) first.set(key, id);
    else if (other !== id) shared.add(other).add(id);
  }
  return shared;
}

export type NameProblem = 'empty' | 'long' | 'invisible';

// The server's `clean_name` (ws.rs) trims a name, counts its characters and refuses control
// characters and what its `is_invisible` lists: characters that change how a name reads
// without being seen, among them the joiner inside many emoji. This is the same rule, so that
// someone is told what is wrong with a name here, in their language, before it is sent. The
// lists are code points, in ranges, in the order the server has them.
type Ranges = [from: number, to: number][];
const within = (ranges: Ranges, c: number) => ranges.some(([from, to]) => c >= from && c <= to);

/** What the server trims from the ends of a name: Unicode's white space. */
const NAME_SPACE: Ranges = [
  [0x09, 0x0d],
  [0x20, 0x20],
  [0x85, 0x85],
  [0xa0, 0xa0],
  [0x1680, 0x1680],
  [0x2000, 0x200a],
  [0x2028, 0x2029],
  [0x202f, 0x202f],
  [0x205f, 0x205f],
  [0x3000, 0x3000],
];

const NOT_IN_NAMES: Ranges = [
  // Control characters.
  [0x00, 0x1f],
  [0x7f, 0x9f],
  // Soft hyphen, direction marks and overrides, zero-width characters (the joiner is 0x200d).
  [0xad, 0xad],
  [0x61c, 0x61c],
  [0x180e, 0x180e],
  [0x200b, 0x200f],
  [0x202a, 0x202e],
  [0x2060, 0x2069],
  [0xfeff, 0xfeff],
  // Line and paragraph separators.
  [0x2028, 0x2029],
  // Fillers that are letters to Unicode and blank to the eye.
  [0x115f, 0x1160],
  [0x2800, 0x2800],
  [0x3164, 0x3164],
  [0xffa0, 0xffa0],
  // Tags, variation selectors beyond the emoji one, interlinear marks.
  [0xe0000, 0xe0fff],
  [0xfff9, 0xfffb],
  // Half of a surrogate pair: no character at all, and it cannot be sent.
  [0xd800, 0xdfff],
];

/** Characters the title of a screen share has at most: `proto::MAX_SCREEN_TITLE`. */
export const MAX_SCREEN_TITLE = 64;

/**
 * What no title holds: control characters, what turns a line around (overrides, embeddings and
 * isolates of the writing direction) or breaks it (the line and the paragraph separator), and
 * half a surrogate pair. Less than `NOT_IN_NAMES`, as for a topic: joiners and direction marks
 * belong to writing.
 */
const NOT_IN_TITLES: Ranges = [
  [0x00, 0x1f],
  [0x7f, 0x9f],
  [0x202a, 0x202e],
  [0x2066, 0x2069],
  [0x2028, 0x2029],
  [0xd800, 0xdfff],
];

const codePoints = (s: string) => [...s].map((c) => c.codePointAt(0) ?? 0);

/**
 * Whether `title` is what a screen share may be called, as a server passes it on
 * (`proto::screen_title_ok`): 1 to 64 characters on one line, no white space at either end, nothing
 * of `NOT_IN_TITLES`, and something to read. It is shown beside the sharer's name, so a server is held to it.
 */
export function screenTitleOk(title: unknown): title is string {
  // Two UTF-16 units are the most one character takes.
  if (typeof title !== 'string' || title.length > 2 * MAX_SCREEN_TITLE) return false;
  const chars = codePoints(title);
  if (chars.length === 0 || chars.length > MAX_SCREEN_TITLE) return false;
  if (within(NAME_SPACE, chars[0]) || within(NAME_SPACE, chars[chars.length - 1])) return false;
  return !chars.some((c) => within(NOT_IN_TITLES, c)) && !blank(chars);
}

/** Whether nothing of a title can be read: gaps, zero-width characters and blank fillers alone. */
const blank = (chars: number[]) => chars.every((c) => within(NAME_SPACE, c) || within(NOT_IN_NAMES, c));

/**
 * A title out of what someone typed or a window is called, as a server takes it: what it would
 * refuse becomes a gap, gaps become one space, the ends are trimmed, and what is longer than a
 * title is cut with an ellipsis. Empty where nothing is left to read (the server takes no
 * title that shows nothing).
 */
export function cleanScreenTitle(raw: unknown): string {
  if (typeof raw !== 'string') return '';
  const out: number[] = [];
  // A window can be called anything: no more of it is looked at than a title could keep.
  for (const c of codePoints(raw.slice(0, 16 * MAX_SCREEN_TITLE))) {
    if (!within(NOT_IN_TITLES, c) && !within(NAME_SPACE, c)) out.push(c);
    else if (out.length > 0 && out[out.length - 1] !== 0x20) out.push(0x20);
  }
  if (out[out.length - 1] === 0x20) out.pop();
  const long = out.length > MAX_SCREEN_TITLE;
  if (long) {
    out.length = MAX_SCREEN_TITLE - 1;
    if (out[out.length - 1] === 0x20) out.pop();
  }
  // Of what is kept: something to read behind the cut is not in the title.
  if (blank(out)) return '';
  if (long) out.push(0x2026);
  return String.fromCodePoint(...out);
}

/**
 * `text` set apart from the sentence it is put into (first-strong isolate … pop isolate), so
 * that a title written right to left reads as itself and moves nothing around it. No title
 * holds an isolate of its own (`NOT_IN_TITLES`), so it cannot end this one early.
 */
export const isolated = (text: string) => `\u2068${text}\u2069`;

/** Why a server that allows `max` characters refuses this name, or null where it takes it. */
export function nameProblem(name: string, max: number): NameProblem | null {
  // Characters as the server counts them: an emoji outside the basic plane is one, not two.
  const chars = [...name].map((c) => c.codePointAt(0) ?? 0);
  let from = 0;
  let to = chars.length;
  while (from < to && within(NAME_SPACE, chars[from])) from++;
  while (to > from && within(NAME_SPACE, chars[to - 1])) to--;
  if (to === from) return 'empty';
  if (to - from > max) return 'long';
  return chars.slice(from, to).some((c) => within(NOT_IN_NAMES, c)) ? 'invisible' : null;
}

export const serverProofPayload = (clientNonce: string, serverNonce: string) =>
  `schatter-server-v1\n${clientNonce}\n${serverNonce}`;

export const authPayload = (serverId: string, host: string, serverNonce: string) =>
  `schatter-auth-v1\n${serverId}\n${host}\n${serverNonce}`;

export const messagePayload = (
  serverId: string,
  channelId: string,
  msgId: string,
  ts: number,
  content: string,
) => `schatter-msg-v1\n${serverId}\n${channelId}\n${msgId}\n${ts}\n${content}`;

/** A message that carries `meta`. */
export const messagePayloadV2 = (
  serverId: string,
  channelId: string,
  msgId: string,
  ts: number,
  meta: string,
  content: string,
) => `schatter-msg-v2\n${serverId}\n${channelId}\n${msgId}\n${ts}\n${meta}\n${content}`;

/** An ephemeral message; `meta` is empty when it carries no files. */
export const ephemeralPayload = (
  serverId: string,
  channelId: string,
  msgId: string,
  ts: number,
  ttl: number,
  meta: string,
  content: string,
) => `schatter-eph-v1\n${serverId}\n${channelId}\n${msgId}\n${ts}\n${ttl}\n${meta}\n${content}`;

export const actPayload = (serverId: string, actId: string, ts: number, act: string) =>
  `schatter-act-v1\n${serverId}\n${actId}\n${ts}\n${act}`;

export const deletePayload = (serverId: string, channelId: string, msgId: string, ts: number) =>
  `schatter-del-v1\n${serverId}\n${channelId}\n${msgId}\n${ts}`;

/** An edit replaces text and metadata; `meta` is empty when there is none. */
export const editPayload = (
  serverId: string,
  channelId: string,
  msgId: string,
  ts: number,
  meta: string,
  content: string,
) => `schatter-edit-v1\n${serverId}\n${channelId}\n${msgId}\n${ts}\n${meta}\n${content}`;

export const reactPayload = (
  serverId: string,
  channelId: string,
  msgId: string,
  ts: number,
  on: boolean,
  emoji: string,
) => `schatter-react-v1\n${serverId}\n${channelId}\n${msgId}\n${ts}\n${on ? '+' : '-'}\n${emoji}`;

/**
 * A message of a game at a table (`proto::game_payload`). The client's game
 * host signs it, never the game: only the SHA-256 of the game's bytes (hex)
 * is in what is signed. `n` counts the sender's messages at this table from 1.
 */
export const gamePayload = (serverId: string, tableId: string, moduleSha256: string, n: bigint | number, dataSha256: string) =>
  `schatter-game-v1\n${serverId}\n${tableId}\n${moduleSha256}\n${n}\n${dataSha256}`;

/** A poke names who it is for, so a server cannot hand it to someone else. */
/** A member states that they have a client that opens sealed messages up to the form `enc`: `proto::dm_key_payload`. */
/** An identity vouches for one of its devices, and takes it back: `proto::device_payload`, `device_del_payload`. */
export const devicePayload = (serverId: string, device: string, kind: string, ts: number) => `schatter-device-v1\n${serverId}\n${device}\n${kind}\n${ts}`;
export const deviceDelPayload = (serverId: string, device: string, ts: number) => `schatter-device-del-v1\n${serverId}\n${device}\n${ts}`;
export const dmKeyPayload = (serverId: string, enc: number, ts: number) => `schatter-dmkey-v1\n${serverId}\n${enc}\n${ts}`;

export const pokePayload = (serverId: string, to: string, pokeId: string, ts: number, text: string) =>
  `schatter-poke-v1\n${serverId}\n${to}\n${pokeId}\n${ts}\n${text}`;

/**
 * Whether each of these is a string on one line. Every signed string is lines, and only the field
 * that comes last may hold a line break; a field before it that held one would let the same signed
 * bytes be read as other fields.
 */
export const oneLine = (...fields: unknown[]): boolean => fields.every((f) => typeof f === 'string' && !/[\n\r]/.test(f));

const whole = (...numbers: unknown[]): boolean => numbers.every((n) => Number.isSafeInteger(n));

/**
 * What something a server handed on has to be signed over, or null where it could not have been
 * signed as it stands. Whoever signs keeps the fields before the text to one line and its numbers
 * whole; a server need not, and nothing here says what type a field arrives as. Without this a
 * server could move the first lines of someone's text into `meta`, or into the id and the time,
 * and the rest would still pass as signed. Every check of a signature takes its string from here.
 */
export const signedText = {
  message(serverId: string, m: Message): string | null {
    if (!oneLine(serverId, m.channel, m.id) || typeof m.content !== 'string') return null;
    if (m.edit) return signedText.edit(serverId, m.channel, m.id, m.edit.ts, m.meta, m.content);
    if (!whole(m.ts)) return null;
    if (m.meta === undefined) return messagePayload(serverId, m.channel, m.id, m.ts, m.content);
    return oneLine(m.meta) ? messagePayloadV2(serverId, m.channel, m.id, m.ts, m.meta, m.content) : null;
  },
  edit(serverId: string, channel: string, id: string, ts: number, meta: string | undefined, content: string): string | null {
    if (!oneLine(serverId, channel, id, meta ?? '') || !whole(ts) || typeof content !== 'string') return null;
    return editPayload(serverId, channel, id, ts, meta ?? '', content);
  },
  ephemeral(serverId: string, e: Ephemeral): string | null {
    if (!oneLine(serverId, e.channel, e.id, e.meta ?? '') || !whole(e.ts, e.ttl) || typeof e.content !== 'string') return null;
    return ephemeralPayload(serverId, e.channel, e.id, e.ts, e.ttl, e.meta ?? '', e.content);
  },
  react(serverId: string, channel: string, id: string, ts: number, on: boolean, emoji: string): string | null {
    if (!oneLine(serverId, channel, id) || !whole(ts) || typeof on !== 'boolean' || typeof emoji !== 'string') return null;
    return reactPayload(serverId, channel, id, ts, on, emoji);
  },
  delete(serverId: string, channel: string, id: string, ts: number): string | null {
    return oneLine(serverId, channel, id) && whole(ts) ? deletePayload(serverId, channel, id, ts) : null;
  },
  act(serverId: string, id: string, ts: number, act: string): string | null {
    return oneLine(serverId, id) && whole(ts) && typeof act === 'string' ? actPayload(serverId, id, ts, act) : null;
  },
  poke(serverId: string, to: string, id: string, ts: number, text: string): string | null {
    return oneLine(serverId, to, id) && whole(ts) && typeof text === 'string' ? pokePayload(serverId, to, id, ts, text) : null;
  },
};

/** The bridge the Electron shell (`desktop/preload.js`) puts on `window`; absent in a browser. */
export type DesktopKey = 'mute' | 'deafen';
export type DesktopWord = 'show' | 'mute' | 'deafen' | 'leave' | 'quit' | 'off' | 'live' | 'muted' | 'deaf' | 'tray';
/** What the desktop app says of the key to talk while another program is in front. */
export interface TalkKey {
  /** Said again every quarter of a second while it is held. */
  held: boolean;
  /** `asked`: the desktop was asked for the key and has not answered. `refused`: it is not to be had. */
  state: 'off' | 'asked' | 'on' | 'refused';
  /** What the desktop calls the key it chose, where it is the desktop that chooses; else empty. */
  key: string;
  /** By which name it was asked for, there; absent in an app older than this. */
  asked?: string;
}

/**
 * Why the system's keyring did not seal or open: there is none (`none`), it is locked or was not
 * unlocked (`locked`), it does not answer (`late`), or it is there and does not fit (`wrong`). `asks`:
 * it may ask the person first, and whether it would cannot be told, so it is only used on their word.
 */
export type KeyringWhy = 'none' | 'locked' | 'late' | 'wrong' | 'asks';

export interface DesktopBridge {
  version: string;
  /**
   * Seals the secret of the identity with the system's keyring. The system puts a question to the
   * person only with `ask`. Absent in an app older than this, as is the next.
   */
  seal?(secret: string, ask?: boolean): Promise<{ sealed: string } | { why: KeyringWhy }>;
  /**
   * Opens what was sealed, waiting `ms` at most; what is still waited for goes on with the next
   * call. `quiet`: not if the system would have to ask the person first. `again`: the person asked
   * for another try, for which the app may start anew. The answer's `again` says that it is to be
   * sealed anew, and `asked` that the system had to ask the person first.
   */
  unseal?(sealed: string, how?: { ms?: number; quiet?: boolean; again?: boolean }): Promise<{ text: string; again: boolean; asked?: boolean } | { why: KeyringWhy }>;
  /**
   * What has to be over before a keyring that gives something back is known to have kept it: on
   * Linux, where some have it in their memory only, this run of the computer (`boot:…`); elsewhere
   * this run of the app (`run:…`). Null where the system does not say.
   */
  keyringSince?: string | null;
  /**
   * Empties this page's storage so that nothing written over stays in its file, once `all` of it is
   * kept aside; the page writes it back. False where there is no new file. `storageLeft` is that
   * copy at the next start, null where there is none, false where there is one that could not be
   * read this time, and `storageKept` drops it.
   */
  renewStorage?(all: Record<string, string>): Promise<boolean>;
  storageLeft?: Record<string, string> | false | null;
  storageKept?(): Promise<void>;
  setVoiceState(s: 'off' | 'live' | 'muted' | 'deaf'): void;
  setUnread(n: number): void;
  /** Resolves to the names of the keys that could not be registered. */
  setKeys(keys: Record<DesktopKey, string | null>): Promise<DesktopKey[]>;
  notify(n: { title: string; body: string; tag: string; server: string; channel: string }): void;
  /**
   * How the key to talk can be heard while another program is in front: by looking whether it is
   * down (`look`), from a Wayland desktop that says so (`portal`), or not at all (`none`). Null on
   * a system the app has no way for. Absent in an app older than that, as are the next two.
   */
  talkWay?(): Promise<'look' | 'portal' | 'none' | null>;
  /**
   * The key to hear, null for none: its place, what it types there (for the desktop's own dialog,
   * as are the `words`), and whether there is a call. It is only heard in one.
   */
  setTalkKey?(key: { code: string; types: string | null; call: boolean; words: string } | null): void;
  onTalk?(fn: (t: TalkKey) => void): void;
  /**
   * Starts (true) or stops (false) the taskbar icon blinking. The app starts it only while the
   * window is not focused and stops it when it is. Absent in an app older than the blinking.
   */
  flash?(on: boolean): void;
  /**
   * Linux: starts or stops a virtual microphone that carries the sound of the other programs,
   * for a screen share. Resolves to its label, or null where there is none.
   */
  shareAudio(on: boolean, pick?: string[] | null): Promise<string | null>;
  /**
   * Linux: the programs playing sound right now, by the name the sound system knows them
   * under, each with what it says it plays. Null where sound cannot be picked by program;
   * absent in an app older than the choice.
   */
  shareSources?(): Promise<{ name: string; title: string }[] | null>;
  /** Which of them a running share carries; null for all. Takes effect at once. */
  sharePick?(pick: string[] | null): Promise<boolean>;
  /**
   * What the window is called that the last capture this page asked for shows; null for a whole
   * screen. Told once, then forgotten. Absent where the system names none (Wayland) and in an app
   * older than titles.
   */
  shareTitle?(): Promise<string | null>;
  /**
   * Lets the page open the camera once, within the next seconds: main refuses one that was not
   * asked for in a press. Absent in an app older than cameras, which opens none.
   */
  allowCamera?(): Promise<boolean>;
  /**
   * Linux: whether video is encoded on the graphics card, as asked for (`on`, in effect from the
   * next start) and as the app runs now. Null where the system does that without being asked;
   * absent in an app older than the switch.
   */
  gpuEncoding?(): { on: boolean; running: boolean } | null;
  /** Resolves to whether the choice was kept. */
  setGpuEncoding?(on: boolean): Promise<boolean>;
  /** The colour of the window before the page has loaded: `#rrggbb`, the theme's main surface. */
  setBackground?(colour: string): void;
  /**
   * The app's own words in the language in use: the tray's menu (`show`, `mute`, `deafen`, `leave`,
   * `quit`), its tooltip by voice state (`off`, `live`, `muted`, `deaf`; with it, whether our camera
   * is on or our screen is shared, in at most 40 characters) and what it says the first
   * time the window closes to the tray (`tray`). Absent in an app older than the translations,
   * which speaks English.
   */
  setWords?(words: Record<DesktopWord, string>): void;
  /**
   * Whether this copy of the app can replace itself with a newer one: installed on Windows, or an
   * AppImage in a directory it may write to. Absent in an app older than the updater.
   */
  canUpdate?: boolean;
  /** Whether the app takes this offer: newer, for this system, and signed by the release key it knows. */
  offerSigned?(offer: AppPackage): boolean;
  /**
   * Loads the package a server offers and compares it with the size and hash signed. Only ever
   * called because the user asked. 'refused': not an offer the app takes (not signed, not HTTPS,
   * not newer, not this system's package), or another one is loaded already.
   */
  update?(offer: AppPackage): Promise<'ready' | 'refused' | 'failed'>;
  /** Installs what `update` loaded and starts the app again. False when that did not work. */
  restartToUpdate?(): Promise<boolean>;
  /** How much of the package is loaded, in per cent. */
  onUpdateProgress?(fn: (part: number) => void): void;
  onKey(fn: (k: DesktopKey | 'leave') => void): void;
  onOpen(fn: (o: { server: string; channel: string }) => void): void;
}
declare global {
  interface Window {
    schatterDesktop?: DesktopBridge;
  }
}
