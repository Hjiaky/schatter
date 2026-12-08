import { untrack } from 'svelte';
import { sha256 } from '@noble/hashes/sha2.js';
import { sign, verify, type Identity } from './identity';
import {
  actPayload,
  authPayload,
  deletePayload,
  editPayload,
  ephemeralPayload,
  HISTORY_PAGE,
  MAX_CONTENT_LEN,
  MAX_POKE_LEN,
  messageFits,
  sharedNames,
  MAX_TABLE_DATA,
  MAX_TABLE_USERS,
  messagePayload,
  messagePayloadV2,
  PROTOCOL_VERSION,
  pokePayload,
  pressPayload,
  rankOf,
  reactPayload,
  serverProofPayload,
  signedText,
  type Action,
  type AuditEntry,
  type Ban,
  type CaseItem,
  type CaseState,
  type WornSkin,
  type InviteInfo,
  type MemberInfo,
  type Presence,
  type Reaction,
  type ReactionCount,
  type Soundboard,
  type MetaFields,
  type NotifyLevel,
  type Perm,
  type Channel,
  type ChannelKind,
  type ClientMsg,
  type Dm,
  type Ephemeral,
  type FileEntry,
  type Group,
  type Member,
  type Message,
  type MetaFile,
  type Role,
  type ScreenSlots,
  type ServerInfo,
  type ServerMsg,
  type Storage,
  type VoiceState,
} from './protocol';
import { CHECKED_MAX, THUMB_MAX, bodyUpTo, filedAs, filesLabel, mediaType, parseMetaFiles, pictureType, safeFileName, sha256Hex, stripMetadata, thumbnail } from './files';
import { NO_CASES, applyCases, mendMember, readCases, readCasesGroup, readGain, readItem } from './cases';
import { CHANNEL_ID, MSG_ID, USER_ID, readFrame } from './frames';
import { snippet } from './inbox';
import { plainText } from './markup';
import { PANEL_LIMITS, readPanel } from './panel';
import { forgetJson, formatBytes, loadJson, randomHex, refusedHere, saveJson, shortId, ulid } from './util';
import { CONNECT_TIMEOUT_MS, RETRY_LIMIT, nextRetry } from './retry';
import { t, tn } from './i18n.svelte';
import { commandsPayload, fits, readList, readRun, runMeta, COMMAND_LIMITS, type BotCommands, type Run } from './command';

export interface UiMessage extends Message {
  /** Sent optimistically, not yet confirmed by the server. */
  pending?: boolean;
  /** Set when sending failed; holds the reason. */
  failed?: string;
  /** Signature check result; `null` while it has not run yet. */
  verified: boolean | null;
  /** Id of the message this one replies to. */
  re?: string;
  reactions?: ShownReaction[];
  /**
   * Whether `reactions` is counted from reactions we checked ourselves, each signed by who gave
   * it. Until then the counts are what the server says, and are shown as that.
   */
  reactionsChecked?: boolean;
}

/** One emoji under a message: how many, and from whom once that was checked. */
export interface ShownReaction extends ReactionCount {
  by?: string[];
}

/** The signed reactions of one message, from asking for them until they are counted. */
interface ReactionJob {
  channel: string;
  id: string;
  /** What the server answered; null while it has not. */
  items: Reaction[] | null;
  /** How far the answer is checked. */
  at: number;
  /** Who reacted, by emoji, as far as checked. */
  by: { e: string; users: string[] }[];
  /** Reactions that arrived by themselves since we asked; the answer may or may not know them. */
  live: { user: string; emoji: string; on: boolean }[];
  /** The message went away while we were asking. */
  gone: boolean;
  timer: ReturnType<typeof setTimeout>;
}

/** A file of a message as it is shown: what the author signed, joined with what the server holds. */
export interface ShownFile extends MetaFile {
  /** The server's id for it; absent while the message is still being sent. */
  id?: string;
  /** The name its author signed. */
  name: string;
  /** The name the server has it under now, where that is another: it was renamed, or so the server says. */
  filed?: string;
  /** The server no longer has it (deleted or moved away from this message). */
  gone: boolean;
}

/** A file of an ephemeral message as it is shown. */
export interface EphFile extends MetaFile {
  /** Bytes that arrived; of our own, that were sent. */
  got: number;
  /** A `blob:` address once the file is whole and is what its sender signed. */
  url?: string;
  /** Why it will not arrive. */
  error?: string;
}

/**
 * An ephemeral message: held in this tab's memory only, and gone at the time its author chose,
 * when the page is reloaded, or when dismissed. Nothing of it is written to browser storage.
 */
export interface EphItem {
  id: string;
  channel: string;
  author: string;
  content: string;
  /** For its place among messages: when the server passed it on (our own: when we sent it). */
  at: number;
  /** When it goes, on this device's clock. */
  until: number;
  files: EphFile[];
  /** This tab sent it. */
  mine: boolean;
  /** Ours: how many other people the server handed it to. */
  to?: number;
  /** Ours: its files are still going out. */
  sending?: boolean;
  /** Ours: why it was not (wholly) sent. */
  failed?: string;
  /** Until when, on this device's clock, its id is remembered once it is gone: as long as it could be handed out again (R11-4). */
  forgetAt?: number;
}

/** Bytes of other people's ephemeral files this connection holds at once, whatever the server says. */
const EPH_HELD_MAX = 64 * 1024 * 1024;
/** Bytes of other people's ephemeral files held at once, arriving and whole, until they go. */
const EPH_KEPT_MAX = 128 * 1024 * 1024;
const EPH_ITEMS_MAX = 200;
/** Ephemeral messages held at once from one author, so that one cannot take all the room. */
const EPH_AUTHOR_MAX = 20;
/** How far an author's clock may be from ours before an ephemeral message counts as old. */
const EPH_SLACK_MS = 10 * 60 * 1000;
/** Ephemeral messages remembered as shown, so that none is shown twice. */
const EPH_SEEN_MAX = 4096;
const EPH_PIECE_MAX = 192 * 1024;
const EPH_ACK_MS = 30000;
/** Ids of ephemeral messages that went (dismissed or run out), remembered while a server could hand them out again (R11-4). */
const EPH_GONE_MAX = 1000;

function toBase64(bytes: Uint8Array): string {
  let s = '';
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

/** Throws on what is not base64. */
function fromBase64(text: string): Uint8Array {
  const s = atob(text);
  const out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i);
  return out;
}

/** The files an ephemeral message's `meta` lists; null when it is anything but `{"files":[…]}` of valid files. */
function parseEphFiles(meta: string | undefined): MetaFile[] | null {
  if (meta === undefined) return [];
  try {
    const m = JSON.parse(meta) as unknown;
    if (typeof m !== 'object' || m === null || Array.isArray(m)) return null;
    const raw = (m as Record<string, unknown>).files;
    if (Object.keys(m).some((k) => k !== 'files') || !Array.isArray(raw)) return null;
    const files = parseMetaFiles(raw);
    return files.length > 0 && files.length === raw.length ? files : null;
  } catch {
    return null;
  }
}

/** The id of the conversation of two members, as the server derives it. */
function dmChannelId(serverId: string, a: string, b: string): string {
  const [low, high] = a <= b ? [a, b] : [b, a];
  const digest = sha256(new TextEncoder().encode(`schatter-dm-v1\n${serverId}\n${low}\n${high}`));
  return Array.from(digest.subarray(0, 12), (x) => x.toString(16).padStart(2, '0')).join('');
}

/** Whether `key` signed `text`; false where there was nothing that could have been signed (`signedText`). */
const signedBy = (key: string, text: string | null, sig: string): boolean => text !== null && verify(key, text, sig);

/** Where a file is, as the server states it: folder and name as one string. */
const placeOf = (f: FileEntry) => (f.folder === '/' ? '' : f.folder) + '/' + f.name;

/** `meta` as compact JSON, or undefined if it would say nothing. */
function encodeMeta(fields: MetaFields): string | undefined {
  const out: MetaFields = {};
  if (fields.re) out.re = fields.re;
  if (fields.at?.length) out.at = [...new Set(fields.at)].slice(0, 20);
  if (fields.all) out.all = true;
  if (fields.here) out.here = true;
  if (fields.files?.length) out.files = fields.files;
  if (fields.dir && fields.dir !== '/') out.dir = fields.dir;
  if (fields.game) out.game = fields.game;
  return Object.keys(out).length > 0 ? JSON.stringify(out) : undefined;
}

function decodeMeta(meta: string | undefined): MetaFields {
  if (!meta) return {};
  try {
    const m = JSON.parse(meta) as Record<string, unknown>;
    return {
      re: typeof m.re === 'string' ? m.re : undefined,
      at: Array.isArray(m.at) ? m.at.filter((x): x is string => typeof x === 'string') : undefined,
      all: m.all === true,
      here: m.here === true,
      files: m.files === undefined ? undefined : parseMetaFiles(m.files),
      dir: typeof m.dir === 'string' ? m.dir : undefined,
    };
  } catch {
    return {};
  }
}

/**
 * What is shown of a message someone replied to; null if it is gone, `unsigned` if what the
 * server sent for it is not what its author signed.
 */
export type Preview = { author: string; content: string; meta?: string } | 'unsigned' | null;

type Cursor = 'newest' | 'before' | 'after' | 'around';

export interface ChannelLog {
  items: UiMessage[];
  /** Whether older messages exist on the server. */
  more: boolean;
  /**
   * Whether newer messages exist beyond what is loaded: the view was moved
   * to an older place and does not follow the conversation.
   */
  moreAfter: boolean;
  loaded: boolean;
  loading: boolean;
}

export type ConnStatus = 'connecting' | 'ready' | 'offline' | 'needs_invite' | 'error';

export interface ConnHooks {
  identity(): Identity;
  isViewing(conn: ServerConn, channelId: string): boolean;
  onReady(conn: ServerConn): void;
  /**
   * The connection broke, or it gave up. It tries again by itself unless its `status` is
   * `error` or `needs_invite` by now: then nothing more comes of it until the user acts.
   */
  onDisconnected(conn: ServerConn): void;
  onInfo(conn: ServerConn): void;
  /** An ephemeral message arrived in a channel we are not looking at. */
  onEphemeral(conn: ServerConn, e: Ephemeral): void;
  /** A message arrived that we are not looking at. `ping`: it mentions us. */
  onUnseen(conn: ServerConn, m: Message, ping: boolean): void;
  /** We left the server: it is to be forgotten, not reconnected to. */
  onLeft(conn: ServerConn): void;
  onVoiceAnswer(conn: ServerConn, sdp: string): void;
  onVoiceOffer(conn: ServerConn, sdp: string, screen: ScreenSlots | undefined): void;
  onScreenCodecs(conn: ServerConn, accepts: string[]): void;
  onVoiceClosed(conn: ServerConn, reason: string): void;
  /** The server would not let us into voice (`join`) or share a screen. */
  onVoiceRefused(conn: ServerConn, what: 'join' | 'share', message: string): void;
  onVoiceState(conn: ServerConn, state: VoiceState, prev: VoiceState | undefined): void;
  /** Someone asks for our attention. */
  onPoke(conn: ServerConn, poke: Poke): void;
  /** Who sits at a table we asked to sit at; none: it is over for us. */
  onTable(conn: ServerConn, id: string, channel: string, users: string[]): void;
  /** What someone seated at a table of ours sent there. */
  onTableData(conn: ServerConn, id: string, from: string, data: Uint8Array): void;
  /** The server refused something about a table of ours. */
  onTableError(conn: ServerConn, id: string, message: string): void;
  /** Someone else gave a reaction to a message of ours, or took one back; checked against their signature. */
  onReactionToMine(conn: ServerConn, r: ReactionToMine): void;
  /** A channel was read up to its newest message, here or on another device. */
  onChannelRead(conn: ServerConn, channelId: string): void;
  /** A message was deleted. */
  onMessageGone(conn: ServerConn, channelId: string, id: string): void;
  /** Whether photos lose their location data before an upload. */
  stripLocation(): boolean;
}

/** A poke that reached us, signed by `from` for us. */
export interface Poke {
  id: string;
  from: string;
  text: string;
  /** When it arrived here. */
  at: number;
}

/** A reaction to a message of ours, by someone else. */
export interface ReactionToMine {
  channel: string;
  id: string;
  user: string;
  emoji: string;
  on: boolean;
  /** A few words of the message. */
  text: string;
}

/**
 * Messages of ours remembered, by server, so that a reaction to one is known as such while its
 * channel is not loaded, also after a reload. An older one gives way to a newer.
 */
const MINE_MAX = 500;

// What a server can make this side keep. The numbers are the Rust core's (`core/src/session.rs`,
// `core/src/state.rs`), so that both clients take the same from a server; they are far above
// what a server has (500 channels, 50 messages a page) and only keep one from growing what is
// held here one frame at a time, without end.
/**
 * The longest frame that is read, in UTF-16 units, which are never more than its bytes. `ready`
 * lists every member and is the largest by far; a server ends a connection it has more than
 * 8 MB waiting for (`MAX_BACKLOG_BYTES`), so no frame of an honest one comes near this. The
 * browser has the frame in memory by the time it is seen here: the bound keeps it from being
 * parsed into many times that and taken into the state.
 */
const MAX_FRAME = 16 * 1024 * 1024;
const MAX_MEMBERS = 200_000;
const MAX_CHANNELS = 2_000;
const MAX_DMS = 10_000;
/** Names kept of people who are not members, and people asked after on one connection. */
const MAX_FORMER = 10_000;
/** Messages kept of a channel as they arrive, and taken from one page. Older ones are let go and can be asked for again. */
const MAX_LOG = 2_000;
/** The longest id anything is kept under; a key is 64 characters. */
const MAX_KEY = 128;
/** Different reactions kept on one message, and the longest one, as the core keeps. */
const MAX_REACTIONS = 64;
const MAX_EMOJI = 64;
/** The most entries of each list a server adds to one frame at a time. */
/** What bots read is kept for as many bots as are asked after on one connection, with room to spare. */
const MAX_BOT_READS = 256;
const KEPT = {
  members: MAX_MEMBERS,
  formerNames: MAX_FORMER,
  voice: MAX_MEMBERS,
  presence: MAX_MEMBERS,
  memberInfo: MAX_MEMBERS,
  botReads: MAX_BOT_READS,
} as const;
type Kept = keyof typeof KEPT;

/** A press of ours waiting for its bot (feature `press`). */
export interface Pressing {
  /** The press's own id, which the server's answer names. */
  id: string;
  channel: string;
  /** The button, or the option of a choice, pressed. */
  button: string;
  /** Whose panel it is. */
  bot: string;
}
/** How a press ended without an answer: nobody took it, or nothing came back. */
export interface PressEnd {
  bot: string;
  why: 'offline' | 'silent';
}
/** How long a press waits for its bot before it says that no answer came. */
export const PRESS_WAIT_MS = 15_000;
/** Presses waiting at once, and ends remembered: one per panel, each over in seconds. */
const MAX_PRESSING = 16;
const MAX_PRESS_ENDED = 64;

/** Pokes shown at once; an older one gives way to a newer. */
const MAX_POKES_SHOWN = 4;
/** Tables a connection may hear of at once, as the core keeps; a server seats a member at four. */
const MAX_TABLES = 16;
/** Poke ids remembered, so that one passed on again rings once. */
const MAX_POKES_SEEN = 200;

/** One line someone else wrote, to be shown on its own: no control characters, no turning around. */
const POKE_TEXT_OK = /^[^\p{Cc}\u2028\u2029\u202a-\u202e\u2066-\u2069]*$/u;

const PINS_KEY = 'schatter.pins';
/**
 * Messages one channel's log holds at most (fix-10: R16-3). Past it the end the person is not
 * looking at goes, and is marked as there to fetch again (`more`, `moreAfter`).
 */
export const LOG_MAX = MAX_LOG;
/** Channels whose logs are kept at once; the one used longest ago goes first. */
export const LOGS_MAX = 24;
/** Names of former members held at once (fix-10: R16-6). */
const FORMER_MAX = 10000;
/** Members a server may list (`ready` and `member` frames alike). */
const MEMBERS_MAX = 100_000;
/** A connection that stays ready this long counts as one that worked: the next failure waits from the start (R16-7). */
export const READY_STABLE_MS = 30_000;
const PENDING_SEQ = Number.MAX_SAFE_INTEGER;
const SEND_TIMEOUT_MS = 15000;
// Asking who reacted draws on the member's budget for reading (twenty requests at once, eight
// more a second, shared with history and by every window the person has open). It is kept to a
// fraction of that: a few at once, then two a second.
const REACT_BURST = 5;
const REACT_EVERY_MS = 500;
const REACT_TIMEOUT_MS = 10000;
/** Different emoji one message is shown with; what the server allows. */
const REACT_EMOJI = 20;
/** How many of those who gave a reaction are named. */
export const REACT_NAMES = 12;

/** A conversation, in the shape everything else knows channels by. */
const dmChannel = (dm: Dm): Channel => ({
  id: dm.channel,
  name: '',
  kind: 'dm',
  position: 0,
  last_seq: dm.last_seq,
  read_seq: dm.read_seq,
  peer: dm.peer,
  archived: dm.archived,
  can: ['view', 'send', 'react'],
});

const sortChannels = (list: Channel[]) =>
  [...list].sort((a, b) => a.position - b.position || a.name.localeCompare(b.name));

/** One connection to one Schatter server, with all of its reactive state. */
/**
 * A clock that does not by itself keep a program running. A browser has no such thing; under
 * Node, where the checks make connections and never end them, a running clock would keep a
 * check from ever finishing.
 */
const quiet = <T>(timer: T): T => {
  (timer as { unref?: () => void }).unref?.();
  return timer;
};

export class ServerConn {
  readonly base: string;
  readonly host: string;

  status = $state<ConnStatus>('offline');
  /**
   * Why the status is `error` or `needs_invite`, for the person. `offline` has no reason: it is
   * being tried again. A server that could not be reached `RETRY_LIMIT` times in a row is an
   * `error` with the code `unreachable`: it is not tried again until the person asks.
   */
  error = $state<string | null>(null);
  errorCode = $state<string | null>(null);
  /** Transient, non-fatal error from the server (shown as a toast). */
  notice = $state<string | null>(null);

  info = $state<ServerInfo | null>(null);
  /** Last known name, shown while offline. */
  cachedName = $state('');
  me = $state<Member | null>(null);
  channels = $state<Channel[]>([]);
  members = $state<Record<string, Member>>({});
  /** Names of authors who are not members (anymore). */
  formerNames = $state<Record<string, string>>({});
  /** Voice occupancy by user id (only users currently in a channel). */
  voice = $state<Record<string, VoiceState>>({});
  logs = $state<Record<string, ChannelLog>>({});
  /** Ephemeral messages by channel, in the order they came. */
  ephemeral = $state<Record<string, EphItem[]>>({});
  /** Ephemeral messages that came while we looked elsewhere, by channel. */
  ephUnseen = $state<Record<string, number>>({});
  lastRead = $state<Record<string, number>>({});
  groups = $state<Group[]>([]);
  soundboard = $state<Soundboard>({ slots: { member: 0, mod: 0, admin: 0 }, sounds: [] });
  /** People whose direct messages we refuse and whose messages we fold away. */
  blocked = $state<string[]>([]);
  /** Whether anyone may start a conversation with us. */
  dmOpen = $state(true);
  /** Access lists by channel (`''`: server defaults), as last fetched. Admins. */
  acl = $state<Record<string, Partial<Record<Perm, string[]>>>>({});
  /**
   * The lists of commands of the bots that may see the place last asked about (feature
   * `commands`), each signed by its bot and read strictly: one place at a time, asked for again
   * whenever the palette opens. `bots` is null while the answer is on its way.
   */
  commands = $state<{ channel: string; bots: BotCommands[] | null } | null>(null);
  /** Unread messages that ping us, per channel. */
  mentions = $state<Record<string, number>>({});
  /** Notification level by scope (`server` or a channel id). */
  prefs = $state<Record<string, NotifyLevel>>({});
  activeChannel = $state<string | null>(null);
  /** The channel last open here: where the server's own view goes back to after a conversation. */
  lastText: string | null = null;
  /** Most recently created invite code (response to `invite_create`). */
  lastInvite = $state<string | null>(null);
  /** Why the server would not make the invite that was asked for last. */
  inviteError = $state<string | null>(null);
  private inviteAct: string | null = null;
  /** Links made in this session, by their options, to hand out again instead of making more. */
  private invitesMade = new Map<string, { code: string; until: number }>();
  private inviteAsked: { key: string; until: number } | null = null;
  /** The options of the invite being made right now, so that it is asked for once. */
  private invitePending: string | null = null;
  /** The last invite for a bot made here, and the action asking for one, while it is on its way. */
  botInvite = $state<{ code: string; until: number } | null>(null);
  botInviteError = $state<string | null>(null);
  private botInviteAct: string | null = null;
  private botInviteLife = 0;
  /** An edit the server refused: the message and the text, for the composer to take back. */
  editRefused = $state<{ channel: string; id: string; content: string } | null>(null);
  private edits = new Map<string, string>();
  // What moderators can look up; filled on request.
  invites = $state<InviteInfo[]>([]);
  bans = $state<Ban[]>([]);
  audit = $state<{ entries: (AuditEntry & { verified: boolean | null })[]; more: boolean }>({
    entries: [],
    more: false,
  });
  memberInfo = $state<Record<string, MemberInfo>>({});
  /** How members are connected, as last asked. */
  presence = $state<Record<string, Presence>>({});
  /** The channels each bot reads, of those we may view, as last asked (feature `bot_invite`). */
  botReads = $state<Record<string, string[]>>({});
  private botReadsAsked = new Set<string>();
  /** Replied-to messages that are not in the loaded part of a channel. */
  previews = $state<Record<string, Preview>>({});
  /**
   * Panels kept at the top of each channel (feature `kept`; docs/design/bots-proposal.md, section
   * 14.2), the one kept first first: only of channels we see, at most three each, one per bot, each
   * signed by its author, a member marked a bot now, and carrying a panel. Kept up from edits,
   * deletions and member frames as the server keeps its own.
   */
  kept = $state<Record<string, Message[]>>({});
  /** Message the view should scroll to and mark, after a jump. */
  highlight = $state<string | null>(null);
  /** The browser's view of each channel's files, as last asked; empty while the browser is closed. */
  fileEntries = $state.raw<Record<string, FileEntry[]>>({});
  /** Bytes kept and allowed; admins only. */
  storage = $state<Storage | null>(null);
  /** What we have of cases: how many unopened, our items, the one we wear. Read strictly from what the server says. */
  cases = $state<CaseState>(NO_CASES);
  /**
   * Time towards the next case as best known here: what the server last said (it says so only on
   * `ready` and when a case is earned), plus every second since in which it counts (`casesCounting`).
   * Kept on the connection, so the timer in the collection does not start over when reopened.
   */
  caseMs = $state(0);
  private caseClock = quiet(
    setInterval(() => {
      const most = this.caseStepMs;
      if (most !== null && this.casesCounting) this.caseMs = Math.min(most, this.caseMs + 1000);
    }, 1000),
  );
  /** The group whose members earn cases, or null while nobody does. */
  casesGroup = $state<string | null>(null);
  /** What was in the case opened last from here, until the next one is asked for. */
  caseOpened = $state<CaseItem | null>(null);
  /** Why the server did not open the case we asked it to open: its code. Emptied when one is asked for. */
  caseRefused = $state<string | null>(null);
  /** The cases that came last, and where from, with a number that goes up each time so that the same news twice is seen twice. */
  caseGain = $state<{ n: number; by: 'time' | 'gift'; serial: number } | null>(null);

  invite: string | undefined;
  claim: string | undefined;

  private hooks: ConnHooks;
  /** How many entries each list in `KEPT` has: counting 200 000 keys on every frame would cost more than the frame. */
  private held: Record<Kept, number> = { members: 0, formerNames: 0, voice: 0, presence: 0, memberInfo: 0, botReads: 0 };
  private ws: WebSocket | null = null;
  private phase: 'hello' | 'auth' | 'ready' = 'hello';
  private clientNonce = '';
  /**
   * The server's id as the challenge of this connection proved it. `info` only ever carries this
   * id: it is what the address is pinned to and what every signature we make or check is bound to.
   */
  private provenId: string | null = null;
  /** Attempts in a row that did not reach the server; the next one waits longer (retry.ts). */
  failures = $state(0);
  readonly retryLimit = RETRY_LIMIT;
  private timer: ReturnType<typeof setTimeout> | null = null;
  /** Ends an attempt that has not been let in after `CONNECT_TIMEOUT_MS`. */
  private attemptTimer: ReturnType<typeof setTimeout> | null = null;
  /** Sets `failures` back to 0 once a connection stayed ready for `READY_STABLE_MS`. */
  private stableTimer: ReturnType<typeof setTimeout> | null = null;
  private disposed = false;
  /** Ephemeral messages shown already (author and id), and until when each still counts as of now. */
  private ephSeen = new Map<string, number>();
  /** Pieces of ephemeral files on their way in, by message and file. Not reactive: they can be megabytes. */
  private ephParts = new Map<string, Uint8Array[][]>();
  /** Bytes of incoming ephemeral files being held. */
  private ephHeld = 0;
  /** Bytes of other people's ephemeral files held whole, as `blob:` addresses. */
  private ephKept = 0;
  private ephTimers = new Map<string, ReturnType<typeof setTimeout>>();
  /** Ephemeral messages that went, by id: until when a server could still hand them out as fresh. */
  private ephGone = new Map<string, number>();
  /** The answer an ephemeral message of ours waits for: `eph_sent`, then an `eph_ack` per piece. */
  private ephWaits = new Map<string, { ok: (v: { to: number; relay: boolean } | null) => void; fail: (e: Error) => void }>();
  /** Live messages that arrived while the first history page was loading. */
  private buffered = new Map<string, Message[]>();
  /** Which page the history request in flight asked for, per channel. */
  private historyCursor = new Map<string, Cursor>();
  /** The messages we asked for to show above a reply, with the channel we asked in. */
  private askedPreviews = new Map<string, string>();
  private previewQueue = new Map<string, string[]>();
  /** Answers to that, waiting for their signature to be checked. */
  private previewChecks: Message[] = [];
  private jumpTarget: string | null = null;
  /** Messages of ours, the one remembered first first; see `MINE_MAX`. Loaded for one server and identity. */
  private mine = new Map<string, { channel: string; text: string }>();
  private mineFor = '';
  private mineTimer: ReturnType<typeof setTimeout> | null = null;
  private verifyQueue: { channel: string; id: string }[] = [];
  private verifyScheduled = false;
  private sendTimers = new Map<string, ReturnType<typeof setTimeout>>();
  /** The tables this connection asked to sit at, and who the server last said sits there. */
  private tables = new Map<string, string[]>();
  /** The messages on screen whose reaction counts are still the server's word, the first one first. */
  private reactWanted: { channel: string; ids: string[] } = { channel: '', ids: [] };
  /** The one whose signed reactions are being fetched or checked; one at a time. */
  private reactJob: ReactionJob | null = null;
  /** Fetches that came to nothing, by message: after two it is left as it is. */
  private reactTries = new Map<string, number>();
  /** Fetches in a row that got no answer; after three the server is not asked again on this connection. */
  private reactSilent = 0;
  private reactTokens = REACT_BURST;
  private reactStamp = 0;
  private reactTimer: ReturnType<typeof setTimeout> | null = null;
  /** Ids whose name we already asked the server for. */
  private askedNames = new Set<string>();
  private nameQueue: string[] = [];
  /** Channel of each file act we sent, by act id. */
  private fileActs = new Map<string, string>();
  /** Whether the file browser is open; an answer that arrives after it closed is dropped. */
  private filesOpen = false;
  private leaveId: string | null = null;
  /** Whom we asked to open a conversation with, to show it once it exists. */
  private pendingDm: string | null = null;
  private readTimers = new Map<string, ReturnType<typeof setTimeout>>();
  /** Cursor of the audit log page being loaded; null for the first page. */
  private auditBefore: number | null = null;
  /** Whether a page of the audit log was asked for and has not come (R16-6). */
  private auditPending = false;
  /** Whom we asked how they are connected, and who they are; answers about others are dropped (R16-6). Few at a time. */
  private presenceAsked = new Set<string>();
  private infoAsked = new Set<string>();
  /** Channels whose access lists we asked for. */
  private aclAsked = new Set<string>();
  /** Where the server says to go on from: past entries it did not show. */
  private auditNext: number | null = null;
  /** Uploads waiting for the server's ticket, by the id of their `file_begin`. */
  private tickets = new Map<string, { ok(url: string): void; fail(e: Error): void }>();
  /** Uploads running now, and those waiting for one of them to end. */
  private uploading = 0;
  private uploadQueue: (() => void)[] = [];
  /** Thumbnails already fetched and checked, by hash. */
  private checked = new Map<string, Promise<string>>();
  /** Secret the server wants on every file address. */
  private fileKey = '';

  constructor(base: string, hooks: ConnHooks, cachedName = '') {
    this.base = base;
    this.host = new URL(base).host;
    this.hooks = hooks;
    this.cachedName = cachedName;
  }

  get name(): string {
    return this.info?.name || this.cachedName || this.host;
  }

  get wsUrl(): string {
    return this.base.replace(/^http/i, 'ws') + '/ws';
  }

  get textChannels(): Channel[] {
    return this.channels.filter((c) => c.kind === 'text');
  }

  /** Conversations in the list, the most recently active first. */
  get dmChannels(): Channel[] {
    return this.channels.filter((c) => c.kind === 'dm' && !this.isArchived(c)).sort((a, b) => b.last_seq - a.last_seq);
  }

  /** Conversations that were put away. */
  get archivedDms(): Channel[] {
    return this.channels.filter((c) => this.isArchived(c)).sort((a, b) => b.last_seq - a.last_seq);
  }

  /**
   * A conversation is archived for as long as nothing was written in it since it was put away.
   * This is the one place that decides it: a message from either side moves `last_seq` past the
   * mark and so brings the conversation back, here and on every other device.
   */
  isArchived(c: Channel): boolean {
    return c.kind === 'dm' && typeof c.archived === 'number' && c.last_seq <= c.archived;
  }

  /** What to call a channel: its name, or for a conversation the other person's. */
  channelLabel(c: Channel | undefined): string {
    if (!c) return '…';
    return c.kind === 'dm' ? this.memberName(c.peer ?? '') : c.name;
  }

  get voiceChannels(): Channel[] {
    return this.channels.filter((c) => c.kind === 'voice');
  }

  /**
   * Whether a channel is written in. A voice channel is where the server lists `voice_text`:
   * it is then a text channel as well, with its history, what is unread in it and its files.
   */
  hasChat(c: Channel | undefined): boolean {
    return !!c && (c.kind !== 'voice' || this.has('voice_text'));
  }

  /** We are an admin or the owner. Whatever asks "admin or above" asks this. */
  get canManage(): boolean {
    return this.me?.role === 'owner' || this.me?.role === 'admin';
  }

  /** Channels whose files we may manage in the browser: those written in, but no conversation. */
  get managedChannels(): Channel[] {
    if (!this.has('files')) return [];
    return this.channels.filter((c) => c.kind !== 'dm' && this.hasChat(c) && this.can(c.id, 'manage_messages'));
  }

  /** Whether we may rename, move or delete a file of this uploader: the rule for deleting messages. */
  canActOnFile(uploader: string): boolean {
    if (uploader === this.me?.id) return true;
    const mine = rankOf(this.me?.role ?? 'member');
    // A former member counts as lowest.
    const theirs = rankOf(this.members[uploader]?.role ?? 'member');
    return theirs < mine || (mine < 1 && theirs === 0);
  }

  get canModerate(): boolean {
    return !!this.me && rankOf(this.me.role) >= 1 && this.has('mod');
  }

  /** Whether this server can be told about bots by us here: who is one, and invites for them. */
  get canManageBots(): boolean {
    return this.canManage && this.has('bot') && this.has('bot_invite') && this.has('act');
  }

  /** The members an admin marked as programs, by name. */
  get bots(): Member[] {
    return Object.values(this.members)
      .filter((m) => m.bot)
      .sort((a, b) => a.name.localeCompare(b.name));
  }

  get canInvite(): boolean {
    if (!this.me) return false;
    if (!this.has('mod')) return this.canManage;
    return rankOf(this.me.role) >= 1 || (!!this.info?.member_invites && !this.timedOutUntil);
  }

  /** When our own timeout ends, or null if we are not timed out. */
  get timedOutUntil(): number | null {
    return this.me?.muted_until ?? null;
  }

  /** Whether we may moderate this person: only someone strictly below us. */
  outranks(userId: string): boolean {
    if (!this.me || !this.canModerate || userId === this.me.id) return false;
    const them = this.members[userId];
    return rankOf(this.me.role) > (them ? rankOf(them.role) : 0);
  }

  /** Whether we may delete this message: our own, or as a moderator. */
  canDelete(m: UiMessage): boolean {
    if (!this.has('mod') || m.pending || m.failed) return false;
    if (m.author === this.me?.id) return true;
    if (!this.has('acl')) return this.outranks(m.author);
    // With access lists: whoever may manage messages here, over anyone
    // who does not outrank them.
    const mine = rankOf(this.me?.role ?? 'member');
    const theirs = rankOf(this.members[m.author]?.role ?? 'member');
    return this.can(m.channel, 'manage_messages') && (theirs < mine || (mine < 1 && theirs === 0));
  }

  /** Whether we may do `perm` in a channel. */
  can(channelId: string, perm: Perm): boolean {
    const allowed = this.channel(channelId)?.can;
    return allowed === undefined || allowed.includes(perm);
  }

  get hasUnread(): boolean {
    return this.channels.some((c) => this.isUnread(c));
  }

  /** Unread in the server's own channels; direct messages have their own place in the rail. */
  get channelsUnread(): boolean {
    return this.channels.some((c) => c.kind !== 'dm' && this.isUnread(c));
  }

  /** Unread messages that ping us in the server's own channels, not in direct messages. */
  get channelMentions(): number {
    return this.channels.reduce((sum, c) => sum + (c.kind === 'dm' ? 0 : (this.mentions[c.id] ?? 0)), 0);
  }

  /** Unread messages that ping us, on the whole server. */
  get mentionTotal(): number {
    return Object.values(this.mentions).reduce((a, b) => a + b, 0);
  }

  /** When to notify for a channel: its own setting, else the server's. */
  notifyLevel(channelId: string): NotifyLevel {
    // Someone writing to us directly is always worth telling, unless muted.
    if (this.channel(channelId)?.kind === 'dm') return this.prefs[channelId] ?? 'all';
    return this.prefs[channelId] ?? this.prefs.server ?? 'mentions';
  }

  /** `level: null` goes back to the default for that scope. */
  setNotify(scope: string, level: NotifyLevel | null): void {
    this.send({ t: 'notify_set', scope, level });
  }

  isUnread(c: Channel): boolean {
    return this.hasChat(c) && (c.last_seq > (this.lastRead[c.id] ?? 0) || !!this.ephUnseen[c.id]);
  }

  channel(id: string | null): Channel | undefined {
    return id ? this.channels.find((c) => c.id === id) : undefined;
  }

  occupants(channelId: string): VoiceState[] {
    const out = Object.values(this.voice).filter((v) => v.channel === channelId);
    return out.sort((a, b) => this.memberName(a.user).localeCompare(this.memberName(b.user)));
  }

  /** Why nobody hears this person in voice, if so: the channel lets them only listen, or a moderator muted them. */
  silenced(st: VoiceState): 'channel' | 'moderator' | null {
    // A server from before `listen_only` says `gagged` for both. For ourselves, what the
    // channel lets us do tells them apart.
    const ours = st.user === this.me?.id && st.channel !== null && !this.can(st.channel, 'speak');
    if (st.listen_only || ours) return 'channel';
    return st.gagged ? 'moderator' : null;
  }

  /** Address of the picture with this hash on this server. */
  pictureUrl(hash: string | undefined): string | undefined {
    return hash ? `${this.base}/api/avatar/${hash}` : undefined;
  }

  avatarOf(user: string): string | undefined {
    return this.pictureUrl(this.members[user]?.avatar);
  }

  get iconUrl(): string | undefined {
    return this.pictureUrl(this.info?.icon);
  }

  /** Largest picture this server takes: bytes of the file, pixels a side. */
  get pictureLimits(): [number, number] {
    return [this.info?.limits?.avatar ?? 256 * 1024, this.info?.limits?.avatar_side ?? 1024];
  }

  /** Whether an admin of this server marked them as a program. */
  isBot(user: string): boolean {
    return this.members[user]?.bot === true;
  }

  memberName(id: string): string {
    return this.members[id]?.name ?? this.formerNames[id] ?? `${id.slice(0, 8)}…`;
  }

  /** Goes up with every change to who is called what. */
  private namesChanged = $state(0);
  private sameNameAt = -1;
  private sameNameIds = new Set<string>();

  /**
   * Whose name someone else bears too, among the members and those whose names are kept; see
   * `sharedNames`. Worked out once per change and not per name that is shown, and without
   * making whoever asks depend on every name there is.
   */
  private get sameName(): Set<string> {
    const at = this.namesChanged;
    if (at !== this.sameNameAt) {
      this.sameNameAt = at;
      this.sameNameIds = untrack(() => {
        const names = new Map<string, unknown>(Object.entries(this.formerNames));
        for (const [id, m] of Object.entries(this.members)) names.set(id, m?.name);
        return sharedNames(names);
      });
    }
    return this.sameNameIds;
  }

  /** The start of `id`'s key, to stand beside their name where the name alone does not say who they are. */
  nameTag(id: string): string | undefined {
    return this.sameName.has(id) ? shortId(id) : undefined;
  }

  /**
   * Whether the server offers a capability beyond protocol v1. Replies, mentions and files
   * travel in a message's signed `meta`, which is what `msg2` stands for: a server that lists
   * one of them without it could not take what they send, so there they are not offered.
   */
  has(feature: string): boolean {
    const features = this.info?.features;
    if (!features?.includes(feature)) return false;
    return features.includes('msg2') || !['reply', 'mention', 'files'].includes(feature);
  }

  /**
   * Whether this server has the role between guest and moderator. One that lists the feature has;
   * so has one from just before the feature was named, which shows by someone bearing the role.
   * On any other, nobody is a guest, and taking a role away makes someone a plain member again.
   */
  get hasRegular(): boolean {
    return this.has('regular') || Object.values(this.members).some((m) => m.role === 'regular');
  }

  connect(): void {
    if (this.disposed) return;
    this.clearTimer();
    this.closeSocket();
    this.status = 'connecting';
    this.phase = 'hello';
    // Also a server that was on the list before the rule was: asked here, where every attempt starts.
    const refused = refusedHere(this.base);
    let ws: WebSocket;
    try {
      if (refused) throw new Error(refused);
      ws = new WebSocket(this.wsUrl);
    } catch {
      this.fatal(
        'unreachable',
        refused === 'app' ? t('core.conn.httpsOnlyApp') : refused ? t('core.conn.httpsOnly') : t('core.conn.badAddress'),
      );
      return;
    }
    this.ws = ws;
    // A host that swallows the connection would leave it `connecting` for minutes: it counts as
    // an attempt that failed, like one refused.
    this.attemptTimer = setTimeout(() => {
      this.attemptTimer = null;
      if (this.ws !== ws || this.phase === 'ready') return;
      this.closeSocket();
      this.onClosed();
    }, CONNECT_TIMEOUT_MS);
    ws.onopen = () => {
      if (this.ws !== ws) return;
      this.clientNonce = randomHex(32);
      this.sendRaw({ t: 'hello', nonce: this.clientNonce });
    };
    ws.onmessage = (ev) => {
      if (this.ws !== ws || typeof ev.data !== 'string' || ev.data.length > MAX_FRAME) return;
      let msg: ServerMsg | null;
      try {
        // Read, not cast: a frame that does not have the shape it says it has is dropped here (frames.ts).
        msg = readFrame(JSON.parse(ev.data), this.info);
      } catch {
        return;
      }
      if (!msg) return;
      try {
        this.handle(msg);
      } catch (err) {
        console.error('[schatter] failed to handle frame', msg, err);
      }
    };
    ws.onclose = () => {
      if (this.ws !== ws) return;
      this.ws = null;
      this.onClosed();
    };
  }

  /** Reconnect right away, clearing a fatal state. */
  reconnect(): void {
    this.failures = 0;
    this.error = null;
    this.errorCode = null;
    this.connect();
  }

  submitInvite(code: string): void {
    this.invite = code;
    this.reconnect();
  }

  /** Accept a changed server identity (the user explicitly chose to). */
  trustNewIdentity(): void {
    const pins = loadJson<Record<string, string>>(PINS_KEY, {});
    delete pins[this.base];
    saveJson(PINS_KEY, pins);
    this.reconnect();
  }

  dispose(): void {
    this.disposed = true;
    clearInterval(this.caseClock);
    this.clearTimer();
    this.clearStableTimer();
    this.closeSocket();
    for (const t of this.sendTimers.values()) clearTimeout(t);
    this.sendTimers.clear();
    for (const list of Object.values(this.ephemeral)) for (const e of [...list]) this.dismissEphemeral(e.id);
    this.status = 'offline';
  }

  private closeSocket(): void {
    this.clearAttemptTimer();
    const ws = this.ws;
    this.ws = null;
    if (ws) {
      ws.onopen = ws.onmessage = ws.onclose = ws.onerror = null;
      try {
        ws.close();
      } catch {
        /* already closed */
      }
    }
  }

  private clearTimer(): void {
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
  }

  private clearAttemptTimer(): void {
    if (this.attemptTimer) clearTimeout(this.attemptTimer);
    this.attemptTimer = null;
  }

  private clearStableTimer(): void {
    if (this.stableTimer) clearTimeout(this.stableTimer);
    this.stableTimer = null;
  }

  private onClosed(): void {
    this.clearAttemptTimer();
    this.clearStableTimer();
    // Whatever was asked for on this connection and not answered will not be.
    this.tables.clear();
    this.invitePending = null;
    this.inviteAsked = null;
    const wasReady = this.phase === 'ready';
    this.phase = 'hello';
    for (const m of this.members ? Object.values(this.members) : []) m.online = false;
    this.voice = {};
    this.held.voice = 0;
    this.failPending(t('core.conn.lostMessage'));
    this.ephBrokeOff();
    if (wasReady) this.hooks.onDisconnected(this);
    if (this.disposed || this.status === 'needs_invite' || this.status === 'error') return;
    // A connection that stayed in counts from the start again: `onReady` set `failures` to 0 after a while.
    this.failures = Math.min(this.failures + 1, RETRY_LIMIT);
    const delay = nextRetry(this.failures);
    if (delay === null) {
      // Given up: said so, and left to the person (try again, or remove it from the list).
      this.fatal('unreachable', t('core.conn.unreachable', { name: this.name }));
      return;
    }
    this.status = 'offline';
    this.timer = setTimeout(() => this.connect(), delay);
  }

  private fatal(code: string, message: string, status: ConnStatus = 'error'): void {
    this.status = status;
    this.errorCode = code;
    this.error = message;
    this.clearTimer();
    this.closeSocket();
    // Also when this ends an attempt to come back: whoever waits for that has to hear of it.
    this.hooks.onDisconnected(this);
  }

  get connected(): boolean {
    return this.phase === 'ready' && this.ws?.readyState === WebSocket.OPEN;
  }

  /** Send a frame once authenticated. Returns false if not connected. */
  send(msg: ClientMsg): boolean {
    if (!this.connected) return false;
    return this.sendRaw(msg);
  }

  private sendRaw(msg: ClientMsg): boolean {
    const ws = this.ws;
    if (!ws || ws.readyState !== WebSocket.OPEN) return false;
    try {
      ws.send(JSON.stringify(msg));
      return true;
    } catch {
      return false;
    }
  }

  /**
   * Puts `value` under `key` in one of the lists a server adds to one frame at a time. Not when the
   * list is full and the key is new, and not under a key that cannot be an id: says whether it did.
   */
  private put<K extends Kept>(which: K, key: unknown, value: ServerConn[K][string]): boolean {
    if (typeof key !== 'string' || key.length > MAX_KEY || key === '__proto__') return false;
    const map = this[which] as Record<string, unknown>;
    if (!Object.hasOwn(map, key)) {
      if (this.held[which] >= KEPT[which]) return false;
      this.held[which] += 1;
    }
    // Only a name that is new or another counts as a change of names: someone coming online is none.
    const nameOf = (v: unknown) => (typeof v === 'string' ? v : (v as { name?: unknown } | undefined)?.name);
    const renamed = (which === 'members' || which === 'formerNames') && nameOf(map[key]) !== nameOf(value);
    map[key] = value;
    if (renamed) this.namesChanged += 1;
    return true;
  }

  private drop(which: Kept, key: unknown): void {
    const map = this[which] as Record<string, unknown>;
    if (typeof key !== 'string' || !Object.hasOwn(map, key)) return;
    delete map[key];
    this.held[which] -= 1;
    if (which === 'members' || which === 'formerNames') this.namesChanged += 1;
  }

  /** Whether one more channel, or one more conversation, is taken. */
  private roomFor(kind: 'dm' | 'channel'): boolean {
    let n = 0;
    for (const c of this.channels) if ((c.kind === 'dm') === (kind === 'dm')) n += 1;
    return n < (kind === 'dm' ? MAX_DMS : MAX_CHANNELS);
  }

  /** Whether a message is of a size a server takes from its author; see `messageFits`. */
  private fits(m: { content?: unknown; meta?: unknown } | null | undefined): boolean {
    return !!m && messageFits(this.info, m.content, m.meta);
  }

  private handle(msg: ServerMsg): void {
    if (this.phase === 'hello') {
      if (msg.t === 'challenge') this.onChallenge(msg);
      else if (msg.t === 'error') this.fatal(msg.code, msg.message);
      return;
    }
    if (this.phase === 'auth') {
      if (msg.t === 'ready') this.onReady(msg);
      else if (msg.t === 'error') {
        if (msg.code === 'invite_required') {
          const had = this.invite !== undefined;
          this.invite = undefined;
          this.fatal(
            msg.code,
            had ? t('core.conn.inviteInvalid') : t('core.conn.inviteOnly'),
            'needs_invite',
          );
        } else if (msg.code === 'rate_limited') {
          // Not final: stay quiet and let the usual reconnect try again.
        } else if (this.claim) {
          // A claim link works once and for a day. Trying again with it
          // would be refused again; without it, whoever already is a
          // member (the owner who kept the link) simply gets in.
          this.claim = undefined;
          this.fatal(msg.code, msg.message || t('core.conn.rejectedLogin'));
        } else {
          this.fatal(msg.code, msg.message || t('core.conn.rejectedLogin'));
        }
      }
      return;
    }

    switch (msg.t) {
      case 'ready':
        // What we may see or do changed: the server tells us everything again.
        this.onReady(msg, true);
        break;
      case 'bot_commands':
        this.takeCommands(msg.channel, msg.bots);
        break;
      case 'commands_ok':
        break;
      case 'acl':
        // The server's own list, or that of a channel there is: as many as there are channels.
        if (msg.channel === '' || this.channel(msg.channel)) this.acl[msg.channel] = msg.lists;
        break;
      case 'dm': {
        // A conversation has the id its two people give it and no other: under a channel's id, what
        // someone signed for everyone would show as said to us alone.
        if (!this.info || !this.me || msg.dm?.channel !== dmChannelId(this.info.id, this.me.id, msg.dm.peer)) break;
        const ch = dmChannel(msg.dm);
        const at = this.channels.findIndex((c) => c.id === ch.id);
        if (at >= 0) this.channels[at] = { ...ch, last_seq: Math.max(ch.last_seq, this.channels[at].last_seq) };
        else if (this.roomFor('dm')) this.channels.push(ch);
        else break;
        if (this.lastRead[ch.id] === undefined) this.lastRead[ch.id] = msg.dm.read_seq ?? 0;
        if (this.pendingDm === msg.dm.peer) {
          this.pendingDm = null;
          this.select(ch.id);
        }
        break;
      }
      case 'dm_settings':
        this.blocked = msg.blocked;
        this.dmOpen = msg.dm_open;
        break;
      case 'poke':
        this.onPoke(msg);
        break;
      case 'press_sent': {
        const at = this.pressedMessage(msg.id);
        // Nobody took it: said at once, and nothing waits for an answer that cannot come.
        if (at && msg.to === 0) this.endPress(at, 'offline');
        break;
      }
      case 'poked': {
        const to = this.pokesSent.get(msg.id);
        this.pokesSent.delete(msg.id);
        if (to !== undefined) this.notice = t('people.poke.sent', { name: this.memberName(to) });
        break;
      }
      case 'message':
        this.onMessage(msg.m);
        break;
      case 'eph':
        this.onEph(msg.e);
        break;
      case 'eph_sent':
        this.ephWaits.get(msg.id)?.ok({ to: msg.to, relay: msg.relay });
        break;
      case 'eph_ack':
        this.ephWaits.get(msg.id)?.ok(null);
        break;
      case 'eph_piece':
        this.onEphPiece(msg);
        break;
      case 'eph_end':
        this.onEphEnd(msg.id, msg.reason);
        break;
      case 'file_ticket':
        this.tickets.get(msg.id)?.ok(msg.url);
        break;
      case 'file_changed': {
        const item = this.logs[msg.channel]?.items.find((x) => x.id === msg.msg);
        if (item) item.files = msg.files;
        // ponytail: the whole list is asked again on every change, capped at 5000 rows by the server; patch the entry when a channel gets there.
        this.refreshFiles(msg.channel);
        break;
      }
      case 'files':
        if (!this.filesOpen || !this.channel(msg.channel)) break;
        this.fileEntries = { ...this.fileEntries, [msg.channel]: msg.entries };
        for (const e of msg.entries) this.wantName(e.uploader);
        break;
      case 'history':
        this.onHistory(msg.channel, msg.messages, msg.more, msg.more_after ?? false);
        break;
      case 'read': {
        // Of a channel there is: a place kept per name a server makes up would be kept without end.
        const ch = this.channel(msg.channel);
        if (!ch) break;
        if (msg.seq > (this.lastRead[msg.channel] ?? -1)) this.lastRead[msg.channel] = msg.seq;
        if (msg.seq >= ch.last_seq) {
          this.mentions[msg.channel] = 0;
          this.hooks.onChannelRead(this, msg.channel);
        }
        break;
      }
      case 'notify':
        if (msg.scope !== 'server' && !this.channel(msg.scope)) break;
        if (msg.level) this.prefs[msg.scope] = msg.level;
        else delete this.prefs[msg.scope];
        break;
      case 'messages':
        // Shown as the author's words, so each is checked like a message in the log first; until
        // then the reply shows that its original is on the way. Only what was asked for is taken,
        // and only for the channel it was asked in.
        for (const m of msg.messages) {
          if (!this.fits(m) || this.askedPreviews.get(m.id) !== msg.channel || Object.hasOwn(this.previews, m.id)) continue;
          if (this.previewChecks.some((x) => x.id === m.id)) continue;
          this.previewChecks.push({ ...m, channel: msg.channel });
        }
        this.scheduleVerify();
        for (const id of msg.gone) if (this.askedPreviews.get(id) === msg.channel) this.previews[id] = null;
        break;
      case 'kept':
        this.onKept(msg.channel, msg.messages);
        break;
      case 'edited': {
        // A text no server takes is not put in the place of one that was signed.
        if (!this.fits(msg)) break;
        this.keptEdited(msg);
        const item = this.logs[msg.channel]?.items.find((x) => x.id === msg.id);
        // An edit older than the one shown does not take its place (R10-9, as the core does): a
        // server that hands an earlier signed version on again would show it as the latest.
        if (item?.edit && typeof item.edit.ts === 'number' && !(msg.edit.ts > item.edit.ts)) break;
        const ours = this.mine.get(msg.id);
        // fix-10 (R16-11): what we remember of our own words changes only to what we signed.
        const ourEdit = editPayload(this.info?.id ?? '', msg.channel, msg.id, msg.edit.ts, msg.meta ?? '', msg.content);
        if (ours && ours.channel === msg.channel && this.me && verify(this.me.id, ourEdit, msg.edit.sig)) {
          ours.text = this.wordsOf(msg.content, msg.meta);
          this.saveMineSoon();
        }
        this.botSaid(msg.channel, null, msg.id);
        if (item) {
          item.content = msg.content;
          item.meta = msg.meta;
          item.edit = msg.edit;
          item.verified = null;
          this.queueVerify(msg.channel, msg.id);
        }
        // A preview follows the edit only if its author signed the new text; the frame does not
        // name the author, the preview does.
        const shown = this.previews[msg.id];
        if (shown && shown !== 'unsigned') {
          const payload = signedText.edit(this.info?.id ?? '', msg.channel, msg.id, msg.edit.ts, msg.meta, msg.content);
          this.previews[msg.id] = signedBy(shown.author, payload, msg.edit.sig)
            ? { author: shown.author, content: msg.content, meta: msg.meta }
            : 'unsigned';
        }
        // One whose check has not run yet is checked as edited.
        const waiting = this.previewChecks.find((x) => x.id === msg.id);
        if (waiting) Object.assign(waiting, { content: msg.content, meta: msg.meta, edit: msg.edit });
        this.edits.delete(msg.id);
        break;
      }
      case 'reaction': {
        const serverId = this.info?.id ?? '';
        if (typeof msg.emoji !== 'string' || msg.emoji.length > MAX_EMOJI) break;
        const payload = signedText.react(serverId, msg.channel, msg.id, msg.ts, msg.on, msg.emoji);
        if (!signedBy(msg.user, payload, msg.sig)) break;
        const item = this.logs[msg.channel]?.items.find((x) => x.id === msg.id);
        this.reactedToMine(msg, item);
        if (!item) break;
        if (this.reactJob?.id === msg.id) this.reactJob.live.push({ user: msg.user, emoji: msg.emoji, on: msg.on });
        // Where the server asserted nothing, the list is made of what we check ourselves.
        if (!item.reactions?.length) {
          item.reactions = [];
          item.reactionsChecked = true;
        }
        if (item.reactionsChecked) {
          this.applyReaction(item, msg.user, msg.emoji, msg.on);
          break;
        }
        // A count that is still the server's word goes up or down by this one, and stays marked as that.
        const mine = msg.user === this.me?.id;
        const list = item.reactions ?? [];
        const at = list.findIndex((r) => r.e === msg.emoji);
        if (msg.on) {
          if (at < 0) {
            if (list.length < MAX_REACTIONS) list.push({ e: msg.emoji, n: 1, me: mine });
          } else list[at] = { e: msg.emoji, n: list[at].n + 1, me: list[at].me || mine };
        } else if (at >= 0) {
          if (list[at].n <= 1) list.splice(at, 1);
          else list[at] = { e: msg.emoji, n: list[at].n - 1, me: list[at].me && !mine };
        }
        break;
      }
      case 'reactions':
        this.onReactions(msg.id, msg.items);
        break;
      case 'member':
        if (msg.member.gone) {
          for (const id of Object.keys(this.kept)) this.unkeep(id, (m) => m.author === msg.member.id);
          this.put('formerNames', msg.member.id, msg.member.name);
          this.drop('members', msg.member.id);
          this.drop('voice', msg.member.id);
          break;
        }
        // What it says of their card is held to what that can be. One more than the list holds is not taken.
        if (!this.put('members', msg.member.id, mendMember(msg.member))) break;
        if (this.me && msg.member.id === this.me.id) this.me = mendMember(msg.member);
        // A bot whose mark goes keeps nothing (nor one who is gone, below).
        if (!this.isBot(msg.member.id)) for (const id of Object.keys(this.kept)) this.unkeep(id, (m) => m.author === msg.member.id);
        break;
      case 'members':
        for (const m of msg.members) this.put('formerNames', m?.id, m.name);
        break;
      case 'acted': {
        if (msg.id === this.leaveId) this.hooks.onLeft(this);
        const fileChannel = this.fileActs.get(msg.id);
        // A moderator who looks at another channel gets no file_changed for this one.
        if (fileChannel) this.refreshFiles(fileChannel);
        this.fileActs.delete(msg.id);
        break;
      }
      case 'deleted': {
        const log = this.logs[msg.channel];
        // fix-10 (R16-2): a deletion is signed by whoever deletes. One that is not cannot take back
        // what was shown as signed: of it, only a message that did not check out is let go.
        if (!verify(msg.by, deletePayload(this.info?.id ?? '', msg.channel, msg.id, msg.ts), msg.sig)) {
          console.warn('a deletion nobody signed');
          if (log) log.items = log.items.filter((x) => x.id !== msg.id || x.verified === true || x.pending || !!x.failed);
          break;
        }
        if (log) log.items = log.items.filter((x) => x.id !== msg.id);
        this.unkeep(msg.channel, (m) => m.id === msg.id);
        if (this.reactJob?.id === msg.id) this.reactJob.gone = true;
        if (msg.id in this.previews) this.previews[msg.id] = null;
        if (this.mine.delete(msg.id)) this.saveMineSoon();
        this.hooks.onMessageGone(this, msg.channel, msg.id);
        // Its files went with it.
        this.refreshFiles(msg.channel);
        break;
      }
      case 'purged':
        // What they wrote in channels; a conversation is not a moderator's
        // to reach into, and the server leaves it alone.
        for (const [id, log] of Object.entries(this.logs)) {
          if (this.channel(id)?.kind === 'dm') continue;
          log.items = log.items.filter((x) => x.author !== msg.user || x.seq <= msg.since_seq);
        }
        for (const id of Object.keys(this.kept)) this.unkeep(id, (m) => m.author === msg.user && m.seq > msg.since_seq);
        for (const id of Object.keys(this.fileEntries)) this.loadFiles(id);
        break;
      case 'invites':
        this.invites = msg.invites;
        break;
      case 'bans':
        this.bans = msg.bans;
        break;
      case 'audit': {
        // A page we asked for, once (R16-6); frames.ts holds it to 200 entries.
        if (!this.auditPending) break;
        this.auditPending = false;
        const serverId = this.info?.id ?? '';
        const entries = msg.entries.map((e) => ({ ...e, verified: this.verifyAudit(serverId, e) }));
        for (const e of entries) this.wantName(e.actor);
        const older = this.auditBefore !== null;
        this.auditNext = msg.next ?? null;
        this.audit = { entries: older ? [...this.audit.entries, ...entries] : entries, more: msg.more };
        break;
      }
      case 'presence':
        this.put('presence', msg.presence?.user, msg.presence);
        break;
      case 'bot_reads':
        // Only what was asked: an answer nobody asked for takes no room.
        if (!this.botReadsAsked.delete(msg.user)) break;
        this.put('botReads', msg.user, msg.channels);
        break;
      case 'member_info':
        if (!this.put('memberInfo', msg.info?.user, msg.info)) break;
        if (msg.info.invited_by) this.wantName(msg.info.invited_by);
        break;
      case 'channel': {
        // A conversation comes as `dm`, under the id its two people give it, and in no other way.
        if (!msg.channel || msg.channel.kind === 'dm') break;
        const idx = this.channels.findIndex((c) => c.id === msg.channel.id);
        if (idx >= 0) {
          if (this.channels[idx].kind === 'dm') break;
          this.channels[idx] = msg.channel;
        } else {
          if (!this.roomFor('channel')) break;
          this.channels.push(msg.channel);
          if (this.lastRead[msg.channel.id] === undefined) {
            this.lastRead[msg.channel.id] = msg.channel.last_seq;
            this.saveRead();
          }
        }
        this.channels = sortChannels(this.channels);
        if (!this.activeChannel && msg.channel.kind === 'text') this.select(msg.channel.id);
        break;
      }
      case 'channel_deleted': {
        this.channels = this.channels.filter((c) => c.id !== msg.id);
        delete this.logs[msg.id];
        delete this.kept[msg.id];
        if (msg.id in this.fileEntries) {
          const { [msg.id]: _, ...rest } = this.fileEntries;
          this.fileEntries = rest;
        }
        for (const [user, v] of Object.entries(this.voice)) {
          if (v.channel === msg.id) this.drop('voice', user);
        }
        if (this.activeChannel === msg.id) {
          this.activeChannel = null;
          const next = this.textChannels[0];
          if (next) this.select(next.id);
        }
        break;
      }
      case 'server':
        if (!this.sameServer(msg.server)) break;
        this.info = msg.server;
        this.cachedName = msg.server.name;
        this.hooks.onInfo(this);
        break;
      case 'invite':
        // The answer to an invite for a bot: the server answers in the order it was asked.
        if (this.botInviteAct) {
          this.botInviteAct = null;
          this.botInvite = { code: msg.code, until: Date.now() + this.botInviteLife * 1000 };
          break;
        }
        this.lastInvite = msg.code;
        if (this.inviteAsked) this.invitesMade.set(this.inviteAsked.key, { code: msg.code, until: this.inviteAsked.until });
        this.inviteAsked = null;
        this.invitePending = null;
        break;
      case 'voice_state': {
        const prev = this.voice[msg.state.user];
        const before = prev ? { ...prev } : undefined;
        if (msg.state.channel === null) this.drop('voice', msg.state.user);
        else if (!this.put('voice', msg.state.user, msg.state)) break;
        this.hooks.onVoiceState(this, msg.state, before);
        break;
      }
      case 'voice_answer':
        this.hooks.onVoiceAnswer(this, msg.sdp);
        break;
      case 'voice_offer':
        this.hooks.onVoiceOffer(this, msg.sdp, msg.screen);
        break;
      case 'screen_codecs':
        if (Array.isArray(msg.accepts)) this.hooks.onScreenCodecs(this, msg.accepts.map(String));
        break;
      case 'voice_closed':
        this.hooks.onVoiceClosed(this, msg.reason);
        break;
      case 'error':
        if (msg.ref && this.ephWaits.has(msg.ref)) {
          this.ephWaits.get(msg.ref)!.fail(new Error(msg.message || msg.code));
          break;
        }
        if (msg.ref && this.tickets.has(msg.ref)) {
          this.tickets.get(msg.ref)!.fail(new Error(msg.message || msg.code));
          break;
        }
        if (msg.ref === 'case_open') {
          // Our case was not opened, and this is why. Nothing else waits for that answer now.
          if (this.caseOpening > 0) this.caseOpening -= 1;
          this.caseRefused = msg.code;
          break;
        }
        if (msg.ref && msg.ref === this.leaveId) this.leaveId = null;
        if (msg.ref && this.tables.has(msg.ref)) {
          this.tables.delete(msg.ref);
          this.hooks.onTableError(this, msg.ref, msg.message || msg.code);
          break;
        }
        if (msg.ref && this.pressedMessage(msg.ref)) {
          this.endPress(this.pressedMessage(msg.ref)!, 'silent');
          break;
        }
        if (msg.ref && this.pokesSent.has(msg.ref)) {
          const to = this.pokesSent.get(msg.ref)!;
          this.pokesSent.delete(msg.ref);
          this.notice = t('people.poke.failed', { name: this.memberName(to), reason: msg.message || msg.code });
          break;
        }
        // The server refuses a fetch of reactions with an error that names nothing. While one is
        // unanswered: "not found" after the message went away is that fetch, and nobody needs
        // telling; "slow down" may be meant for it, so it steps back and comes again later.
        if (!msg.ref && this.reactJob && this.reactJob.items === null) {
          if (msg.code === 'not_found' && this.reactJob.gone) {
            this.endReactionJob();
            break;
          }
          if (msg.code === 'rate_limited') this.endReactionJob(true);
        }
        // Removed by a moderator: the server ends the connection next, and
        // coming back by itself would only be refused.
        if (msg.code === 'kicked' || msg.code === 'banned') {
          this.fatal(msg.code, msg.message);
          break;
        }
        if (msg.ref && msg.ref === this.jumpTarget) {
          // The message to jump to is gone: back to the present.
          this.jumpTarget = null;
          this.previews[msg.ref] = null;
          if (this.activeChannel) this.present(this.activeChannel);
        }
        if (msg.ref && this.markFailed(msg.ref, msg.message)) break;
        if (msg.ref && this.edits.has(msg.ref)) {
          // The edit was not made: the text goes back to where it was typed.
          const content = this.edits.get(msg.ref)!;
          this.edits.delete(msg.ref);
          const channel = Object.keys(this.logs).find((c) => this.logs[c].items.some((x) => x.id === msg.ref));
          if (channel) this.editRefused = { channel, id: msg.ref, content };
        }
        if (msg.ref && msg.ref === this.botInviteAct) {
          this.botInviteAct = null;
          this.botInviteError = msg.message || msg.code;
          break;
        }
        if (msg.ref && msg.ref === this.inviteAct) {
          this.inviteAct = null;
          this.inviteAsked = null;
          this.invitePending = null;
          this.inviteError = msg.message || msg.code;
          break;
        }
        // A page that was asked for and refused is not on its way.
        if (msg.code === 'rate_limited' && !msg.ref) {
          for (const log of Object.values(this.logs)) log.loading = false;
        }
        // Voice has to know at once, not after waiting for a connection
        // that was never going to come.
        if (msg.ref === 'voice_join' || msg.ref === 'screen_start') {
          const what = msg.ref === 'voice_join' ? 'join' : 'share';
          this.hooks.onVoiceRefused(this, what, msg.message || msg.code);
          break;
        }
        this.notice = msg.message || msg.code;
        break;
      case 'table':
        this.onTable(msg.id, msg.channel, msg.users);
        break;
      case 'table_data':
        this.onTableData(msg.id, msg.from, msg.data);
        break;
      case 'cases': {
        // A change to what `ready` listed, taken whole or not at all: one that cannot be changes nothing here.
        const cases = applyCases(this.cases, msg);
        if (!cases) break;
        this.cases = cases;
        this.caseMs = cases.ms;
        const gain = readGain(msg.gained, msg.by, cases.n);
        if (gain) this.caseGain = { ...gain, serial: (this.caseGain?.serial ?? 0) + 1 };
        break;
      }
      case 'case_opened': {
        // Only the answer to a case we asked to open, and only an item that can be.
        const item = readItem(msg.item);
        if (!item || this.caseOpening === 0) break;
        this.caseOpening -= 1;
        this.caseOpened = item;
        break;
      }
      default:
        break;
    }
  }

  // ------------------------------------------------------------------- cases

  /** How many `case_open` of ours the server has not answered yet. */
  private caseOpening = 0;

  /** Whether cases are on here: something can be earned and opened. */
  /** Counted time that makes a case, as the server says; null if it does not. */
  get caseStepMs(): number | null {
    const minutes = this.info?.limits?.case_minutes;
    return typeof minutes === 'number' && Number.isInteger(minutes) && minutes > 0 ? minutes * 60_000 : null;
  }

  /** Whether the server counts our time towards a case now: as it decides (server/src/cases.rs). */
  get casesCounting(): boolean {
    const me = this.me;
    if (!me || !this.casesOn || rankOf(me.role) < rankOf('regular')) return false;
    const daily = this.info?.limits?.cases_daily;
    if (typeof daily === 'number' && this.cases.today >= daily) return false;
    // Alone counts too (NEEDS_COMPANY = false in server/src/cases.rs).
    return !!this.voice[me.id]?.channel;
  }

  get casesOn(): boolean {
    return this.has('cases');
  }

  /** Whether we may switch cases, name the group that earns them, and give some away: the owner, on a server that has cases. */
  get canSwitchCases(): boolean {
    return this.me?.role === 'owner' && this.has('cases_switch');
  }

  /** Address of the picture `user` uploaded for the top of their card. A card shows it rather than what they wear. */
  cardOf(user: string): string | undefined {
    return this.pictureUrl(this.members[user]?.card);
  }

  /** The item `user` wears on their card. */
  skinOf(user: string): WornSkin | undefined {
    return this.members[user]?.skin;
  }

  /** Largest picture behind a card this server takes: bytes of the file, pixels wide and high. */
  get cardLimits(): [number, number, number] {
    const l = this.info?.limits;
    const told = (v: unknown, or: number) => (typeof v === 'number' && Number.isInteger(v) && v > 0 ? v : or);
    return [told(l?.card, 256 * 1024), told(l?.card_width, 1536), told(l?.card_height, 512)];
  }

  /** `picture` is a `data:` URL of a wide band, or null to remove the picture. */
  setCard(picture: string | null): boolean {
    if (!this.has('card')) return false;
    return this.send({ t: 'set_card', data: picture?.split(',')[1] });
  }

  /** Opens one of our cases. What was in it arrives as `caseOpened`; the server rolls. */
  openCase(): boolean {
    if (!this.casesOn || this.cases.n === 0) return false;
    if (!this.send({ t: 'case_open' })) return false;
    this.caseOpened = null;
    this.caseRefused = null;
    this.caseOpening += 1;
    return true;
  }

  /** No answer came to a case we asked to open: one that comes later is nobody's any more. */
  caseGivenUp(): void {
    this.caseOpening = 0;
  }

  /** Wears one of our items on our card, or none. */
  wearItem(id: string | null): boolean {
    if (!this.has('cases_switch')) return false;
    if (id !== null && !this.cases.items.some((i) => i.id === id)) return false;
    return this.send(id === null ? { t: 'case_wear' } : { t: 'case_wear', id });
  }

  /** Throws one of our items away for good. */
  dropItem(id: string): boolean {
    if (!this.has('cases_switch') || !this.cases.items.some((i) => i.id === id)) return false;
    return this.send({ t: 'case_drop', id });
  }

  /** The owner gives `user` `n` cases; they are told, nobody else is. */
  giftCases(user: string, n: number): boolean {
    if (!this.canSwitchCases || !this.casesOn || !Number.isInteger(n) || n < 1) return false;
    return this.act({ k: 'case_gift', user, n }) !== null;
  }

  /** Cases on or off: the owner's. Off, nothing is earned or opened; what people have and wear stays. */
  setCases(on: boolean): void {
    if (this.canSwitchCases) this.act({ k: 'cases', on });
  }

  /** Names the group whose members earn cases, or none: the owner's. */
  setCasesGroup(group: string | null): void {
    if (this.canSwitchCases) this.act({ k: 'cases', group: group ?? '' });
  }

  // ------------------------------------------------------------------ tables

  /**
   * Sits down at table `id` of `channel`. Of the tables asked for (16 at
   * most, as the core keeps) the server's word is taken; of any other,
   * nothing.
   */
  tableJoin(id: string, channel: string): boolean {
    if (!this.has('table')) return false;
    if (this.tables.size >= MAX_TABLES && !this.tables.has(id)) return false;
    if (!this.tables.has(id)) this.tables.set(id, []);
    return this.send({ t: 'table_join', id, channel });
  }

  tableLeave(id: string): void {
    if (!this.tables.delete(id)) return;
    this.send({ t: 'table_leave', id });
  }

  /** Sends `data` (1 to 4096 bytes) to everyone at table `id`, oneself included. */
  tableSend(id: string, data: Uint8Array): boolean {
    if (!this.tables.has(id) || data.length === 0 || data.length > MAX_TABLE_DATA) return false;
    let binary = '';
    for (const b of data) binary += String.fromCharCode(b);
    return this.send({ t: 'table_send', id, data: btoa(binary) });
  }

  /** Who sits at a table: held to what a table can be, as the core holds it. */
  private onTable(id: string, channel: string, users: string[]): void {
    if (!this.tables.has(id)) return;
    const sound =
      Array.isArray(users) &&
      users.length <= MAX_TABLE_USERS &&
      users.every((u) => typeof u === 'string' && /^[0-9a-f]{64}$/.test(u)) &&
      new Set(users).size === users.length;
    if (!sound || typeof channel !== 'string') {
      console.warn('a table that cannot be');
      return;
    }
    if (users.length === 0) this.tables.delete(id);
    else this.tables.set(id, users);
    this.hooks.onTable(this, id, channel, users);
  }

  /** Data at a table: only from someone the server said sits there, and only what decodes. */
  private onTableData(id: string, from: string, data: string): void {
    const seats = this.tables.get(id);
    if (!seats) return;
    if (!seats.includes(from)) {
      console.warn('the server passed on table data that nobody seated sent');
      return;
    }
    let bytes: Uint8Array | null = null;
    if (typeof data === 'string' && data.length <= Math.ceil(MAX_TABLE_DATA / 3) * 4) {
      try {
        bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
      } catch {
        bytes = null;
      }
    }
    if (!bytes || bytes.length === 0 || bytes.length > MAX_TABLE_DATA) {
      console.warn('table data that does not read');
      return;
    }
    this.hooks.onTableData(this, id, from, bytes);
  }

  private onChallenge(msg: Extract<ServerMsg, { t: 'challenge' }>): void {
    if (msg.v !== PROTOCOL_VERSION) {
      this.fatal('version', t('core.conn.protocolVersion', { server: msg.v, client: PROTOCOL_VERSION }));
      return;
    }
    this.provenId = null;
    const proof = serverProofPayload(this.clientNonce, msg.nonce);
    if (!verify(msg.server.id, proof, msg.sig)) {
      this.fatal('server_proof', t('core.conn.serverProof'));
      return;
    }
    const pins = loadJson<Record<string, string>>(PINS_KEY, {});
    const pinned = pins[this.base];
    if (pinned && pinned !== msg.server.id) {
      this.fatal(
        'identity_changed',
        t('core.conn.identityChanged'),
      );
      return;
    }
    this.provenId = msg.server.id;
    this.info = msg.server;
    this.cachedName = msg.server.name;
    const id = this.hooks.identity();
    const sig = sign(id, authPayload(msg.server.id, this.host, msg.nonce));
    const auth: ClientMsg = { t: 'auth', user: id.pub, sig, name: id.name, host: this.host };
    if (this.invite) auth.invite = this.invite;
    if (this.claim) auth.claim = this.claim;
    this.phase = 'auth';
    this.sendRaw(auth);
  }

  /**
   * Whether a frame after the challenge names the server the challenge proved. One that names
   * another would have us pin that id and sign under it, which no honest server asks for: the
   * connection ends there and the person is told, instead of the frame being passed over quietly.
   */
  private sameServer(server: ServerInfo | undefined): boolean {
    const proven = this.provenId;
    if (proven !== null && server?.id === proven) return true;
    this.fatal('identity_mismatch', t('core.conn.identityMismatch'));
    return false;
  }

  private onReady(msg: Extract<ServerMsg, { t: 'ready' }>, resync = false): void {
    const proven = this.provenId;
    if (!this.sameServer(msg.server) || proven === null) return;
    this.phase = 'ready';
    this.clearAttemptTimer();
    // fix-10 (R16-7): a connection counts as one that worked once it stayed up a while. A server
    // that lets us in and drops us at once is waited for longer each time, and given up on.
    if (!resync) {
      this.clearStableTimer();
      this.stableTimer = setTimeout(() => {
        this.stableTimer = null;
        this.failures = 0;
      }, READY_STABLE_MS);
    }
    this.error = null;
    this.errorCode = null;
    this.invite = undefined;
    this.claim = undefined;

    // Pinned once the login went through, and under the id that was proven.
    const pins = loadJson<Record<string, string>>(PINS_KEY, {});
    if (pins[this.base] !== proven) {
      pins[this.base] = proven;
      saveJson(PINS_KEY, pins);
    }

    this.fileKey = msg.file_key ?? '';
    this.storage = msg.storage ?? null;
    this.info = msg.server;
    this.cachedName = msg.server.name;
    this.me = mendMember(msg.me);
    this.cases = readCases(msg.cases) ?? NO_CASES;
    this.caseMs = this.cases.ms;
    this.casesGroup = readCasesGroup(msg.cases_group, msg.groups ?? []);
    // Only conversations under their own id (see `dm`), and no channel that claims to be one.
    const dms = (msg.dms ?? [])
      .filter((d) => typeof d?.peer === 'string' && d.channel === dmChannelId(msg.server.id, msg.me.id, d.peer))
      .slice(0, MAX_DMS)
      .map(dmChannel);
    const listed = new Set(dms.map((d) => d.id));
    // A conversation just opened has no messages yet and is not listed by
    // the server; it stays if the connection never dropped.
    const fresh = resync ? this.channels.filter((c) => c.kind === 'dm' && !listed.has(c.id)).slice(0, MAX_DMS - dms.length) : [];
    const rooms = msg.channels.filter((c) => c.kind !== 'dm' && !listed.has(c.id)).slice(0, MAX_CHANNELS);
    this.channels = sortChannels([...rooms, ...dms, ...fresh]);
    this.blocked = msg.blocked ?? [];
    this.dmOpen = msg.dm_open ?? true;
    // The lists of a `ready` are as long as its frame lets them be, and no longer than they may
    // grow later. We are on the list whatever it says, and as it says if it names us.
    // Made beside the state and put there whole: the page hears of one change, not of one per member.
    const members = new Map<string, Member>([[msg.me.id, mendMember(msg.me)]]);
    for (const m of msg.members) {
      if (typeof m?.id === 'string' && m.id.length <= MAX_KEY && (members.size < MAX_MEMBERS || members.has(m.id))) members.set(m.id, mendMember(m));
    }
    const voice = new Map<string, VoiceState>();
    for (const v of msg.voice) {
      if (v?.channel && typeof v.user === 'string' && v.user.length <= MAX_KEY && voice.size < MAX_MEMBERS) voice.set(v.user, v);
    }
    this.members = Object.fromEntries(members);
    this.voice = Object.fromEntries(voice);
    this.held.members = members.size;
    this.namesChanged += 1;
    this.held.voice = voice.size;

    this.groups = msg.groups ?? [];
    if (msg.soundboard) this.soundboard = msg.soundboard;

    if (resync) {
      // The connection never dropped, so what is loaded is still complete:
      // only channels we no longer see are let go.
      for (const id of Object.keys(this.logs)) if (!this.channel(id)) delete this.logs[id];
      for (const id of Object.keys(this.kept)) if (!this.channel(id)) delete this.kept[id];
    } else {
      // History is refetched on demand after a (re)connect.
      this.logs = {};
      this.buffered.clear();
      this.historyCursor.clear();
      this.verifyQueue = [];
      this.askedNames.clear();
      this.nameQueue = [];
      this.askedPreviews.clear();
      this.previewQueue.clear();
      this.previewChecks = [];
      this.reactWanted = { channel: '', ids: [] };
      this.endReactionJob();
      this.reactTries.clear();
      this.reactSilent = 0;
      this.previews = {};
      this.kept = {};
      this.jumpTarget = null;
      this.leaveId = null;
    }

    // The browser may be open: what it holds could be stale after the gap.
    for (const id of Object.keys(this.fileEntries)) {
      if (this.channel(id)) this.loadFiles(id);
    }

    this.prefs = msg.prefs ?? {};
    // What this browser remembers: all there is on older servers, and on
    // newer ones the start for channels the server has no position for.
    const local = loadJson<Record<string, number>>(this.readKey, {});
    const read: Record<string, number> = {};
    const mentions: Record<string, number> = {};
    let dirty = false;
    for (const c of this.channels) {
      if (resync && this.lastRead[c.id] !== undefined) {
        // What we read since may not have reached the server yet.
        read[c.id] = Math.max(this.lastRead[c.id], c.read_seq ?? 0);
        mentions[c.id] = this.mentions[c.id] ?? 0;
        continue;
      }
      if (c.read_seq != null) {
        read[c.id] = c.read_seq;
        mentions[c.id] = c.mentions ?? 0;
        continue;
      }
      if (c.kind === 'dm') {
        // Written to us and never opened: all of it is unread.
        read[c.id] = 0;
        continue;
      }
      // First time we see this channel: do not flag its whole past as unread.
      read[c.id] = local[c.id] ?? c.last_seq;
      if (this.has('read')) {
        if (this.hasChat(c)) this.send({ t: 'read', channel: c.id, seq: read[c.id] });
      } else if (local[c.id] === undefined) {
        dirty = true;
      }
    }
    this.lastRead = read;
    this.mentions = mentions;
    if (dirty) this.saveRead();
    if (this.has('archive')) this.moveArchive(proven);

    if (!this.hasChat(this.channel(this.activeChannel))) {
      this.activeChannel = this.textChannels[0]?.id ?? null;
    }
    this.status = 'ready';
    if (this.activeChannel) {
      this.ensureHistory(this.activeChannel);
      this.askKept(this.activeChannel);
      if (this.hooks.isViewing(this, this.activeChannel)) this.markRead(this.activeChannel);
    }
    this.hooks.onInfo(this);
    if (!resync) this.hooks.onReady(this);
  }

  /**
   * Clients before the archive was kept on the server put conversations away in this browser,
   * under the server's id (or its address before that was known). They are put away on the
   * server once, as there, but what is unread stays out; the old key goes then.
   */
  private moveArchive(serverId: string): void {
    for (const key of [`schatter.archived.${serverId}`, `schatter.archived.${this.base}`]) {
      const ids = loadJson<unknown>(key, null);
      if (!Array.isArray(ids)) continue;
      for (const id of ids) {
        const c = typeof id === 'string' ? this.channel(id) : undefined;
        if (c?.kind === 'dm' && c.archived == null && !this.isUnread(c)) this.setArchived(c.id, true);
      }
      forgetJson(key);
    }
  }

  private toUi(m: Message, verified: boolean | null = null): UiMessage {
    this.wantName(m.author);
    const meta = decodeMeta(m.meta);
    // `here` only pinged those online then, which history knows and we do not.
    const ping = m.ping || (m.author !== this.me?.id && (!!meta.all || !!meta.at?.includes(this.me?.id ?? '')));
    return { ...m, verified, re: meta.re, ping };
  }

  /** What to show for the message `id` that something in `channel` replies to. */
  preview(channel: string, id: string): Preview | undefined {
    const loaded = this.logs[channel]?.items.find((x) => x.id === id);
    if (loaded) {
      // What is loaded is checked in the log, where a wrong signature is flagged on the message itself.
      if (loaded.verified === false) return 'unsigned';
      return { author: loaded.author, content: loaded.content, meta: loaded.meta };
    }
    // `in` is what the view follows; an id can also be a name every object knows, which is no preview.
    if (id in this.previews && Object.hasOwn(this.previews, id)) return this.previews[id];
    this.wantPreview(channel, id);
    return undefined;
  }

  private wantPreview(channel: string, id: string): void {
    if (this.askedPreviews.has(id)) return;
    this.askedPreviews.set(id, channel);
    const queue = this.previewQueue.get(channel) ?? [];
    this.previewQueue.set(channel, queue);
    if (queue.push(id) > 1) return;
    setTimeout(() => {
      while (queue.length > 0) this.send({ t: 'messages_get', channel, ids: queue.splice(0, 50) });
    }, 0);
  }

  /** Asks once who someone named somewhere is (who added a bot, say), if they are not a member. */
  knowName(id: string): void {
    this.wantName(id);
  }

  /** Ask once, in one frame per batch of messages, who an unknown author is. */
  private wantName(id: string): void {
    if (this.members[id] || this.askedNames.has(id)) return;
    // As many as there are former names kept: a server that makes up an author per message is not asked after each.
    if (typeof id !== 'string' || id.length > MAX_KEY || this.askedNames.size >= MAX_FORMER) return;
    this.askedNames.add(id);
    if (this.nameQueue.push(id) > 1) return;
    setTimeout(() => {
      // The server answers at most 50 ids per request.
      while (this.nameQueue.length > 0) this.send({ t: 'members_get', ids: this.nameQueue.splice(0, 50) });
    }, 0);
  }

  private onMessage(m: Message): void {
    // fix-10 (R16-1): a channel that is not in the list is none of ours. The server names it, and
    // nothing of it is counted, notified or kept: `markRead` could never clear a count for it.
    // Longer than a server takes from anyone: not put in a log and not announced.
    if (!this.fits(m)) return;
    const ch = this.channels.find((c) => c.id === m.channel);
    if (!ch) return;
    if (m.seq > ch.last_seq) ch.last_seq = m.seq;
    if (m.author !== this.me?.id) this.botSaid(m.channel, m.author, null);

    const timer = this.sendTimers.get(m.id);
    if (timer) {
      clearTimeout(timer);
      this.sendTimers.delete(m.id);
    }

    if (m.files?.length) this.refreshFiles(m.channel);
    const log = this.logs[m.channel];
    if (log?.loaded && log.moreAfter) {
      // Looking at an older place: the message is fetched on the way back.
      log.items = log.items.filter((x) => x.id !== m.id);
    } else if (log?.loaded) {
      this.insertLive(log, m);
    } else if (log?.loading) {
      const buf = this.buffered.get(m.channel) ?? [];
      // A page that never comes is not waited for with more than a log holds.
      if (buf.push(m) > MAX_LOG) buf.shift();
      this.buffered.set(m.channel, buf);
    }
    if (m.author === this.me?.id) {
      // Remembered as ours only as we signed it (R16-11).
      if (this.signedNow(m)) this.noteMine(m);
    }
    if (this.hooks.isViewing(this, m.channel) && !log?.moreAfter) {
      this.markRead(m.channel);
    } else if (m.author !== this.me?.id && !this.blocked.includes(m.author) && this.info && this.signed(this.info.id, m)) {
      // A blocked person's mention raises nothing either (R16-8).
      // Only what its author signed: a notification shows the text under their name, before
      // anyone has opened the channel where a check would mark it.
      // In a conversation every message is meant for us.
      const ping = this.pingsMe(m) || ch.kind === 'dm';
      if (ping) this.mentions[m.channel] = (this.mentions[m.channel] ?? 0) + 1;
      this.hooks.onUnseen(this, m, ping);
    }
  }

  /** Whether the author signed this message as it stands, checked now. */
  private signedNow(m: Message): boolean {
    const serverId = this.info?.id;
    return !!serverId && this.signed(serverId, m);
  }

  /** A few words of a message, for a list: what it says, or the files it carries. */
  wordsOf(content: string, meta: string | undefined): string {
    return snippet(content ? plainText(content, (id) => this.memberName(id)) : filesLabel(meta, (n) => tn('files.count', n)));
  }

  /** What is remembered of our messages belongs to one server and one identity. */
  private get mineKey(): string {
    return `schatter.mine.${this.info?.id ?? this.base}`;
  }

  private loadMine(): void {
    const me = this.me?.id;
    if (!me || this.mineFor === `${this.mineKey} ${me}`) return;
    this.mineFor = `${this.mineKey} ${me}`;
    this.mine.clear();
    const stored = loadJson<{ user?: unknown; items?: unknown } | null>(this.mineKey, null);
    if (!stored || typeof stored !== 'object' || stored.user !== me || !Array.isArray(stored.items)) return;
    for (const x of stored.items.slice(-MINE_MAX)) {
      if (!Array.isArray(x) || x.length !== 3 || !x.every((v) => typeof v === 'string')) continue;
      const [id, channel, text] = x as string[];
      if (id.length > 128 || channel.length > 128 || text.length > 1000) continue;
      this.mine.set(id, { channel, text: snippet(text) });
    }
  }

  /** A message of ours, from any of our devices, sent now or loaded with history. */
  private noteMine(m: Message): void {
    if (!this.me || m.author !== this.me.id || typeof m.id !== 'string') return;
    this.loadMine();
    if (this.mine.has(m.id)) return;
    this.mine.set(m.id, { channel: m.channel, text: this.wordsOf(m.content, m.meta) });
    for (const id of this.mine.keys()) {
      if (this.mine.size <= MINE_MAX) break;
      this.mine.delete(id);
    }
    this.saveMineSoon();
  }

  /** Written once for a burst: history brings many at once. */
  private saveMineSoon(): void {
    if (this.mineTimer) return;
    const key = this.mineKey;
    const user = this.me?.id;
    this.mineTimer = setTimeout(() => {
      this.mineTimer = null;
      if (this.mineFor !== `${key} ${user}`) return;
      saveJson(key, { user, items: [...this.mine].map(([id, m]) => [id, m.channel, m.text]) });
    }, 1000);
  }

  /** A checked reaction: whether it is someone else's to a message of ours, and if so, say so. */
  private reactedToMine(r: Extract<ServerMsg, { t: 'reaction' }>, item: UiMessage | undefined): void {
    const me = this.me?.id;
    if (!me || r.user === me || this.blocked.includes(r.user)) return;
    if (typeof r.emoji !== 'string' || typeof r.on !== 'boolean') return;
    this.loadMine();
    const known = this.mine.get(r.id);
    // fix-10 (R16-11): ours, and quoted, only as we signed it: a message in the log is checked now
    // if its check has not run yet; else what we remember of it. The server names the channel; a
    // message we know of in another one is not this one.
    if (item && item.verified === null && this.info) item.verified = this.signed(this.info.id, item);
    const signedItem = item?.verified === true ? item : undefined;
    const knownHere = known && known.channel === r.channel ? known : undefined;
    if (signedItem ? signedItem.author !== me : !knownHere) return;
    const text = signedItem ? this.wordsOf(signedItem.content, signedItem.meta) : (knownHere?.text ?? '');
    this.hooks.onReactionToMine(this, { channel: r.channel, id: r.id, user: r.user, emoji: r.emoji, on: r.on, text });
  }

  /** Whether a message that just arrived mentions us. */
  private pingsMe(m: Message): boolean {
    if (!this.me || m.author === this.me.id) return false;
    const meta = decodeMeta(m.meta);
    return !!meta.all || !!meta.here || !!meta.at?.includes(this.me.id);
  }

  private insertLive(log: ChannelLog, m: Message): void {
    const existing = log.items.findIndex((x) => x.id === m.id);
    if (existing >= 0) {
      if (!log.items[existing].pending) return; // duplicate delivery
      log.items.splice(existing, 1);
    }
    // Confirmed messages stay in seq order, ahead of anything still pending.
    let at = log.items.length;
    while (at > 0 && (log.items[at - 1].pending || log.items[at - 1].failed || log.items[at - 1].seq > m.seq)) at--;
    log.items.splice(at, 0, this.toUi(m));
    this.trimLog(log, 'newest');
    this.queueVerify(m.channel, m.id);
    // A log that is added to as messages come holds so many; the oldest are let go a page at a
    // time, so that the view moves once and not with every message, and can be asked for again.
    // Not while its reader has paged further back than that: the oldest are then what is being
    // read, and would be taken away under them with every message that comes.
    if (log.items.length === MAX_LOG + 1) {
      log.items.splice(0, HISTORY_PAGE);
      log.more = true;
    }
  }

  private onHistory(channel: string, all: Message[], more: boolean, moreAfter: boolean): void {
    const log = this.logs[channel];
    if (!log) return;
    // A page belongs to the channel it was asked for. A message signed for another channel would
    // pass its check there and be shown here: someone's words to one person, as said to all.
    // And it holds what a log holds at most, of messages no longer than a server takes: we asked for fifty.
    const messages = (Array.isArray(all) ? all : []).filter((m) => m?.channel === channel && this.fits(m)).slice(0, MAX_LOG);
    const cursor = this.historyCursor.get(channel) ?? 'newest';
    this.historyCursor.delete(channel);
    log.loading = false;
    if (cursor === 'around') {
      const items = messages.map((m) => this.toUi(m));
      this.buffered.delete(channel);
      log.items = items;
      log.more = more;
      log.moreAfter = moreAfter;
      log.loaded = true;
      for (const m of items) this.queueVerify(channel, m.id);
      this.highlight = this.jumpTarget;
      this.jumpTarget = null;
      return;
    }

    if (!log.loaded || cursor === 'newest') {
      const keep = log.items.filter((x) => x.pending || x.failed);
      const seen = new Set<string>();
      const items: UiMessage[] = [];
      for (const m of messages) {
        if (seen.has(m.id)) continue;
        seen.add(m.id);
        items.push(this.toUi(m));
      }
      for (const m of this.buffered.get(channel) ?? []) {
        if (seen.has(m.id)) continue;
        seen.add(m.id);
        items.push(this.toUi(m));
      }
      this.buffered.delete(channel);
      items.sort((a, b) => a.seq - b.seq);
      log.items = [...items, ...keep.filter((x) => !seen.has(x.id))];
      log.more = more;
      log.moreAfter = false;
      log.loaded = true;
      this.trimLog(log, 'newest');
      for (const m of items) this.queueVerify(channel, m.id);
      return;
    }

    const have = new Set(log.items.map((x) => x.id));
    const fresh = messages.filter((m) => !have.has(m.id)).map((m) => this.toUi(m));
    fresh.sort((a, b) => a.seq - b.seq);
    if (cursor === 'after') {
      const pending = log.items.filter((x) => x.pending || x.failed);
      const confirmed = log.items.filter((x) => !x.pending && !x.failed);
      log.items = [...confirmed, ...fresh, ...pending];
      log.moreAfter = moreAfter;
      this.trimLog(log, 'newest');
      if (!log.moreAfter && this.hooks.isViewing(this, channel)) this.markRead(channel);
    } else {
      log.items = [...fresh, ...log.items];
      log.more = more;
      this.trimLog(log, 'oldest');
    }
    for (const m of fresh) this.queueVerify(channel, m.id);
  }

  /**
   * Holds a log to `LOG_MAX` messages (fix-10: R16-3). `keep` is the end being read: the other
   * end goes, and the log says there is more there, so that it is fetched again on the way.
   * What is still being sent stays.
   */
  private trimLog(log: ChannelLog, keep: 'newest' | 'oldest'): void {
    const confirmed = log.items.filter((x) => !x.pending && !x.failed);
    const over = confirmed.length - LOG_MAX;
    if (over <= 0) return;
    const drop = new Set((keep === 'newest' ? confirmed.slice(0, over) : confirmed.slice(-over)).map((x) => x.id));
    log.items = log.items.filter((x) => !drop.has(x.id));
    if (keep === 'newest') log.more = true;
    else log.moreAfter = true;
  }

  /** Channels by when their log was last asked for, the longest ago first. */
  private logUse: string[] = [];

  /** A log is about to be (re)made for `channelId`: the logs used longest ago go, past `LOGS_MAX` (R16-3). */
  private useLog(channelId: string): void {
    this.logUse = [...this.logUse.filter((c) => c !== channelId), channelId];
    while (this.logUse.length > LOGS_MAX) {
      const old = this.logUse.find((c) => c !== this.activeChannel && c !== channelId);
      if (old === undefined) break;
      this.logUse = this.logUse.filter((c) => c !== old);
      delete this.logs[old];
      this.buffered.delete(old);
      this.historyCursor.delete(old);
    }
  }

  /** Load the newest page of a channel if it has not been loaded yet. */
  ensureHistory(channelId: string): void {
    const existing = this.logs[channelId];
    if (existing && (existing.loaded || existing.loading)) return;
    if (!this.connected) return;
    this.useLog(channelId);
    this.logs[channelId] = {
      items: existing?.items ?? [],
      more: false,
      moreAfter: false,
      loaded: false,
      loading: true,
    };
    this.historyCursor.set(channelId, 'newest');
    this.send({ t: 'history', channel: channelId, limit: HISTORY_PAGE });
  }

  /** Load one more page of older messages. */
  loadOlder(channelId: string): void {
    // ponytail: a page that was loaded stays loaded, and on the page: reading far back in a
    // channel holds every message passed on the way, fifty a page, until the channel is left
    // by a jump or the connection is made anew. The way up is to let go of the newest pages
    // while old ones are read and to set `moreAfter`, which `loadNewer` already fills again.
    const log = this.logs[channelId];
    if (!log || !log.loaded || log.loading || !log.more) return;
    const first = log.items.find((x) => !x.pending && !x.failed);
    if (!first) return;
    log.loading = true;
    this.historyCursor.set(channelId, 'before');
    if (!this.send({ t: 'history', channel: channelId, before: first.seq, limit: HISTORY_PAGE })) {
      log.loading = false;
      this.historyCursor.delete(channelId);
    }
  }

  /** After a jump: load one more page of newer messages. */
  loadNewer(channelId: string): void {
    const log = this.logs[channelId];
    if (!log || !log.loaded || log.loading || !log.moreAfter) return;
    const last = [...log.items].reverse().find((x) => !x.pending && !x.failed);
    if (!last) return;
    log.loading = true;
    this.historyCursor.set(channelId, 'after');
    if (!this.send({ t: 'history', channel: channelId, after: last.seq, limit: HISTORY_PAGE })) {
      log.loading = false;
      this.historyCursor.delete(channelId);
    }
  }

  /** Show the message `id`: scroll to it, loading the place around it if needed. */
  jump(channelId: string, id: string): void {
    const log = this.logs[channelId];
    if (log?.items.some((x) => x.id === id)) {
      this.highlight = id;
      return;
    }
    if (!this.connected || log?.loading) return;
    this.useLog(channelId);
    this.logs[channelId] = { items: [], more: false, moreAfter: false, loaded: false, loading: true };
    this.historyCursor.set(channelId, 'around');
    this.jumpTarget = id;
    this.send({ t: 'history', channel: channelId, around: id, limit: HISTORY_PAGE });
  }

  /** Back to the newest messages after a jump. */
  present(channelId: string): void {
    delete this.logs[channelId];
    this.historyCursor.delete(channelId);
    this.ensureHistory(channelId);
  }

  // -------------------------------------------------------------- commands

  /** Asks for the commands of the bots that may see `channelId`; the answer lands in `commands`. */
  askCommands(channelId: string): void {
    if (!this.has('commands')) return;
    this.commands = { channel: channelId, bots: this.commands?.channel === channelId ? this.commands.bots : null };
    this.send({ t: 'bot_commands', channel: channelId });
  }

  /**
   * An answer to `bot_commands`, for the place last asked about: only a list its bot signed for
   * this server, that reads as section 15 has it and is not empty, of a member marked a bot now,
   * each bot once. Nothing a bot sends opens or changes the composer: this is only kept.
   */
  private takeCommands(channel: string, bots: { bot: string; ts: number; commands: string; sig: string }[]): void {
    const serverId = this.info?.id;
    if (!serverId || this.commands?.channel !== channel) return;
    const kept: BotCommands[] = [];
    for (const b of bots.slice(0, 4 * COMMAND_LIMITS.bots)) {
      if (kept.some((k) => k.bot === b.bot) || !this.isBot(b.bot)) continue;
      if (!signedBy(b.bot, commandsPayload(serverId, b.ts, b.commands), b.sig)) continue;
      const list = readList(b.commands);
      if (list?.length) kept.push({ bot: b.bot, ts: b.ts, commands: list });
    }
    this.commands = { channel, bots: kept };
  }

  /**
   * The command a message runs, to be drawn as one quiet line: only from a message whose
   * signature held, that was never edited (a command cannot be), whose author is not blocked,
   * whose `meta` is a run in its form naming a member marked a bot now, and, where the bot's
   * list for this place is known here, that fits it. Otherwise its text stands alone.
   */
  commandOf(m: UiMessage): Run | null {
    if (m.verified !== true || m.edit || m.pending || m.failed || !m.content.trim() || this.blocked.includes(m.author)) return null;
    const run = readRun(m.meta);
    if (!run || !this.isBot(run.bot)) return null;
    const known = this.commands?.channel === m.channel ? this.commands.bots?.find((b) => b.bot === run.bot) : undefined;
    if (known) {
      const command = known.commands.find((c) => c.name === run.name);
      if (!command || !fits(run, command)) return null;
    }
    return run;
  }

  /** Runs a command: a message whose `meta` is `run` alone and whose text is the readable line. */
  runCommand(channelId: string, run: Run, content: string): void {
    this.sendMessage(channelId, content, {}, runMeta(run));
  }

  sendMessage(channelId: string, content: string, fields: MetaFields = {}, rawMeta?: string): void {
    const text = content.trim();
    if ((!text && !fields.files?.length) || !this.info || !this.me) return;
    const identity = this.hooks.identity();
    const id = ulid();
    const ts = Date.now();
    const meta = rawMeta ?? encodeMeta(this.has('mention') ? fields : { re: fields.re });
    const lim = this.info.limits;
    if (lim?.files_per_msg && (fields.files?.length ?? 0) > lim.files_per_msg) {
      throw new Error(tn('core.msg.filesPerMsg', lim.files_per_msg));
    }
    if (lim && meta !== undefined && new TextEncoder().encode(meta).length > lim.meta) {
      throw new Error(t('core.msg.metaTooBig'));
    }
    const sig = sign(
      identity,
      meta === undefined
        ? messagePayload(this.info.id, channelId, id, ts, text)
        : messagePayloadV2(this.info.id, channelId, id, ts, meta, text),
    );
    const item: UiMessage = {
      seq: PENDING_SEQ,
      id,
      channel: channelId,
      author: this.me.id,
      content: text,
      meta,
      re: fields.re,
      ts,
      at: ts,
      sig,
      pending: true,
      verified: true,
    };
    let log = this.logs[channelId];
    if (!log) {
      this.logs[channelId] = { items: [], more: false, moreAfter: false, loaded: false, loading: false };
      log = this.logs[channelId];
    }
    log.items.push(item);
    const frame: ClientMsg = { t: 'send', channel: channelId, id, ts, content: text, sig };
    if (meta !== undefined) frame.meta = meta;
    if (!this.send(frame)) {
      this.markFailed(id, t('core.conn.notConnected'));
      return;
    }
    this.sendTimers.set(
      id,
      setTimeout(() => {
        this.sendTimers.delete(id);
        this.markFailed(id, t('core.conn.noResponse'));
      }, SEND_TIMEOUT_MS),
    );
  }

  // --------------------------------------------------------------- ephemeral

  private ephFind(id: string): EphItem | undefined {
    for (const list of Object.values(this.ephemeral)) {
      const e = list.find((x) => x.id === id);
      if (e) return e;
    }
    return undefined;
  }

  private ephAdd(item: EphItem): void {
    // Through the state, not around it: `??=` would hand back the plain array, not its proxy.
    const list = this.ephemeral[item.channel];
    if (list) list.push(item);
    else this.ephemeral[item.channel] = [item];
    this.ephTimers.set(
      item.id,
      setTimeout(() => this.dismissEphemeral(item.id), Math.max(0, item.until - Date.now())),
    );
  }

  /**
   * Sends an ephemeral message: to whoever may see the channel and is connected now, stored by
   * nobody. Files go after it in pieces, each when the server says the last was passed on.
   */
  async sendEphemeral(channelId: string, content: string, files: { file: File; spoiler: boolean }[], ttl: number): Promise<void> {
    const text = content.trim();
    if ((!text && !files.length) || !this.info || !this.me) return;
    const lim = this.info.limits;
    const most = lim?.eph_files ?? 0;
    const total = files.reduce((a, f) => a + f.file.size, 0);
    if (files.length && total > most) throw new Error(t('chat.eph.tooLarge', { size: formatBytes(most) }));
    if (lim?.files_per_msg && files.length > lim.files_per_msg) throw new Error(tn('core.msg.filesPerMsg', lim.files_per_msg));
    if (files.some((f) => f.file.size === 0)) throw new Error(t('core.file.empty'));
    const bytes = await Promise.all(files.map(async (f) => new Uint8Array(await f.file.arrayBuffer())));
    const listed: MetaFile[] = await Promise.all(
      files.map(async ({ file, spoiler }, i) => ({
        n: safeFileName(file.name),
        s: file.size,
        h: await sha256Hex(bytes[i]),
        m: (file.type || 'application/octet-stream').slice(0, 100),
        ...(spoiler ? { sp: true as const } : {}),
      })),
    );
    if (new Set(listed.map((f) => f.h)).size < listed.length) throw new Error(t('chat.file.duplicate'));
    const meta = listed.length ? JSON.stringify({ files: listed }) : undefined;
    if (lim && meta !== undefined && new TextEncoder().encode(meta).length > lim.meta) throw new Error(t('core.msg.metaTooBig'));
    if (!this.connected) throw new Error(t('core.conn.notConnected'));

    const id = ulid();
    const ts = Date.now();
    const sig = sign(this.hooks.identity(), ephemeralPayload(this.info.id, channelId, id, ts, ttl, meta ?? '', text));
    this.ephAdd({
      id,
      channel: channelId,
      author: this.me.id,
      content: text,
      at: ts,
      until: ts + ttl * 1000,
      // What we send, we can see: the type comes from the bytes, as for every file shown.
      files: listed.map((f, i) => ({ ...f, got: 0, url: URL.createObjectURL(new Blob([bytes[i]], { type: pictureType(bytes[i]) })) })),
      mine: true,
      sending: true,
    });
    const item = this.ephFind(id)!;
    try {
      const frame: ClientMsg = { t: 'eph', channel: channelId, id, ts, ttl, content: text, sig };
      if (meta !== undefined) frame.meta = meta;
      const sent = this.send(frame) ? await this.ephWait(id, SEND_TIMEOUT_MS) : null;
      if (!sent) throw new Error(t('core.conn.notConnected'));
      item.to = sent.to;
      if (!sent.relay) return;
      const piece = Math.min(lim?.eph_piece || EPH_PIECE_MAX, EPH_PIECE_MAX);
      for (const [i, data] of bytes.entries()) {
        for (let at = 0; at < data.length; at += piece) {
          if (!item.sending) return;
          const chunk = data.subarray(at, at + piece);
          if (!this.send({ t: 'eph_piece', id, file: i, at, data: toBase64(chunk) })) throw new Error(t('core.conn.brokeOff'));
          await this.ephWait(id, EPH_ACK_MS);
          item.files[i].got = at + chunk.length;
        }
      }
    } catch (e) {
      if (item.sending) item.failed = e instanceof Error ? e.message : t('core.msg.sendingFailed');
    } finally {
      item.sending = false;
      this.ephWaits.delete(id);
    }
  }

  private ephWait(id: string, ms: number): Promise<{ to: number; relay: boolean } | null> {
    return new Promise((ok, fail) => {
      const timer = setTimeout(() => done(() => fail(new Error(t('core.conn.noResponse')))), ms);
      const done = (f: () => void) => {
        clearTimeout(timer);
        this.ephWaits.delete(id);
        f();
      };
      this.ephWaits.set(id, { ok: (v) => done(() => ok(v)), fail: (e) => done(() => fail(e)) });
    });
  }

  /** Stops sending the files of an ephemeral message of ours. */
  cancelEphemeral(id: string): void {
    const item = this.ephFind(id);
    if (!item?.mine || !item.sending) return;
    item.sending = false;
    item.failed = t('chat.eph.stopped');
    this.send({ t: 'eph_cancel', id });
    this.ephWaits.get(id)?.fail(new Error(item.failed));
  }

  /** Forgets an ephemeral message here and now. */
  dismissEphemeral(id: string): void {
    const item = this.ephFind(id);
    if (!item) return;
    if (item.forgetAt !== undefined) this.rememberEphGone(id, item.forgetAt);
    this.cancelEphemeral(id);
    this.ephDrop(item);
    const timer = this.ephTimers.get(id);
    if (timer) clearTimeout(timer);
    this.ephTimers.delete(id);
    for (const f of item.files) {
      if (!f.url) continue;
      URL.revokeObjectURL(f.url);
      if (!item.mine) this.ephKept -= f.s;
    }
    const list = this.ephemeral[item.channel]?.filter((x) => x.id !== id) ?? [];
    if (list.length) this.ephemeral[item.channel] = list;
    else delete this.ephemeral[item.channel];
  }

  /** Remembers that an ephemeral message went, until `until`; the oldest go first past `EPH_GONE_MAX`. */
  private rememberEphGone(id: string, until: number): void {
    const now = Date.now();
    for (const [old, at] of this.ephGone) if (at <= now) this.ephGone.delete(old);
    while (this.ephGone.size >= EPH_GONE_MAX) this.ephGone.delete(this.ephGone.keys().next().value!);
    this.ephGone.set(id, until);
  }

  /** Lets go of the pieces of an incoming message's files that are not whole. */
  private ephDrop(item: EphItem, reason?: string): void {
    if (!this.ephParts.delete(item.id)) return;
    for (const f of item.files) {
      if (f.url || f.error) continue;
      this.ephHeld -= f.s;
      if (reason) f.error = reason;
    }
  }

  /** The connection is gone: nothing more arrives, and nothing more of ours goes out. */
  private ephBrokeOff(): void {
    for (const list of Object.values(this.ephemeral)) {
      for (const item of list) {
        if (item.mine && item.sending) {
          item.sending = false;
          item.failed = t('core.conn.brokeOff');
        }
        this.ephDrop(item, t('core.conn.brokeOff'));
      }
    }
    for (const w of [...this.ephWaits.values()]) w.fail(new Error(t('core.conn.brokeOff')));
  }

  private onEph(e: Ephemeral): void {
    const info = this.info;
    if (!info || !this.me || typeof e !== 'object' || e === null) return;
    const now = Date.now();
    // Checked as if no server had looked: it may hand on anything, or something old again.
    // fix-10 (R11-3, R11-4): ids in the form the server holds them to, and one that went (dismissed,
    // or run out) is not shown again while it would still count as fresh.
    if (typeof e.id !== 'string' || !MSG_ID.test(e.id) || this.ephFind(e.id) || typeof e.content !== 'string') return;
    if ((this.ephGone.get(e.id) ?? 0) > now) return;
    if (typeof e.channel !== 'string' || !CHANNEL_ID.test(e.channel) || typeof e.author !== 'string' || !USER_ID.test(e.author)) return;
    if (!Number.isSafeInteger(e.ttl) || e.ttl < 10 || e.ttl > 86400) return;
    if (!Number.isSafeInteger(e.ts) || e.ts > now + EPH_SLACK_MS || e.ts + e.ttl * 1000 + EPH_SLACK_MS < now) return;
    if (e.content.length > MAX_CONTENT_LEN * 2 || (e.meta !== undefined && typeof e.meta !== 'string')) return;
    const files = parseEphFiles(e.meta);
    if (!files || (!e.content.trim() && !files.length)) return;
    if (typeof e.author !== 'string' || typeof e.channel !== 'string' || typeof e.sig !== 'string') return;
    if (!signedBy(e.author, signedText.ephemeral(info.id, e), e.sig)) return;
    if (this.blocked.includes(e.author)) return;
    // Shown once. The server holds the signed message and could hand it out again after it was
    // read and put away, for as long as it counts as of now.
    const once = `${e.author} ${e.id}`;
    const gone = e.ts + e.ttl * 1000 + EPH_SLACK_MS;
    if (this.ephSeen.has(once)) return;
    if (this.ephSeen.size >= EPH_SEEN_MAX) {
      for (const [key, until] of this.ephSeen) if (until < now) this.ephSeen.delete(key);
      if (this.ephSeen.size >= EPH_SEEN_MAX) return;
    }
    const held = Object.values(this.ephemeral).flat();
    if (held.length >= EPH_ITEMS_MAX || held.filter((x) => x.author === e.author && !x.mine).length >= EPH_AUTHOR_MAX) return;

    const total = files.reduce((a, f) => a + f.s, 0);
    // What arrives becomes whole, so both count against what is kept whole.
    const room =
      total <= Math.min(info.limits?.eph_files ?? 0, EPH_HELD_MAX) &&
      this.ephHeld + total <= EPH_HELD_MAX &&
      this.ephKept + this.ephHeld + total <= EPH_KEPT_MAX;
    const mine = e.author === this.me.id;
    this.ephSeen.set(once, gone);
    this.ephAdd({
      id: e.id,
      channel: e.channel,
      author: e.author,
      content: e.content,
      at: Number.isSafeInteger(e.at) ? e.at : now,
      // For as long as its author wanted from when it came, and never past when it stops being of now.
      until: Math.min(now + e.ttl * 1000, gone),
      files: files.map((f) => ({ ...f, got: 0, ...(room ? {} : { error: t('chat.eph.tooMuch') }) })),
      // Even from another device of ours it arrived here; this tab sent nothing.
      mine: false,
    });
    if (files.length && room) {
      this.ephParts.set(e.id, files.map(() => []));
      this.ephHeld += total;
    }
    if (this.channel(e.channel)) return this.ephArrived(e);
    // From someone we have no conversation with yet: it is ours if its id says so.
    const id = dmChannelId(info.id, this.me.id, e.author);
    if (id !== e.channel || mine) return this.dismissEphemeral(e.id);
    if (!this.channel(id)) {
      if (!this.roomFor('dm')) return this.dismissEphemeral(e.id);
      this.channels.push(dmChannel({ channel: id, peer: e.author, last_seq: 0, read_seq: 0 }));
    }
    this.ephArrived(e);
  }

  private ephArrived(e: Ephemeral): void {
    if (e.author === this.me?.id || this.hooks.isViewing(this, e.channel)) return;
    this.ephUnseen[e.channel] = (this.ephUnseen[e.channel] ?? 0) + 1;
    this.hooks.onEphemeral(this, e);
  }

  private onEphPiece(msg: { id: string; file: number; at: number; data: string }): void {
    const item = this.ephFind(msg.id);
    const parts = this.ephParts.get(msg.id)?.[msg.file];
    const f = item?.files[msg.file];
    if (!item || !parts || !f || f.url || f.error) return;
    let bytes: Uint8Array;
    try {
      bytes = fromBase64(msg.data);
    } catch {
      bytes = new Uint8Array();
    }
    if (msg.at !== f.got || bytes.length === 0 || f.got + bytes.length > f.s) {
      return this.ephBroken(item, msg.file, t('chat.eph.damaged'));
    }
    parts.push(bytes);
    f.got += bytes.length;
    if (f.got === f.s) void this.ephWhole(item, msg.file);
  }

  /** A file that will not arrive whole: its pieces go. */
  private ephBroken(item: EphItem, file: number, reason: string): void {
    const f = item.files[file];
    const parts = this.ephParts.get(item.id);
    if (!f || !parts || f.url || f.error) return;
    parts[file] = [];
    this.ephHeld -= f.s;
    f.error = reason;
  }

  private async ephWhole(item: EphItem, file: number): Promise<void> {
    const parts = this.ephParts.get(item.id);
    const f = item.files[file];
    if (!parts || !f) return;
    const bytes = new Uint8Array(await new Blob(parts[file] as BlobPart[]).arrayBuffer());
    const hash = await sha256Hex(bytes);
    // Dismissed or gone meanwhile: nothing to show it in.
    if (this.ephParts.get(item.id) !== parts || f.url || f.error) return;
    parts[file] = [];
    this.ephHeld -= f.s;
    if (hash !== f.h) {
      f.error = t('core.file.notSigned');
      return;
    }
    f.url = URL.createObjectURL(new Blob([bytes], { type: pictureType(bytes) }));
    this.ephKept += f.s;
    if (item.files.every((x) => x.url || x.error)) this.ephParts.delete(item.id);
  }

  private onEphEnd(id: string, reason: string): void {
    const item = this.ephFind(id);
    if (!item) return;
    const why =
      ({
        gone: item.mine ? t('chat.eph.stopped') : t('chat.eph.senderGone'),
        stalled: t('chat.eph.stalled'),
        behind: t('chat.eph.behind'),
        access: item.mine ? t('chat.eph.nobody') : t('chat.eph.access'),
        damaged: t('chat.eph.damaged'),
        nobody: t('chat.eph.nobody'),
      } as Record<string, string>)[reason] ?? t('chat.eph.stalled');
    if (item.mine) {
      if (!item.sending) return;
      item.sending = false;
      item.failed = why;
      this.ephWaits.get(id)?.fail(new Error(why));
      return;
    }
    this.ephDrop(item, why);
  }

  // ------------------------------------------------------------------- files

  /** Address of a file; `name` is only for the browser's "save as". */
  fileUrl(hash: string, name: string): string {
    return `${this.base}/f/${hash}/${encodeURIComponent(name)}?k=${this.fileKey}`;
  }

  /**
   * The file's bytes, after they were hashed and found to be what the sender signed: the server
   * could otherwise show us anything under that name. The type comes from the bytes, not from the
   * server, so a signed file can never become a page.
   */
  private async checkedBlob(hash: string, name: string, max = CHECKED_MAX, type?: string): Promise<Blob> {
    const res = await fetch(this.fileUrl(hash, name)).catch(() => null);
    if (!res?.ok) throw new Error(t('core.file.notLoaded'));
    // Held whole to be hashed, so only up to a size; the server does not get to say how much that is.
    // What broke off on the way did not load; only what is too large was not checked.
    const bytes = await bodyUpTo(res, max).catch(() => undefined);
    if (bytes === undefined) throw new Error(t('core.file.notLoaded'));
    if (!bytes) throw new Error(t('core.file.notChecked'));
    if ((await sha256Hex(bytes as BufferSource)) !== hash) throw new Error(t('core.file.notSigned'));
    return new Blob([bytes as BlobPart], { type: type ?? pictureType(bytes) });
  }

  /** A checked `blob:` address of a thumbnail, fetched and checked once: thumbnails are small and shown again and again. */
  checkedUrl(hash: string, name: string): Promise<string> {
    // ponytail: never let go of. Every thumbnail seen stays in memory until the page is closed,
    // also after the connection ended: up to 64 KB each as this app makes them, and whatever
    // another client chose to call a thumbnail. The way up is to revoke the address when the
    // last message that shows it is no longer loaded, and to refuse a thumbnail above a size.
    let p = this.checked.get(hash);
    if (!p) {
      p = this.checkedBlob(hash, name, THUMB_MAX).then((blob) => URL.createObjectURL(blob));
      p.catch(() => this.checked.delete(hash));
      this.checked.set(hash, p);
    }
    return p;
  }

  /** A checked `blob:` address of an original, fetched for each opening; the caller revokes it. */
  async checkedOriginal(hash: string, name: string): Promise<string> {
    return URL.createObjectURL(await this.checkedBlob(hash, name));
  }

  /**
   * The same for sound and film, to be played from what was checked and not from the server's
   * address: under the type its sender signed if that is one of the two, which a player needs
   * and which makes no page of it.
   */
  async checkedMedia(hash: string, name: string, type: string): Promise<string> {
    return URL.createObjectURL(await this.checkedBlob(hash, name, CHECKED_MAX, mediaType(type) ?? undefined));
  }

  /** The files a message shows: what its signed `meta` lists, joined by hash with what the server still holds. */
  filesOf(m: UiMessage): ShownFile[] {
    const listed = decodeMeta(m.meta).files ?? [];
    // The server's list is not signed either; a broken one must not stop the channel from showing.
    const refs = Array.isArray(m.files) ? m.files : [];
    return listed.map((f) => {
      const ref = refs.find((r) => r?.h === f.h);
      // Shown and saved under the name its author signed. The server's name for it is not signed:
      // it stands beside the other where it differs, as the server's.
      if (ref) return { ...f, id: ref.id, name: f.n, filed: filedAs(f.n, ref.n), gone: false };
      // Our own message waits for the server's answer, which carries the refs.
      return { ...f, name: f.n, gone: !m.pending };
    });
  }

  /** Asks for the files of a channel for the open browser; they arrive in `fileEntries`. */
  loadFiles(channelId: string): void {
    this.filesOpen = true;
    this.send({ t: 'files_list', channel: channelId });
  }

  /** The browser closed: its lists are let go of and no longer kept current. */
  forgetFiles(): void {
    this.filesOpen = false;
    this.fileEntries = {};
  }

  /** Keeps a list we already hold current. */
  private refreshFiles(channelId: string): void {
    if (channelId in this.fileEntries) this.loadFiles(channelId);
  }

  /** Renames and/or moves a file; `file` carries where it is now. */
  moveFile(channel: string, file: FileEntry, folder: string, name: string): void {
    const id = this.act({ k: 'file_move', file: file.id, from: placeOf(file), folder, name });
    if (id) this.fileActs.set(id, channel);
  }

  deleteFile(channel: string, file: FileEntry): void {
    const id = this.act({ k: 'file_delete', file: file.id, name: placeOf(file) });
    if (id) this.fileActs.set(id, channel);
  }

  /** Asks for permission to upload as `id`; resolves with the address to PUT to. */
  private ticket(id: string, channel: string, size: number, sha256: string, signal: AbortSignal): Promise<string> {
    return new Promise<string>((ok, fail) => {
      const timer = setTimeout(() => done(() => fail(new Error(t('core.conn.noResponse')))), SEND_TIMEOUT_MS);
      const abort = () => done(() => fail(signal.reason));
      signal.addEventListener('abort', abort, { once: true });
      const done = (f: () => void) => {
        clearTimeout(timer);
        signal.removeEventListener('abort', abort);
        this.tickets.delete(id);
        f();
      };
      this.tickets.set(id, {
        ok: (url) => done(() => ok(url.startsWith('http') ? url : this.base + url)),
        fail: (e) => done(() => fail(e)),
      });
      if (!this.send({ t: 'file_begin', id, channel, size, sha256 })) {
        done(() => fail(new Error(t('core.conn.notConnected'))));
      }
    });
  }

  /** Sends one blob in pieces, resuming where the server says it is. */
  private async transfer(channel: string, data: Blob, sha256: string, signal: AbortSignal, progress: (n: number) => void) {
    if (data.size === 0) throw new Error(t('core.file.empty'));
    signal.throwIfAborted();
    const id = ulid();
    try {
      await this.pieces(await this.ticket(id, channel, data.size, sha256, signal), data, signal, progress);
    } catch (e) {
      // The ticket would hold one of our four places for half an hour. The server handles frames
      // in order, so this also ends a ticket that is still on its way; an unknown id is ignored.
      this.send({ t: 'file_cancel', id });
      throw e;
    }
  }

  private async pieces(url: string, data: Blob, signal: AbortSignal, progress: (n: number) => void) {
    const chunk = this.info?.limits?.upload_chunk ?? 512 * 1024;
    let at = 0;
    let tries = 0;
    for (;;) {
      signal.throwIfAborted();
      if (at >= data.size) throw new Error(t('core.file.notAccepted'));
      let res: Response;
      try {
        res = await fetch(`${url}?at=${at}`, { method: 'PUT', body: data.slice(at, at + chunk), signal });
      } catch (e) {
        if (signal.aborted) throw e;
        if (++tries >= 5) throw new Error(t('core.conn.brokeOff'));
        await new Promise((r) => setTimeout(r, 500 * tries));
        continue;
      }
      if (res.status === 201) return progress(data.size);
      if (res.status === 204) {
        at = Math.min(data.size, at + chunk);
        tries = 0;
        progress(at);
      } else if (res.status === 409) {
        if (++tries >= 5) throw new Error(t('core.file.disagree'));
        at = Number(((await res.json().catch(() => ({}))) as { at?: number }).at ?? at);
      } else if (res.status === 404) {
        throw new Error(t('core.file.interrupted'));
      } else if (res.status === 422) {
        throw new Error(t('core.file.damaged'));
      } else {
        if (++tries >= 5) throw new Error(t('core.file.refusedStatus', { status: res.status }));
        await new Promise((r) => setTimeout(r, 500 * tries));
      }
    }
  }

  /**
   * Waits until fewer than two uploads run. Each holds at most one ticket at a time (the thumbnail
   * ends before the file begins), so chat and the file browser together stay within the server's
   * four per member.
   */
  private async uploadTurn(signal: AbortSignal): Promise<void> {
    signal.throwIfAborted();
    if (this.uploading < 2) {
      this.uploading++;
      return;
    }
    await new Promise<void>((ok, fail) => {
      const go = () => {
        signal.removeEventListener('abort', quit);
        ok();
      };
      const quit = () => {
        this.uploadQueue = this.uploadQueue.filter((g) => g !== go);
        fail(signal.reason);
      };
      signal.addEventListener('abort', quit, { once: true });
      this.uploadQueue.push(go);
    });
  }

  /** An upload ended: its turn goes to the next one waiting. */
  private uploadDone(): void {
    const next = this.uploadQueue.shift();
    if (next) next();
    else this.uploading--;
  }

  /** Uploads a file (and its thumbnail) to a channel; the result goes into the message's `files`. */
  async upload(
    channelId: string,
    file: File,
    opts: { spoiler: boolean; onProgress(sent: number, of: number): void; signal: AbortSignal },
  ): Promise<MetaFile> {
    const max = this.info?.limits?.upload ?? 0;
    if (!max) throw new Error(t('core.file.noUploads'));
    if (file.size > max) throw new Error(t('core.file.tooLarge', { limit: Math.round(max / 1e6) }));
    await this.uploadTurn(opts.signal);
    try {
      return await this.uploadNow(channelId, file, opts);
    } finally {
      this.uploadDone();
    }
  }

  private async uploadNow(
    channelId: string,
    file: File,
    opts: { spoiler: boolean; onProgress(sent: number, of: number): void; signal: AbortSignal },
  ): Promise<MetaFile> {
    // ponytail: the whole file is held in memory to strip and hash it; streaming needs an incremental hash.
    let bytes: Uint8Array = new Uint8Array(await file.arrayBuffer());
    if (this.hooks.stripLocation()) bytes = stripMetadata(bytes);
    const h = await sha256Hex(bytes as BufferSource);
    const thumb = file.type.startsWith('image/') ? await thumbnail(file) : null;
    const thumbHash = thumb ? await sha256Hex(await thumb.blob.arrayBuffer()) : undefined;
    const total = bytes.length + (thumb?.blob.size ?? 0);
    const lead = thumb?.blob.size ?? 0;
    if (thumb) await this.transfer(channelId, thumb.blob, thumbHash!, opts.signal, (n) => opts.onProgress(n, total));
    await this.transfer(channelId, new Blob([bytes as BlobPart]), h, opts.signal, (n) => opts.onProgress(lead + n, total));
    const out: MetaFile = { h, n: safeFileName(file.name), s: bytes.length, m: (file.type || 'application/octet-stream').slice(0, 100) };
    if (thumb) Object.assign(out, { w: thumb.w, ht: thumb.h, t: thumbHash });
    if (opts.spoiler) out.sp = true;
    return out;
  }

  retryMessage(channelId: string, id: string): void {
    const log = this.logs[channelId];
    const idx = log?.items.findIndex((x) => x.id === id) ?? -1;
    if (!log || idx < 0) return;
    const [old] = log.items.splice(idx, 1);
    this.sendMessage(channelId, old.content, decodeMeta(old.meta));
  }

  /** Replace the text of one of our own messages. */
  editMessage(m: UiMessage, content: string): void {
    const text = content.trim();
    if (!text || !this.info || text === m.content) return;
    const ts = Date.now();
    const sig = sign(this.hooks.identity(), editPayload(this.info.id, m.channel, m.id, ts, m.meta ?? '', text));
    const frame: ClientMsg = { t: 'edit', channel: m.channel, id: m.id, ts, content: text, sig };
    if (m.meta !== undefined) frame.meta = m.meta;
    if (this.send(frame)) this.edits.set(m.id, text);
  }

  /** Add or take back our reaction. */
  react(m: UiMessage, emoji: string, on: boolean): void {
    if (!this.info) return;
    const ts = Date.now();
    const sig = sign(this.hooks.identity(), reactPayload(this.info.id, m.channel, m.id, ts, on, emoji));
    this.send({ t: 'react', channel: m.channel, id: m.id, emoji, on, ts, sig });
  }

  discardMessage(channelId: string, id: string): void {
    const log = this.logs[channelId];
    const idx = log?.items.findIndex((x) => x.id === id) ?? -1;
    if (log && idx >= 0) log.items.splice(idx, 1);
  }

  private markFailed(id: string, reason: string): boolean {
    for (const log of Object.values(this.logs)) {
      const item = log.items.find((x) => x.id === id);
      if (item && item.pending) {
        item.pending = false;
        item.failed = reason || t('core.msg.sendingFailed');
        const timer = this.sendTimers.get(id);
        if (timer) clearTimeout(timer);
        this.sendTimers.delete(id);
        return true;
      }
    }
    return false;
  }

  private failPending(reason: string): void {
    for (const log of Object.values(this.logs)) {
      for (const item of log.items) {
        if (item.pending) {
          item.pending = false;
          item.failed = reason;
        }
      }
    }
    for (const t of this.sendTimers.values()) clearTimeout(t);
    this.sendTimers.clear();
  }

  /**
   * The view says which messages with unchecked reaction counts are on screen, the most
   * important first. Their signed reactions are fetched one message after the other and counted
   * here; what is not on screen is not asked for, and nothing is asked for twice.
   */
  watchReactions(channel: string, ids: string[]): void {
    this.reactWanted = { channel, ids };
    this.pumpReactions();
  }

  // ponytail: one request per message, so a screen full of reactions takes a few seconds to be
  // checked. A request that takes several ids would do a page in one; that needs the server.
  private pumpReactions(): void {
    if (this.reactJob || this.reactTimer || this.reactSilent >= 3 || !this.connected || !this.has('react')) return;
    const { channel, ids } = this.reactWanted;
    const items = this.logs[channel]?.items ?? [];
    const id = ids.find((id) => {
      const item = items.find((x) => x.id === id);
      return !!item?.reactions?.length && !item.reactionsChecked && (this.reactTries.get(id) ?? 0) < 2;
    });
    if (id === undefined) return;
    const now = performance.now();
    this.reactTokens = Math.min(REACT_BURST, this.reactTokens + (now - this.reactStamp) / REACT_EVERY_MS);
    this.reactStamp = now;
    if (this.reactTokens < 1) {
      this.pauseReactions((1 - this.reactTokens) * REACT_EVERY_MS);
      return;
    }
    if (!this.send({ t: 'reactions_get', id })) return;
    this.reactTokens -= 1;
    const timer = setTimeout(() => {
      // No answer: a server that does not know the request, or one that keeps the answer back.
      if (this.connected) this.reactSilent += 1;
      this.endReactionJob(true);
    }, REACT_TIMEOUT_MS);
    this.reactJob = { channel, id, items: null, at: 0, by: [], live: [], gone: false, timer };
  }

  private pauseReactions(ms: number): void {
    if (this.reactTimer) clearTimeout(this.reactTimer);
    this.reactTimer = setTimeout(() => {
      this.reactTimer = null;
      this.pumpReactions();
    }, ms);
  }

  /** The fetch under way is over. `failed`: it came to nothing, and the next one waits a while. */
  private endReactionJob(failed = false): void {
    const job = this.reactJob;
    if (!job) return;
    clearTimeout(job.timer);
    this.reactJob = null;
    if (failed) {
      this.reactTries.set(job.id, (this.reactTries.get(job.id) ?? 0) + 1);
      this.pauseReactions(5000);
    } else {
      this.pumpReactions();
    }
  }

  private onReactions(id: string, items: Reaction[]): void {
    const job = this.reactJob;
    // Only the answer to what was asked, and only once.
    if (!job || job.id !== id || job.items !== null) return;
    clearTimeout(job.timer);
    this.reactSilent = 0;
    job.items = Array.isArray(items) ? items : [];
    this.scheduleVerify();
  }

  /** Checks the reactions of the fetch under way until the time `until`; true when none are left. */
  private checkReactions(serverId: string, until: number): boolean {
    const job = this.reactJob;
    if (!job || job.items === null) return true;
    while (job.at < job.items.length) {
      if (performance.now() >= until) return false;
      const r = job.items[job.at++];
      if (typeof r?.emoji !== 'string' || r.emoji.length > 64 || typeof r.user !== 'string') continue;
      let entry = job.by.find((x) => x.e === r.emoji);
      // The same reaction twice counts once, so the second need not be checked.
      if (entry?.users.includes(r.user) || (!entry && job.by.length >= REACT_EMOJI)) continue;
      if (!signedBy(r.user, signedText.react(serverId, job.channel, job.id, r.ts, true, r.emoji), r.sig)) continue;
      if (!entry) job.by.push((entry = { e: r.emoji, users: [] }));
      entry.users.push(r.user);
    }
    const item = this.logs[job.channel]?.items.find((x) => x.id === job.id);
    if (item) {
      // Chips keep their places; what the server counted and nobody signed is gone.
      const before = Array.isArray(item.reactions) ? item.reactions.map((r) => r?.e) : [];
      item.reactions = [...new Set([...before, ...job.by.map((x) => x.e)])]
        .map((e) => this.chip(e, job.by.find((x) => x.e === e)?.users ?? []))
        .filter((r) => r.n > 0);
      item.reactionsChecked = true;
      // What arrived by itself in the meantime, in the order it came: the answer may be older.
      for (const l of job.live) this.applyReaction(item, l.user, l.emoji, l.on);
      for (const r of item.reactions) for (const user of (r.by ?? []).slice(0, REACT_NAMES)) this.wantName(user);
    }
    this.endReactionJob();
    return true;
  }

  private chip(e: string, by: string[]): ShownReaction {
    return { e, n: by.length, me: by.includes(this.me?.id ?? ''), by };
  }

  /** One checked reaction, given or taken back, on a message whose reactions are all checked. */
  private applyReaction(item: UiMessage, user: string, emoji: string, on: boolean): void {
    // Read back after assigning: the stored array is a reactive copy.
    item.reactions ??= [];
    const list = item.reactions;
    const at = list.findIndex((r) => r.e === emoji);
    // fix-10 (R16-10): what arrives by itself is held to what a fetch is held to: 64 characters
    // (frames.ts), `MAX_REACTIONS` different emoji, as the core keeps. Who gave one is counted once.
    if (at < 0 && (!on || list.length >= MAX_REACTIONS)) return;
    const by = (list[at]?.by ?? []).filter((u) => u !== user);
    if (on) by.push(user);
    if (by.length === 0) {
      if (at >= 0) list.splice(at, 1);
    } else if (at >= 0) {
      list[at] = this.chip(emoji, by);
    } else if (list.length < MAX_REACTIONS) {
      list.push(this.chip(emoji, by));
    }
  }

  private queueVerify(channel: string, id: string): void {
    this.verifyQueue.push({ channel, id });
    this.scheduleVerify();
  }

  private scheduleVerify(): void {
    if (this.verifyScheduled) return;
    this.verifyScheduled = true;
    setTimeout(() => this.runVerify(), 0);
  }

  /** Whether the author signed this message as it stands: the original, or its last edit. */
  private signed(serverId: string, m: Message): boolean {
    return signedBy(m.author, signedText.message(serverId, m), m.edit ? m.edit.sig : m.sig);
  }

  /** Verify signatures in small time slices so long histories never block the UI. */
  private runVerify(): void {
    const serverId = this.info?.id;
    const start = performance.now();
    while (serverId && this.verifyQueue.length > 0 && performance.now() - start < 8) {
      const job = this.verifyQueue.pop()!; // newest (visible) first
      const item = this.logs[job.channel]?.items.find((x) => x.id === job.id);
      if (!item || item.verified !== null) continue;
      item.verified = this.signed(serverId, item);
      // Ours, as we signed it: remembered for the reactions to it (R16-11).
      if (item.verified && item.author === this.me?.id) this.noteMine(item);
    }
    // The originals of replies come after what is in the log itself.
    while (serverId && this.previewChecks.length > 0 && performance.now() - start < 8) {
      const m = this.previewChecks.shift()!;
      this.previews[m.id] = this.signed(serverId, m) ? { author: m.author, content: m.content, meta: m.meta } : 'unsigned';
    }
    const reactionsDone = !serverId || this.checkReactions(serverId, start + 8);
    if (serverId && (this.verifyQueue.length + this.previewChecks.length > 0 || !reactionsDone)) {
      setTimeout(() => this.runVerify(), 0);
    } else {
      this.verifyScheduled = false;
    }
  }

  private get readKey(): string {
    return `schatter.read.${this.info?.id ?? this.base}`;
  }

  private saveRead(): void {
    // Only the channels there are now: one deleted since is not kept for ever (R16-13).
    const read: Record<string, number> = {};
    for (const c of this.channels) if (this.lastRead[c.id] !== undefined) read[c.id] = this.lastRead[c.id];
    saveJson(this.readKey, read);
  }

  /**
   * The server was removed from the list: what this browser kept for it goes too (fix-10: R16-13).
   * `shared`: another entry of the list is the same server, whose keys by id are left alone.
   */
  forgetStorage(shared = false): void {
    const keys = [`schatter.read.${this.base}`, `schatter.mine.${this.base}`, `schatter.archived.${this.base}`];
    const id = this.info?.id ?? this.provenId;
    if (id && !shared) keys.push(`schatter.read.${id}`, `schatter.mine.${id}`, `schatter.archived.${id}`);
    for (const key of keys) forgetJson(key);
    const pins = loadJson<Record<string, string>>(PINS_KEY, {});
    if (pins && typeof pins === 'object' && Object.hasOwn(pins, this.base)) {
      delete pins[this.base];
      saveJson(PINS_KEY, pins);
    }
  }

  markRead(channelId: string): void {
    const ch = this.channel(channelId);
    if (!ch) return;
    this.mentions[channelId] = 0;
    this.hooks.onChannelRead(this, channelId);
    if (this.ephUnseen[channelId]) delete this.ephUnseen[channelId];
    if ((this.lastRead[channelId] ?? -1) >= ch.last_seq) return;
    this.lastRead[channelId] = ch.last_seq;
    if (!this.has('read')) {
      this.saveRead();
      return;
    }
    // Told to the server a moment later, once for a burst of messages.
    if (this.readTimers.has(channelId)) return;
    this.readTimers.set(
      channelId,
      setTimeout(() => {
        this.readTimers.delete(channelId);
        const seq = this.lastRead[channelId];
        if (seq !== undefined) this.send({ t: 'read', channel: channelId, seq });
      }, 400),
    );
  }

  select(channelId: string): void {
    const ch = this.channel(channelId);
    if (!this.hasChat(ch)) return;
    this.activeChannel = channelId;
    if (ch?.kind !== 'dm') this.lastText = channelId;
    this.ensureHistory(channelId);
    this.askKept(channelId);
    if (this.hooks.isViewing(this, channelId)) this.markRead(channelId);
  }

  /** Asks which panels are kept at the top of a channel (not a conversation), where the server has them. */
  private askKept(channelId: string): void {
    const ch = this.channel(channelId);
    if (!ch || ch.kind === 'dm' || !this.has('kept') || !this.hasChat(ch)) return;
    this.send({ t: 'kept_get', channel: channelId });
  }

  /**
   * Takes in what is kept at the top of a channel, whole: only for a channel we see, and of it only
   * a message of that channel whose author is a member marked a bot now, signed as it stands, with
   * a text and a panel, one per bot, at most three. A server can name anything; that is drawn.
   */
  private onKept(channelId: string, messages: Message[]): void {
    const ch = this.channel(channelId);
    const serverId = this.info?.id;
    if (!ch || ch.kind === 'dm' || !serverId || messages.length > PANEL_LIMITS.kept) return;
    const authors = new Set<string>();
    const list: Message[] = [];
    for (const m of messages) {
      if (m.channel !== channelId || !this.fits(m) || authors.has(m.author) || !this.isBot(m.author)) continue;
      if (!m.content.trim() || !readPanel(m.meta) || !this.signed(serverId, m)) continue;
      authors.add(m.author);
      list.push(m);
    }
    if (list.length) this.kept[channelId] = list;
    else delete this.kept[channelId];
  }

  /** A kept message follows its edits, checked against its author; one not signed, or without a panel, is let go. */
  private keptEdited(msg: Extract<ServerMsg, { t: 'edited' }>): void {
    const list = this.kept[msg.channel];
    const at = list?.findIndex((m) => m.id === msg.id) ?? -1;
    if (!list || at < 0) return;
    const old = list[at];
    if (old.edit && !(msg.edit.ts > old.edit.ts)) return;
    const payload = signedText.edit(this.info?.id ?? '', msg.channel, msg.id, msg.edit.ts, msg.meta, msg.content);
    if (signedBy(old.author, payload, msg.edit.sig) && msg.content.trim() && readPanel(msg.meta)) {
      list[at] = { ...old, content: msg.content, meta: msg.meta, edit: msg.edit };
    } else {
      this.unkeep(msg.channel, (m) => m.id === msg.id);
    }
  }

  private unkeep(channelId: string, gone: (m: Message) => boolean): void {
    const list = this.kept[channelId];
    if (!list?.some(gone)) return;
    const left = list.filter((m) => !gone(m));
    if (left.length) this.kept[channelId] = left;
    else delete this.kept[channelId];
  }

  /** Whether `id` is kept at the top of its channel. */
  isKept(channelId: string, id: string): boolean {
    return !!this.kept[channelId]?.some((m) => m.id === id);
  }

  /**
   * Whether we may keep this message's panel at the top of its channel, or let it go: a bot's
   * message with a panel, in a channel (not a conversation) where we may manage messages, and we
   * are no bot ourselves. The server decides again.
   */
  canKeep(m: UiMessage): boolean {
    const ch = this.channel(m.channel);
    if (!this.has('kept') || !ch || ch.kind === 'dm' || !this.me || this.isBot(this.me.id)) return false;
    if (m.pending || m.failed || m.verified !== true || !this.isBot(m.author) || !readPanel(m.meta)) return false;
    return !this.timedOutUntil && this.can(m.channel, 'manage_messages');
  }

  /** Keeps a bot's panel at the top of its channel (`on`), in the place of that bot's kept one, or lets it go. */
  keep(channelId: string, id: string, on: boolean): void {
    this.act({ k: 'keep', channel: channelId, msg: id, on });
  }

  setName(name: string): void {
    this.send({ t: 'set_name', name });
  }

  /** `picture` is a `data:` URL, or null to remove the picture. */
  setAvatar(picture: string | null): void {
    if (this.has('avatar')) this.send({ t: 'set_avatar', data: picture?.split(',')[1] });
  }

  setIcon(picture: string | null): void {
    this.send({ t: 'set_icon', data: picture?.split(',')[1] });
  }

  /** How many sounds of our own our role may keep here. */
  get soundSlots(): number {
    const role = this.me?.role ?? 'member';
    return this.soundboard.slots[role === 'owner' ? 'admin' : role === 'regular' ? 'member' : role] ?? 0;
  }

  /** `file` is a `data:` URL of the sound. */
  addSound(name: string, color: string, role: Role, file: string): void {
    this.send({ t: 'sound_add', name, color, role, data: file.split(',')[1] ?? '' });
  }

  updateSound(id: string, name: string, color: string | undefined, role: Role): void {
    this.send({ t: 'sound_update', id, name, color, role });
  }

  deleteSound(id: string): void {
    this.send({ t: 'sound_delete', id });
  }

  setSoundSlots(slots: Soundboard['slots']): void {
    this.send({ t: 'sound_slots', ...slots });
  }

  /** Asks which of the channels we may view the bot `user` reads. */
  loadBotReads(user: string): void {
    if (this.has('bot_invite') && this.send({ t: 'bot_reads', user })) ServerConn.ask(this.botReadsAsked, user);
  }

  /**
   * Makes an invite for a bot: one use, for `expiresIn` seconds; whoever comes in by it is marked
   * a bot. Never handed out again, since it is for one program.
   */
  createBotInvite(expiresIn: number): void {
    if (!this.canManageBots || (this.botInviteAct && this.connected)) return;
    this.botInvite = null;
    this.botInviteError = null;
    this.botInviteLife = expiresIn;
    this.botInviteAct = this.act({ k: 'bot_invite', expires_in: expiresIn });
  }

  loadPresence(user: string): void {
    if (this.has('presence') && this.send({ t: 'presence_get', user })) ServerConn.ask(this.presenceAsked, user);
  }

  /** The person here did something just now. */
  active(): void {
    if (this.connected && this.has('presence')) this.send({ t: 'active' });
  }

  /**
   * State something that changes the server, signed, so that the server's
   * log of who did what can be verified. Servers from before signed actions
   * get the older unsigned frame instead. Returns the action id, or null if
   * nothing was sent.
   */
  private act(action: Action, legacy?: ClientMsg): string | null {
    if (!this.has('act')) {
      if (legacy) this.send(legacy);
      return null;
    }
    if (!this.info) return null;
    const id = ulid();
    const ts = Date.now();
    const act = JSON.stringify(action);
    const sig = sign(this.hooks.identity(), actPayload(this.info.id, id, ts, act));
    return this.send({ t: 'act', id, ts, act, sig }) ? id : null;
  }

  createChannel(name: string, kind: ChannelKind): void {
    this.act({ k: 'channel_create', name, kind }, { t: 'channel_create', name, kind });
  }

  deleteChannel(id: string): void {
    this.act({ k: 'channel_delete', id }, { t: 'channel_delete', id });
  }

  renameServer(name: string): void {
    this.act({ k: 'server_update', name }, { t: 'server_rename', name });
  }

  /**
   * A link to invite with. One that was made before with the same options and still has most
   * of its time is handed out again: every link made is a door that stays open, and a member
   * may only have so many. One that works a set number of times is always made anew, since
   * nothing here knows how often the last one was used.
   */
  createInvite(opts: { maxUses?: number; expiresIn?: number } = {}): void {
    // Asked for already and on its way (a second press on the button asks again).
    const pending = `${opts.expiresIn ?? 0}|${opts.maxUses ?? 0}`;
    if (this.invitePending === pending && this.connected) return;
    this.inviteError = null;
    const key = `${opts.expiresIn ?? 0}`;
    const life = (opts.expiresIn ?? 0) * 1000;
    const made = this.madeInvite(opts);
    if (made) {
      this.lastInvite = made;
      return;
    }
    this.lastInvite = null;
    this.invitePending = pending;
    this.inviteAsked = opts.maxUses ? null : { key, until: life ? Date.now() + life : Infinity };
    const action: Action = { k: 'invite_create' };
    const legacy: ClientMsg = { t: 'invite_create' };
    if (opts.maxUses) action.max_uses = legacy.max_uses = opts.maxUses;
    if (opts.expiresIn) action.expires_in = legacy.expires_in = opts.expiresIn;
    this.inviteAct = this.act(action, legacy);
    if (!this.inviteAct && this.has('act')) this.invitePending = null;
  }

  /** The link `createInvite` would hand out again for these options, if there is one. Asks for nothing. */
  madeInvite(opts: { maxUses?: number; expiresIn?: number } = {}): string | null {
    const made = opts.maxUses ? undefined : this.invitesMade.get(`${opts.expiresIn ?? 0}`);
    const life = (opts.expiresIn ?? 0) * 1000;
    return made && (life === 0 || made.until - Date.now() > life / 2) ? made.code : null;
  }

  setRole(user: string, role: Role): void {
    this.act({ k: 'role', user, role }, { t: 'set_role', user, role });
  }

  /** Whether the actor really signed this entry; null if it carries no signature. */
  private verifyAudit(serverId: string, e: AuditEntry): boolean | null {
    if (e.sig !== null) return signedBy(e.actor, signedText.act(serverId, e.id, e.ts, e.act), e.sig);
    // A deletion by a moderator is logged with what they signed: the deletion.
    try {
      const a = JSON.parse(e.act) as { k?: string; channel?: string; id?: string; ts?: number; sig?: string };
      if (a.k === 'message_delete' && a.channel && a.id && typeof a.ts === 'number' && a.sig) {
        return signedBy(e.actor, signedText.delete(serverId, a.channel, a.id, a.ts), a.sig);
      }
    } catch {
      /* not JSON: unsigned */
    }
    return null;
  }

  deleteMessage(m: UiMessage): void {
    if (!this.info) return;
    const ts = Date.now();
    const sig = sign(this.hooks.identity(), deletePayload(this.info.id, m.channel, m.id, ts));
    this.send({ t: 'delete', channel: m.channel, id: m.id, ts, sig });
  }

  /** `until: null` ends a timeout. */
  timeout(user: string, until: number | null, reason?: string): void {
    this.act({ k: 'timeout', user, until, ...(reason ? { reason } : {}) });
  }

  kick(user: string, reason?: string): void {
    this.act({ k: 'kick', user, ...(reason ? { reason } : {}) });
  }

  ban(user: string, opts: { until?: number; reason?: string; purge?: number; blockAddr?: boolean }): void {
    const action: Action = { k: 'ban', user };
    if (opts.until) action.until = opts.until;
    if (opts.reason) action.reason = opts.reason;
    if (opts.purge) action.purge = opts.purge;
    if (opts.blockAddr) action.block_addr = true;
    this.act(action);
    this.send({ t: 'bans_get' });
  }

  unban(user: string): void {
    this.act({ k: 'unban', user });
    this.send({ t: 'bans_get' });
  }

  voiceMute(user: string, on: boolean): void {
    this.act({ k: 'voice_mute', user, on });
  }

  /** States that a member is a program, or no longer one (owner and admins). */
  setBot(user: string, on: boolean): void {
    this.act({ k: 'bot', user, on });
  }

  voiceKick(user: string): void {
    this.act({ k: 'voice_kick', user });
  }

  revokeInvite(code: string): void {
    this.act({ k: 'invite_revoke', code });
    this.send({ t: 'invite_list' });
  }

  setMemberInvites(on: boolean): void {
    this.act({ k: 'server_update', invites_by: on ? 'member' : 'mod' });
  }

  /** Whether we may switch tables on and off here. */
  get canSwitchTables(): boolean {
    return this.canManage && this.has('table_switch');
  }

  /** Tables on or off; the server says what it can do now to everyone. */
  setTables(on: boolean): void {
    this.act({ k: 'tables', on });
  }

  loadInvites(): void {
    this.send({ t: 'invite_list' });
  }

  loadBans(): void {
    this.send({ t: 'bans_get' });
  }

  /** The newest page of the audit log, or with `older` the next one. */
  loadAudit(older = false): void {
    // Servers from before `next` go on after the last entry.
    const from = this.auditNext ?? this.audit.entries.at(-1)?.seq ?? null;
    this.auditBefore = older ? from : null;
    const msg: ClientMsg = { t: 'audit_get' };
    if (this.auditBefore !== null) msg.before = this.auditBefore;
    if (this.send(msg)) this.auditPending = true;
  }

  loadMemberInfo(user: string): void {
    if (this.send({ t: 'member_info', user })) ServerConn.ask(this.infoAsked, user);
  }

  /** Remembers what was asked, at most a few dozen things at a time. */
  private static ask(asked: Set<string>, what: string): void {
    if (asked.size >= 64) asked.delete(asked.values().next().value!);
    asked.add(what);
  }

  /** Show the conversation with a member, starting it if there is none. */
  openDm(user: string): void {
    const existing = this.channels.find((c) => c.kind === 'dm' && c.peer === user);
    if (existing) {
      this.select(existing.id);
      return;
    }
    this.pendingDm = user;
    this.send({ t: 'dm_open', user });
  }

  /**
   * Presses of ours waiting for their bot, by message (feature `press`; bots-proposal §13): one at
   * a time for a panel. Each ends with the bot's edit of that message or a new message of the bot
   * in that channel, with a refusal, at once when nobody took it, or after `PRESS_WAIT_MS`.
   */
  pressing = $state<Record<string, Pressing>>({});
  /** How a press of ours ended without an answer, by message, until the bot says something there. */
  pressEnded = $state<Record<string, PressEnd>>({});
  private pressTimers = new Map<string, ReturnType<typeof setTimeout>>();

  /**
   * Presses `button` (a button's id, or the id of an option chosen) of the panel of the bot's
   * message `msg`. Whether it is pressable at all is the caller's: a panel drawn from a signed
   * message of a member marked a bot now. False when nothing was sent.
   */
  press(channel: string, msg: string, button: string): boolean {
    if (!this.info || !this.has('press') || this.pressing[msg]) return false;
    if (Object.keys(this.pressing).length >= MAX_PRESSING) return false;
    const item = this.logs[channel]?.items.find((x) => x.id === msg);
    if (!item || item.author === this.me?.id) return false;
    const id = ulid();
    const ts = Date.now();
    const sig = sign(this.hooks.identity(), pressPayload(this.info.id, channel, msg, button, id, ts));
    if (!this.send({ t: 'press', channel, msg, button, id, ts, sig })) return false;
    delete this.pressEnded[msg];
    this.pressing[msg] = { id, channel, button, bot: item.author };
    this.pressTimers.set(
      msg,
      setTimeout(() => this.endPress(msg, 'silent'), PRESS_WAIT_MS),
    );
    return true;
  }

  /** The press waiting on `msg` is over: answered (`why` absent), or not. */
  private endPress(msg: string, why?: PressEnd['why']): void {
    const p = this.pressing[msg];
    if (!p) return;
    clearTimeout(this.pressTimers.get(msg));
    this.pressTimers.delete(msg);
    delete this.pressEnded[msg];
    delete this.pressing[msg];
    if (!why) return;
    const ended = Object.keys(this.pressEnded);
    if (ended.length >= MAX_PRESS_ENDED) delete this.pressEnded[ended[0]];
    this.pressEnded[msg] = { bot: p.bot, why };
  }

  /** The message `id` that a press of ours waits on, by the press's id. */
  private pressedMessage(pressId: string): string | undefined {
    return Object.keys(this.pressing).find((msg) => this.pressing[msg].id === pressId);
  }

  /** The bot said something in `channel`: a new message, or an edit of `msg`. */
  private botSaid(channel: string, author: string | null, msg: string | null): void {
    for (const [at, p] of Object.entries(this.pressing)) {
      if (p.channel === channel && (at === msg || p.bot === author)) this.endPress(at);
    }
    if (msg && this.pressEnded[msg]) delete this.pressEnded[msg];
  }

  /** Pokes that reached us and are not dismissed yet, newest last. */
  pokes = $state<Poke[]>([]);
  private pokesSeen = new Set<string>();
  /** Pokes on their way, by id: whom they are for. */
  private pokesSent = new Map<string, string>();

  /** Asks `user` for their attention, with a line that may be empty. */
  poke(user: string, text: string): void {
    if (!this.info || !this.has('poke')) return;
    const line = [...text.trim()].slice(0, MAX_POKE_LEN).join('');
    // What the server would refuse is said here, in the reader's language.
    if (!POKE_TEXT_OK.test(line)) {
      this.notice = t('people.poke.badText');
      return;
    }
    const id = ulid();
    const ts = Date.now();
    const sig = sign(this.hooks.identity(), pokePayload(this.info.id, user, id, ts, line));
    if (!this.send({ t: 'poke', to: user, id, ts, text: line, sig })) return;
    // Answered with `poked` or an error; a connection that drops takes the rest along.
    if (this.pokesSent.size >= 16) this.pokesSent.delete(this.pokesSent.keys().next().value!);
    this.pokesSent.set(id, user);
  }

  dismissPoke(id: string): void {
    this.pokes = this.pokes.filter((p) => p.id !== id);
  }

  private onPoke(msg: Extract<ServerMsg, { t: 'poke' }>): void {
    const me = this.me?.id;
    const serverId = this.info?.id;
    if (!me || !serverId) return;
    if (typeof msg.text !== 'string' || [...msg.text].length > MAX_POKE_LEN || !POKE_TEXT_OK.test(msg.text)) return;
    // Signed by whoever it says, for us: the server cannot make one up or pass one on to someone else.
    if (!signedBy(msg.from, signedText.poke(serverId, me, msg.id, msg.ts, msg.text), msg.sig)) return;
    if (this.blocked.includes(msg.from) || this.pokesSeen.has(msg.id)) return;
    if (this.pokesSeen.size >= MAX_POKES_SEEN) this.pokesSeen.clear();
    this.pokesSeen.add(msg.id);
    const poke: Poke = { id: msg.id, from: msg.from, text: msg.text, at: Date.now() };
    this.pokes = [...this.pokes, poke].slice(-MAX_POKES_SHOWN);
    this.hooks.onPoke(this, poke);
  }

  /**
   * Put a conversation away, or take it out of the archive again. The server answers with `dm`.
   * It is put away up to the newest message we have: one that is on its way to us is newer, and
   * brings the conversation straight back.
   */
  setArchived(channelId: string, on: boolean): void {
    const seq = this.channel(channelId)?.last_seq;
    this.send(on && seq !== undefined ? { t: 'dm_archive', channel: channelId, on, seq } : { t: 'dm_archive', channel: channelId, on });
  }

  block(user: string, on: boolean): void {
    this.send({ t: 'block', user, on });
  }

  setDmOpen(open: boolean): void {
    this.send({ t: 'dm_policy', allow: open ? 'everyone' : 'nobody' });
  }

  updateChannel(id: string, change: { name?: string; topic?: string; position?: number }): void {
    this.act({ k: 'channel_update', id, ...change });
  }

  /** Swap a channel with its neighbour of the same kind. */
  moveChannel(id: string, by: -1 | 1): void {
    const ch = this.channel(id);
    const same = this.channels.filter((c) => c.kind === ch?.kind);
    const other = same[same.findIndex((c) => c.id === id) + by];
    if (!ch || !other) return;
    this.act({ k: 'channel_update', id, position: by < 0 ? other.position : other.position + 1 });
  }

  loadAcl(channel: string): void {
    if (this.send({ t: 'acl_get', channel })) ServerConn.ask(this.aclAsked, channel);
  }

  /** `subjects: null` goes back to the default. */
  setAcl(channel: string, perm: Perm, subjects: string[] | null): void {
    this.act({ k: 'acl_set', channel, perm, subjects });
    this.loadAcl(channel);
  }

  createGroup(name: string, color?: string): void {
    this.act({ k: 'group_create', name, ...(color ? { color } : {}) });
  }

  deleteGroup(id: string): void {
    this.act({ k: 'group_delete', id });
  }

  setGroupMember(group: string, user: string, on: boolean): void {
    this.act({ k: 'group_member', group, user, on });
  }

  /** What an entry of an access list means, for people. */
  subjectName(subject: string): string {
    const [kind, id] = [subject.slice(0, 1), subject.slice(2)];
    if (kind === 'u') return this.memberName(id);
    if (kind === 'g') return this.groups.find((g) => g.id === id)?.name ?? t('core.acl.deletedGroup');
    return (
      {
        member: t('core.acl.everyone'),
        mod: t('core.acl.modsUp'),
        admin: t('core.acl.admins'),
        owner: t('core.acl.owner'),
      } as Record<string, string>
    )[id] ?? subject;
  }

  /** Whether this server lets a member give up their membership. */
  get canLeave(): boolean {
    return this.connected && this.has('act') && this.me?.role !== 'owner';
  }

  /** Give up membership here. `onLeft` fires once the server confirms. */
  leave(): void {
    this.leaveId = this.act({ k: 'leave' });
  }

  inviteLink(code: string): string {
    return `${this.base}/#invite=${encodeURIComponent(code)}`;
  }
}
