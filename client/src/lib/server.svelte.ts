import { untrack } from 'svelte';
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
  dmKeyPayload,
  type Channel,
  type ChannelKind,
  type ClientMsg,
  type Dm,
  type DmKey,
  type Ephemeral,
  type FileEntry,
  type Group,
  type Member,
  type MemberName,
  type Message,
  type MetaFile,
  type Role,
  type CameraSlots,
  type ScreenSlots,
  type ServerInfo,
  type ServerMsg,
  type OwnDevice,
  type SignedAct,
  type Storage,
  type VoiceState,
  deviceDelPayload,
  devicePayload,
} from './protocol';
import { compareAt, isEncrypted, mayLeave, readOuter, type At } from './mls/exit';
import { Encrypted, type Opened as Unsealed, type Shut, type What } from './mls/encrypted.svelte';
import { dropShelf } from './mls/shelf';
import { shutText } from './mls/words';
import type { Held, Why } from './mls/desk';
import { commandsIn } from './commands';
import {
  Conversation,
  DM_ENC,
  MAX_SEALED_LEN,
  Pins,
  answersOnly,
  blank,
  dmChannelId,
  fromBase64,
  isSealed,
  joinMeta,
  object,
  outerFiles,
  readOuterFiles,
  sealedFileLen,
  splitMeta,
  toBase64,
  type Purpose,
  type Seal,
  type SealedFile,
} from './dm';
import { CHECKED_MAX, SLOWED, THUMB_MAX, bodyUpTo, ephFiles, filedAs, filesLabel, heldType, mediaType, parseMetaFiles, parseTtl, pictureType, safeFileName, sentType, sha256Hex, stripMetadata, thumbnail } from './files';
import { NO_CASES, applyCases, mendMember, readCases, readCasesGroup, readGain, readItem, readTakes } from './cases';
import { CHANNEL_ID, MSG_ID, USER_ID, readFrame } from './frames';
import { snippet } from './inbox';
import type { Layer, Picture } from './layers';
import { plainText } from './markup';
import { forgetJson, formatBytes, loadJson, randomHex, refusedHere, saveJson, shortId, ulid } from './util';
import { CONNECT_TIMEOUT_MS, RETRY_LIMIT, RETRY_MOST_MS, nextRetry, slowRetry } from './retry';
import { t, tn } from './i18n.svelte';

/**
 * What came of a message, opened: `content` and `meta` are what was inside, and `wire` is what came
 * and what its author signed. Without `seal` it came in the clear.
 */
interface Opened {
  content: string;
  meta?: string;
  seal?: Seal;
  wire?: { content: string; meta?: string };
  /** In an encrypted channel: why it is shut, and the epoch it was written in. */
  why?: Shut;
  written?: At;
}

/** A message as it is to be read. */
export type Heard = Message & Opened;

export interface UiMessage extends Heard {
  /** Sent optimistically, not yet confirmed by the server. */
  pending?: boolean;
  /** Of a pending one: the channel has no key yet that it could be sealed with. */
  waits?: boolean;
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

/** Whether a message of ours is on its way or did not get through: the server is not known to have it. */
const waits = (m: UiMessage): boolean => !!m.pending || !!m.failed;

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
  /** When the server deletes it by itself (unix ms), if its author said how long it is kept. */
  ends?: number;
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
  /** How it came, or went; in the clear without. */
  seal?: Seal;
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

/** The files an ephemeral message's `meta` lists; null when it is not one that lists files. */
const parseEphFiles = (meta: string | undefined): MetaFile[] | null => (meta === undefined ? [] : ephFiles(object(meta)));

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
  if (fields.ttl && fields.files?.length) out.ttl = fields.ttl;
  if (fields.cmds?.length) out.cmds = fields.cmds;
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
      ttl: parseTtl(m.ttl),
      cmds: commandsIn(meta),
    };
  } catch {
    return {};
  }
}

/**
 * What is shown of a message someone replied to; null if it is gone, `unsigned` if what the
 * server sent for it is not what its author signed.
 */
export type Preview = { author: string; content: string; meta?: string; seal?: Seal; why?: Shut } | 'unsigned' | null;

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

const emptyLog = (): ChannelLog => ({ items: [], more: false, moreAfter: false, loaded: false, loading: false });

export type ConnStatus = 'connecting' | 'ready' | 'offline' | 'needs_invite' | 'error';

const REFUSED_IN_VOICE = { voice_join: 'join', screen_start: 'share', screen_title: 'title', camera_start: 'camera' } as const;

export interface ConnHooks {
  identity(): Identity;
  isViewing(conn: ServerConn, channelId: string): boolean;
  onReady(conn: ServerConn): void;
  /** We were a guest here and are a member now, on a connection that stayed. */
  onAdmitted(conn: ServerConn): void;
  /**
   * The connection broke, or it gave up. It tries again by itself unless its `status` is
   * `error` or `needs_invite` by now: then nothing more comes of it until the user acts.
   */
  onDisconnected(conn: ServerConn): void;
  onInfo(conn: ServerConn): void;
  /** An ephemeral message arrived in a channel we are not looking at. */
  onEphemeral(conn: ServerConn, e: Ephemeral): void;
  /** A message arrived that we are not looking at. `ping`: it mentions us. */
  onUnseen(conn: ServerConn, m: Heard, ping: boolean): void;
  /** We left the server: it is to be forgotten, not reconnected to. */
  onLeft(conn: ServerConn): void;
  /** `call`: what we called the join this is about, where the server says it back. */
  onVoiceAnswer(conn: ServerConn, sdp: string, call?: string): void;
  onVoiceOffer(conn: ServerConn, sdp: string, screen: ScreenSlots | undefined, camera: CameraSlots | undefined, call?: string): void;
  onScreenCodecs(conn: ServerConn, accepts: string[]): void;
  onCameraCodecs(conn: ServerConn, accepts: string[]): void;
  onCameraStill(conn: ServerConn, user: string, data: string): void;
  onLayersWanted(conn: ServerConn, kind: Picture, layers: Layer[]): void;
  onLayerShown(conn: ServerConn, kind: Picture, user: string, layer: Layer, layers: Layer[]): void;
  /** Of a hundred packets the server sent us in the last second, how many were lost. */
  onLine(conn: ServerConn, lost: number): void;
  onVoiceClosed(conn: ServerConn, reason: string, call?: string): void;
  /** The server would not let us into voice (`join`), share a screen or turn the camera on. */
  onVoiceRefused(conn: ServerConn, what: 'join' | 'share' | 'title' | 'camera', message: string, call?: string): void;
  /** It would not let us watch the camera of `user`. */
  onWatchRefused(conn: ServerConn, user: string, message: string): boolean;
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
const KEPT = { members: MAX_MEMBERS, formerNames: MAX_FORMER, formerBots: MAX_FORMER, voice: MAX_MEMBERS, presence: MAX_MEMBERS, memberInfo: MAX_MEMBERS } as const;
type Kept = keyof typeof KEPT;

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
/** Messages of ours that may wait to be confirmed or sent again, over all channels, as on the phone. */
export const UNSENT_MAX = 100;
/** Names of former members held at once (fix-10: R16-6). */
const FORMER_MAX = 10000;
/** Members a server may list (`ready` and `member` frames alike). */
const MEMBERS_MAX = 100_000;
/** A connection that stays ready this long counts as one that worked: the next failure waits from the start (R16-7). */
export const READY_STABLE_MS = 30_000;
/** Keys of conversations held at once; made again when they are needed again. */
const TALKS_MAX = 64;
/** Unread messages of an encrypted channel that are looked through for mentions, and of all of them together: the server cannot count them. */
const COUNT_MOST = 200;
const COUNT_ALL = 2000;
/** Of an ephemeral message of ours: it came too late for its key. */
const STALE = 'stale';
/** How long what came as new waits for the change of keys it was written under. */
const LATER_MS = 10_000;
/** How long what we wrote waits for a key to be sealed with. */
const KEY_WAIT_MS = 2 * 60 * 1000;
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
   * `error` with the code `unreachable`: from then on it is tried every few minutes only.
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
  /** Which of them were bots. */
  formerBots = $state<Record<string, true>>({});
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
  /** What the call was called that we were in as the server last told us everything (feature `call`). */
  heldCall: string | null = null;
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
  /** An edit the server refused: the message and the text, for the composer to take back. */
  editRefused = $state<{ channel: string; id: string; content: string } | null>(null);
  private edits = new Map<string, string>();
  /** Edits sent on a connection that ended before it answered: given back with the message, if they were not made. */
  private lostEdits: { channel: string; id: string; content: string }[] = [];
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
  /** Replied-to messages that are not in the loaded part of a channel. */
  previews = $state<Record<string, Preview>>({});
  /** Message the view should scroll to and mark, after a jump. */
  highlight = $state<string | null>(null);
  /** The browser's view of each channel's files, as last asked; empty while the browser is closed. */
  fileEntries = $state.raw<Record<string, FileEntry[]>>({});
  /** The list of all channels, under `''`, holds only the newest of them. */
  filesMore = $state(false);
  private allFilesSoon: ReturnType<typeof setTimeout> | null = null;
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
  /** What the items asked to be fused last were made into, and why the server refused to, by its code; null until it has said. */
  fused = $state<CaseItem | null>(null);
  fuseRefused = $state<string | null>(null);
  /** The cases that came last, and where from, with a number that goes up each time so that the same news twice is seen twice. */
  caseGain = $state<{ n: number; by: 'time' | 'gift'; serial: number } | null>(null);

  /** The encrypted channels here (feature `mls`). */
  readonly enc = new Encrypted();
  /** One's own devices, as the server lists them. */
  devices = $state.raw<OwnDevice[]>([]);
  /** The server does not take this device: one has as many as there can be, or removed it from another one. */
  deviceOut = $state<'full' | 'removed' | null>(null);
  /** Encrypted channels in which more is unread than was looked through for mentions. */
  mentionsMore = $state<Record<string, true>>({});

  invite: string | undefined;
  claim: string | undefined;

  private hooks: ConnHooks;
  /** Whom nothing is written to in the clear any more on this server, kept in this browser. */
  private pins = new Pins();
  /** The server they are of. */
  private pinsOf = '';
  /** Goes up when someone was added by what they wrote: what is shown of it follows. */
  private pinned = $state(0);
  /**
   * The other person of each conversation there was on this page, by its id. What the server calls a
   * channel afterwards does not take that back, nor does a lost connection: what is written there is
   * for them.
   */
  private peers = new Map<string, string>();
  /** The server and the identity they are of. */
  private peersOf = '';
  /** The time to state again under that we can open what is sealed, if the first statement is refused. */
  private stateAgain: number | null = null;
  /** What seals and opens, by the other person; null for one there is no key with. */
  private talks = new Map<string, Conversation | null>();
  /** Statements looked at, by person: the signature, and whether it holds. */
  private stated = new Map<string, { sig: string; holds: boolean }>();
  /** Sealed files of ephemeral messages on their way in: what opens them, and what they arrive as. */
  private ephSealed = new Map<string, { talk: Conversation; files: SealedFile[] }>();
  /** How many entries each list in `KEPT` has: counting 200 000 keys on every frame would cost more than the frame. */
  private held: Record<Kept, number> = { members: 0, formerNames: 0, formerBots: 0, voice: 0, presence: 0, memberInfo: 0 };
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
  /** When the last attempt began (`lookAgain`). */
  private triedAt = 0;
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
  private previewChecks: (Heard)[] = [];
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
    globalThis.addEventListener?.('storage', this.onStorage);
    this.enc.onSend = (frame) => {
      // A copy of it speaks for this device now. Two would take each other's place without end.
      if (this.copied) return;
      // Another window led until now: the one that does now is to know it too.
      if (frame.t === 'mls_hello' && this.deviceOut) this.out(this.deviceOut);
      // The server tells our other devices of this one, and not this one.
      if (frame.t === 'mls_hello') this.greeted += 1;
      if (this.send(frame as ClientMsg) && frame.t === 'mls_device' && this.me && !this.devices.some((d) => d.key === frame.key)) {
        this.devices = [...this.devices, { user: this.me.id, key: String(frame.key), kind: String(frame.kind), ts: Number(frame.ts), sig: String(frame.sig) }];
      }
    };
    this.enc.onRenewed = () => this.anew();
    this.enc.onOut = (why, names) => this.onOut(why, names);
    this.enc.onHeld = (channel, held, before) => this.onHeld(channel, held, before);
    this.enc.onNoDevice = (_channel, users) => (this.notice = users.map((u) => t('encrypted.noDevice', { name: this.memberName(u) })).join(' '));
  }

  /** Another window remembered someone: what is shown here follows. */
  private onStorage = (e: StorageEvent): void => {
    if (e.key === null || e.key.startsWith('schatter.sealed')) this.pinned += 1;
  };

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
    return this.channels.filter((c) => c.kind !== 'dm' && !isEncrypted(c.id) && this.hasChat(c) && this.can(c.id, 'manage_messages'));
  }

  /** Whether the browser can list the files of every channel at once: for admins, where the server does. */
  get allFiles(): boolean {
    return this.has('files') && this.has('files_all') && this.canManage;
  }

  /** Whether we may rename, move or delete a file of this uploader: the rule for deleting messages. */
  canActOnFile(uploader: string): boolean {
    if (uploader === this.me?.id) return true;
    const mine = rankOf(this.me?.role ?? 'member');
    // A former member counts as lowest.
    const theirs = rankOf(this.members[uploader]?.role ?? 'member');
    return theirs < mine || (mine < rankOf('mod') && theirs === mine);
  }

  get canModerate(): boolean {
    return !!this.me && rankOf(this.me.role) >= rankOf('mod') && this.has('mod');
  }

  get canInvite(): boolean {
    if (!this.me) return false;
    if (!this.has('mod')) return this.canManage;
    if (this.isGuest) return false;
    return rankOf(this.me.role) >= rankOf('mod') || (!!this.info?.member_invites && !this.timedOutUntil);
  }

  /** Whether guest mode is on: whoever only joined is a guest, until a moderator makes them a member. */
  get guestMode(): boolean {
    return this.has('guests') && this.info?.guests === true;
  }

  /** Whether we are a guest here: we see what is open to guests, since we joined, and may do less. */
  get isGuest(): boolean {
    return this.guestMode && this.me?.role === 'member';
  }

  /** Whether we may switch guest mode on and off here: the owner. */
  get canSwitchGuests(): boolean {
    return this.me?.role === 'owner' && this.has('guests');
  }

  /** Whether we may write to `user` alone or poke them: a guest only whom they have a conversation with. */
  canReach(user: string): boolean {
    return !this.isGuest || this.channels.some((c) => c.kind === 'dm' && c.peer === user);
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
    return this.can(m.channel, 'manage_messages') && (theirs < mine || (mine < rankOf('mod') && theirs === mine));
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

  memberName(id: string): string {
    return this.members[id]?.name ?? this.formerNames[id] ?? `${id.slice(0, 8)}…`;
  }

  /** Whether this is a program and not a person, as an admin of this server said. */
  isBot(id: string): boolean {
    return (this.members[id] ?? { bot: this.formerBots[id] }).bot === true;
  }

  /** Whether the commands in this message are offered as buttons: a bot's, who is still one here, signed and stored. */
  offers(m: UiMessage): boolean {
    return m.verified === true && !m.pending && !m.failed && this.members[m.author]?.bot === true;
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

  /**
   * Whoever comes back to the window sees soon whether a server that was given up on is there
   * again: one attempt at once, unless the last one was only just made.
   */
  lookAgain(): void {
    if (this.status !== 'error' || !this.timer || Date.now() - this.triedAt < RETRY_MOST_MS) return;
    this.connect();
  }

  connect(): void {
    if (this.disposed) return;
    this.clearTimer();
    this.enc.stop();
    this.triedAt = Date.now();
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
    globalThis.removeEventListener?.('storage', this.onStorage);
    clearInterval(this.caseClock);
    this.enc.stop();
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
    this.enc.stop();
    this.encChain.clear();
    for (const w of [...this.encWaits.values()]) w.done();
    this.failPending(t('core.conn.lostMessage'));
    for (const [id, content] of this.edits) {
      const channel = this.channelOf(id);
      if (channel) this.lostEdits.push({ channel, id, content });
    }
    this.edits.clear();
    this.ephBrokeOff();
    if (wasReady) this.hooks.onDisconnected(this);
    if (this.disposed || this.status === 'needs_invite' || this.status === 'error') return;
    // A connection that stayed in counts from the start again: `onReady` set `failures` to 0 after a while.
    this.failures = Math.min(this.failures + 1, RETRY_LIMIT);
    const delay = nextRetry(this.failures);
    if (delay === null) {
      // Not back soon: said so, and a call in it ends. It is still tried now and then, and at
      // once when the person asks, the window is looked at or the network is back.
      this.fatal('unreachable', t('core.conn.unreachable', { name: this.name }));
      this.timer = setTimeout(() => this.connect(), slowRetry());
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
    this.enc.stop();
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
    // The last look at whatever goes out, by whoever made it: words in the clear do not go into a
    // conversation that is sealed, nor into one of which nobody knows whose it is.
    // Not `isSealed`: that says what is not to be shown, and takes more for sealed than is.
    // An encrypted channel has a look of its own, in `sendRaw`.
    if ((msg.t === 'send' || msg.t === 'edit' || msg.t === 'eph') && !isEncrypted(msg.channel)) {
      const sealed = msg.t === 'eph' ? readOuterFiles(msg.meta) : joinMeta(msg.meta, '');
      if (!sealed && this.seals(msg.channel)) throw new Error(t('chat.sealed.doubt'));
    }
    return this.sendRaw(msg);
  }

  private sendRaw(msg: ClientMsg): boolean {
    const ws = this.ws;
    if (!ws || ws.readyState !== WebSocket.OPEN) return false;
    // Last of all, over every frame and whoever made it: into an encrypted channel goes only what is
    // sealed or says nothing (mls/exit.ts). By its id alone, so nothing a server says makes a way round.
    if (!mayLeave(msg)) throw new Error(t('encrypted.stopped'));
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

  /** Keeps the name of someone who is not a member, and whether they are a bot. */
  private former(m: MemberName): void {
    this.put('formerNames', m.id, m.name);
    if (m.bot) this.put('formerBots', m.id, true);
    else this.drop('formerBots', m.id);
  }

  /** Whether one more channel, or one more conversation, is taken. */
  private roomFor(kind: 'dm' | 'channel'): boolean {
    let n = 0;
    for (const c of this.channels) if ((c.kind === 'dm') === (kind === 'dm')) n += 1;
    return n < (kind === 'dm' ? MAX_DMS : MAX_CHANNELS);
  }

  /** Whether a message is of a size a server takes from its author; see `messageFits`. */
  private fits(m: { content?: unknown; meta?: unknown } | null | undefined): boolean {
    if (!m) return false;
    // What is in an encrypted channel was held to this before it was opened (`openFrame`).
    if ((m as Partial<Opened>).wire) return true;
    // Of a sealed one the length is that of its seal; `open` holds it to its form.
    const sealed = typeof m.meta === 'string' && isSealed(m.meta) && typeof m.content === 'string';
    return messageFits(this.info, sealed && (m.content as string).length <= MAX_SEALED_LEN ? '' : m.content, m.meta);
  }

  // ------------------------------------------------------ sealed conversations (dm.ts)

  /** What seals and opens between us and `peer`. */
  private talkWith(peer: string): Conversation | null {
    let talk = this.talks.get(peer);
    if (talk === undefined && this.info && this.me) {
      if (this.talks.size >= TALKS_MAX) this.talks.clear();
      talk = Conversation.of(this.hooks.identity().secret, this.me.id, this.info.id, peer);
      this.talks.set(peer, talk);
    }
    return talk ?? null;
  }

  /** Whether `key` is `user`'s statement that they can open sealed messages; one is looked at once. */
  private canOpen(user: string, key: DmKey | undefined): boolean {
    if (!key || !this.info) return false;
    const known = this.stated.get(user);
    if (known?.sig === key.sig) return known.holds;
    const holds = verify(user, dmKeyPayload(this.info.id, key.enc, key.ts), key.sig);
    if (this.stated.size >= MAX_FORMER) this.stated.clear();
    this.stated.set(user, { sig: key.sig, holds });
    return holds;
  }

  /**
   * Notes that `channel` is the conversation with `peer`, for as long as this page is open. Says
   * whether it is, and is known now: where it is not, it is not to be shown either.
   */
  private meet(channel: string, peer: string): boolean {
    if (this.peers.has(channel)) return true;
    if (!this.note(channel, peer)) return false;
    // Called a channel before anyone could know: it is one no more.
    const at = this.channels.findIndex((c) => c.id === channel && c.kind !== 'dm');
    if (at >= 0) this.channels[at] = dmChannel({ channel, peer, last_seq: this.channels[at].last_seq, read_seq: this.channels[at].read_seq ?? 0 });
    return true;
  }

  /** The same for one in a `ready`, whose channels are looked at after it. */
  private note(channel: string, peer: string): boolean {
    if (this.peers.has(channel)) return true;
    if (!this.info || !this.me || peer === this.me.id || dmChannelId(this.info.id, this.me.id, peer) !== channel) return false;
    if (this.peers.size >= 2 * MAX_DMS) return false;
    this.peers.set(channel, peer);
    return true;
  }

  /**
   * The other person of the conversation `channel`; null for a channel. **Throws where that is in
   * doubt**: what is remembered as a conversation is one, though nobody has said with whom, and
   * nothing may take it for a channel. All that goes out, all that is shown of it and all that comes
   * as a channel asks here.
   */
  private peerOf(channel: string): string | null {
    // What goes there is sealed elsewhere (`goOut`); this way would be one in the clear.
    if (isEncrypted(channel)) throw new Error(t('encrypted.stopped'));
    const peer = this.peers.get(channel);
    if (peer !== undefined) return peer;
    if (this.pins.hasTalk(channel) || this.channel(channel)?.kind === 'dm') throw new Error(t('chat.sealed.doubt'));
    return null;
  }

  /** Whether what a server calls a channel is one, as of the last `pins.look`. A conversation comes as that and in no other way. */
  private isRoom(channel: string): boolean {
    return !this.peers.has(channel) && !this.pins.hasTalk(channel);
  }

  /**
   * Whether what is written to `peer`, in the conversation `channel`, goes out sealed: from the first
   * time they were seen to be able to open it, always, whatever the server says of them or of itself
   * later. As of the last `pins.look`.
   */
  private sealsTo(channel: string, peer: string): boolean {
    const known = this.pins.has(peer) || this.pins.hasTalk(channel);
    if (!known && (!this.canOpen(peer, this.members[peer]?.dm_key) || !this.talkWith(peer))) return false;
    this.pins.add([[peer, channel]]);
    return true;
  }

  /**
   * Whether `channel` is a conversation what is written in goes out of sealed. By the same answer as
   * what goes out: where that would be an error nothing goes out in the clear either.
   */
  seals(channel: string): boolean {
    if (isEncrypted(channel)) return true;
    void this.pinned;
    try {
      this.pins.look();
      const peer = this.peerOf(channel);
      return peer !== null && this.sealsTo(channel, peer);
    } catch {
      return true;
    }
  }

  /**
   * What what goes into `channel` is to be sealed with; null for a channel, and for someone who is
   * not known to be able to open it. Throws where it is to be sealed and cannot be: nothing goes out.
   */
  private talkOut(channel: string): Conversation | null {
    const before = this.pins.changes;
    this.pins.look();
    try {
      const peer = this.peerOf(channel);
      if (peer === null || !this.sealsTo(channel, peer)) return null;
      const talk = this.talkWith(peer);
      if (!talk) throw new Error(t('chat.message.notSent'));
      return talk;
    } finally {
      // Another window knew: the head of the conversation says so too.
      if (this.pins.changes !== before) this.pinned += 1;
    }
  }

  /** The other person of the conversation `channel`, where a message by `author` can be in it. */
  private peerIn(channel: string, author: string): string | null {
    const me = this.me?.id;
    if (!me) return null;
    if (author !== me) this.meet(channel, author);
    const peer = this.peers.get(channel);
    return peer !== undefined && (author === me || author === peer) ? peer : null;
  }

  /**
   * What came as a message or an edit, as it is to be read: opened where it was sealed, and with no
   * text where it does not open, since what came instead is not for anyone to read.
   */
  private opened(what: Purpose, m: { channel: string; author: string; id: string; content: string; meta?: string; edit?: { ts: number; sig: string } }): Opened {
    const { content, meta } = m;
    if (isEncrypted(m.channel)) {
      // Opened before it came here; an edit for the author it was opened for.
      const inside = m.edit && this.encEdits.get(m.edit);
      return inside && inside.author === m.author ? inside.opened : { content: '', seal: 'shut', why: 'damaged', wire: { content, meta } };
    }
    if (!isSealed(meta)) return { content, meta, seal: undefined, wire: undefined };
    const wire = { content, meta };
    const peer = this.peerIn(m.channel, m.author);
    const inside = peer === null ? null : (this.talkWith(peer)?.open(what, m.author, m.id, content) ?? null);
    const whole = inside && !blank(inside.text) ? joinMeta(meta, inside.meta) : null;
    if (!inside || !whole) return { content: '', meta: answersOnly(meta), seal: 'shut', wire };
    return { content: inside.text, meta: whole.meta, seal: 'open', wire };
  }

  private open<T extends Message>(m: T): T & Opened {
    // What is open already stays so.
    if ((m as Partial<UiMessage>).wire) return m;
    return { ...m, ...this.opened(m.edit ? 'edit' : 'msg', m) };
  }

  /** What one of us two signed and sealed is as good as a statement. */
  private sealSeen(channel: string, author: string): void {
    const peer = this.peerIn(channel, author);
    if (peer === null) return;
    const before = this.pins.changes;
    this.pins.add([[peer, channel]]);
    if (this.pins.changes !== before) this.pinned += 1;
  }

  /**
   * What goes out instead of a text and its `meta`: sealed in a conversation whose other person can
   * open it, else null. Throws where it is to be sealed and cannot be: it does not go out then.
   */
  private sealed(what: Purpose, channelId: string, id: string, text: string, meta: string | undefined): { content: string; meta: string } | null {
    const talk = this.talkOut(channelId);
    if (!talk || !this.me) return null;
    const split = splitMeta(meta);
    const content = split && talk.seal(what, this.me.id, id, split.inner, text);
    if (!content) throw new Error(t('chat.message.notSent'));
    return { content, meta: split.outer };
  }

  // --------------------------------------------------- encrypted channels (mls/, feature `mls`)

  /**
   * What came for an encrypted channel and is not dealt with yet, by channel: it is opened on
   * another thread, and what came after it waits behind it, so that a deletion is not there before
   * its message.
   */
  private encChain = new Map<string, Promise<void>>();
  /** Edits that were opened, by the `edit` they came with, and for whom. */
  private encEdits = new WeakMap<object, { author: string; opened: Opened }>();
  /** The same of ephemeral messages. */
  private encEph = new WeakMap<object, Opened>();
  /** What of ours is on its way into an encrypted channel, by its id: called when the server answered. */
  private encWaits = new Map<string, { channel: string; done: () => void }>();

  /** There is a connection, and the server has encrypted channels: what this device knows of them is asked. */
  private startEnc(): void {
    if (!this.has('mls') || !this.info || !this.me || this.enc.on) return;
    const { secret, pub } = this.hooks.identity();
    if (pub !== this.me.id) return;
    this.deviceOut = null;
    this.copied = false;
    this.greeted = 0;
    this.enc.start({ server: this.info.id, user: pub, secret, kind: typeof window !== 'undefined' && window.schatterDesktop ? 'desktop' : 'web' });
  }

  /** Whether an encrypted channel can be made here. */
  get canEncrypt(): boolean {
    return this.canManage && this.has('mls') && this.has('act');
  }

  /** The encrypted channel a frame is about. */
  private encOf(msg: ServerMsg): string | null {
    const f = msg as { channel?: unknown; m?: { channel?: unknown }; e?: { channel?: unknown }; id?: unknown };
    const id = msg.t === 'message' ? f.m?.channel : msg.t === 'eph' ? f.e?.channel : msg.t === 'channel_deleted' ? f.id : f.channel;
    return isEncrypted(id) ? (id as string) : null;
  }

  /** Whether a frame was put behind what is being opened, or is being opened itself. */
  private later(msg: ServerMsg): boolean {
    const channel = this.encOf(msg);
    // What changes the keys never waits behind what waits for them.
    if (channel === null || msg.t.startsWith('mls_')) return false;
    // Ours came back: known at once, and not only once it is opened (`goOut`).
    if (msg.t === 'message' && msg.m.author === this.me?.id) this.encWaits.get(msg.m.id)?.done();
    if (msg.t === 'edited') this.encWaits.get(msg.id)?.done();
    const opens = msg.t === 'message' || msg.t === 'history' || msg.t === 'messages' || msg.t === 'edited' || msg.t === 'eph';
    const before = this.encChain.get(channel);
    if (!opens && !before) return false;
    const ws = this.ws;
    const now = (before ?? Promise.resolve())
      .then(async () => {
        if (opens) await this.openFrame(channel, msg);
        if (this.ws === ws) this.apply(msg);
      })
      .catch((err) => console.error('[schatter] failed to handle frame', msg.t, err))
      .finally(() => {
        if (this.encChain.get(channel) === now) this.encChain.delete(channel);
      });
    this.encChain.set(channel, now);
    return true;
  }

  /** Opens all there is in a frame, and puts what came of it where `opened` and `open` find it. */
  private async openFrame(channel: string, msg: ServerMsg): Promise<void> {
    const wire = (m: { content: string; meta?: string }) => ({ content: m.content, meta: m.meta });
    if (msg.t === 'edited') {
      const author = this.logs[channel]?.items.find((x) => x.id === msg.id)?.author ?? this.previewAuthor(msg.id) ?? (this.mine.has(msg.id) ? this.me?.id : undefined);
      if (!author || !this.fits(msg)) return;
      const [o] = await this.enc.open([{ channel, author, id: msg.id, meta: msg.meta ?? '', content: msg.content, kind: 'edit', new: true }], LATER_MS);
      this.encEdits.set(msg.edit, { author, opened: this.unsealed(o, wire(msg)) });
      return;
    }
    if (msg.t === 'eph') {
      const e = msg.e;
      if (typeof e.content !== 'string' || e.content.length > MAX_SEALED_LEN || typeof e.author !== 'string' || typeof e.id !== 'string') return;
      const meta = typeof e.meta === 'string' ? e.meta : '';
      const [o] = await this.enc.open([{ channel, author: e.author, id: e.id, meta, content: e.content, kind: 'ephemeral', new: true }], LATER_MS);
      this.encEph.set(e, this.unsealed(o, wire(e)));
      return;
    }
    const all = msg.t === 'message' ? [msg.m] : msg.t === 'history' || msg.t === 'messages' ? msg.messages : [];
    await this.openAll(channel, all.filter((m) => this.fits(m) && (msg.t === 'messages' || m.channel === channel)), msg.t === 'message' ? LATER_MS : 0);
  }

  private previewAuthor(id: string): string | undefined {
    const shown = Object.hasOwn(this.previews, id) ? this.previews[id] : undefined;
    return (shown && shown !== 'unsigned' ? shown.author : undefined) ?? this.previewChecks.find((m) => m.id === id)?.author;
  }

  /** Opens messages in place. `patience`: they came as new, and wait so long for their epoch. */
  private async openAll(channel: string, all: (Message & Partial<Opened>)[], patience: number): Promise<void> {
    const opened = await this.enc.open(
      all.map((m) => ({
        channel,
        author: m.author,
        id: m.id,
        meta: (m.wire ?? m).meta ?? '',
        content: (m.wire ?? m).content,
        kind: m.edit ? ('edit' as const) : ('message' as const),
        new: patience > 0,
      })),
      patience,
    );
    all.forEach((m, i) => Object.assign(m, this.unsealed(opened[i], m.wire ?? { content: m.content, meta: m.meta })));
  }

  /** What the module said of a message, as the log has it. */
  private unsealed(o: Unsealed, wire: { content: string; meta?: string }): Opened {
    if (o.is === 'open') return { content: o.text, meta: o.meta ?? undefined, seal: 'open', why: undefined, written: o.written, wire };
    const outer = readOuter(wire.meta);
    return { content: '', meta: answersOnly(wire.meta), seal: 'shut', why: o.is === 'later' ? 'later' : o.why, written: outer?.of ?? outer?.at, wire };
  }

  /** A channel stands otherwise than before: it came, went, or has another key. */
  private onHeld(channel: string, held: Held | null, before: Held | undefined): void {
    const ch = this.channel(channel);
    if (ch) void this.enc.ask({ f: 'note', channel, name: ch.name }).catch(() => {});
    if (!held || held.status.is === 'closed') return;
    if (held.at && (!before?.at || compareAt(held.at, before.at) !== 0)) void this.openLate(channel);
    if (ch) void this.countUnread(channel);
    if (this.activeChannel === channel) this.ensureHistory(channel);
  }

  /** The server lists an encrypted channel. One that was just made here is shown. */
  private encThere(channel: string): void {
    this.encHere.add(channel);
    // It was open when it went, and is back.
    if (this.encLeft?.id === channel) this.select(channel);
    this.enc.found(channel);
    const held = this.enc.held[channel];
    if (held) this.onHeld(channel, held, held);
    if (this.encShow.delete(channel)) this.select(channel);
  }

  /** What could not be opened yet, now that there is another key. */
  private async openLate(channel: string): Promise<void> {
    const late = (this.logs[channel]?.items ?? []).filter((m) => m.why === 'later');
    const shown = Object.entries(this.previews).filter(([, p]) => p && p !== 'unsigned' && p.why === 'later');
    if (late.length) {
      await this.openAll(channel, late, 0);
      const log = this.logs[channel];
      if (log) this.stand(log);
      for (const m of late) Object.assign(m, this.pinged(m));
    }
    // Asked for once more, where they are still looked at.
    for (const [id] of shown) {
      delete this.previews[id];
      this.askedPreviews.delete(id);
    }
  }

  /** Who answers for what of a message: what it answers, and whether it is meant for us. */
  private pinged(m: UiMessage): { re?: string; ping: boolean } {
    const meta = decodeMeta(m.meta);
    return { re: meta.re, ping: this.mentionsMe(m, meta) };
  }

  /**
   * Whether a message in an encrypted channel names us. The server cannot say, and who may call
   * everybody it cannot check: a keeper of the channel may, and a moderator and above.
   */
  private mentionsMe(m: Message, meta: MetaFields): boolean {
    if (!this.me || m.author === this.me.id) return false;
    return !!meta.at?.includes(this.me.id) || ((!!meta.all || !!meta.here) && this.callsAll(m.channel, m.author));
  }

  /** Whether `user` may call everybody in `channel`, as far as this client can tell. */
  callsAll(channel: string, user: string): boolean {
    if (!isEncrypted(channel)) return false;
    return !!this.enc.held[channel]?.readers?.keepers.includes(user) || rankOf(this.members[user]?.role ?? 'member') >= rankOf('mod');
  }

  /**
   * A message that stands after one of a later epoch was put there by somebody who had an old key:
   * it is not shown. Looked at over the whole log, since older ones may come before it.
   */
  private stand(log: ChannelLog): void {
    let highest: At | null = null;
    for (const m of log.items) {
      if (m.seal !== 'open' || !m.written || waits(m)) continue;
      if (highest && compareAt(m.written, highest) < 0) Object.assign(m, { content: '', meta: undefined, seal: 'shut', why: 'old', ping: false });
      else highest = m.written;
    }
  }

  /** Channels whose unread messages were looked through on this connection, and how many messages that took. */
  private counted = new Set<string>();
  private countedAll = 0;
  private counting: Promise<void> = Promise.resolve();
  /** Called when a page of a channel's history has come. */
  private paged = new Map<string, () => void>();

  /** Counts what mentions us among the unread of an encrypted channel, one channel after the other. */
  private countUnread(channel: string): Promise<void> {
    if (this.counted.has(channel)) return this.counting;
    this.counted.add(channel);
    const ws = this.ws;
    this.counting = this.counting.then(async () => {
      const from = this.lastRead[channel] ?? 0;
      const unread = () => (this.logs[channel]?.items ?? []).filter((m) => !waits(m) && m.seq > from);
      const ch = this.channel(channel);
      if (!ch || ch.last_seq <= from) return;
      const page = (ask: () => void) =>
        new Promise<void>((ok) => {
          const timer = setTimeout(ok, SEND_TIMEOUT_MS);
          this.paged.set(channel, () => (clearTimeout(timer), ok()));
          ask();
          if (!this.logs[channel]?.loading) this.paged.get(channel)?.();
        }).finally(() => this.paged.delete(channel));
      await page(() => this.ensureHistory(channel));
      for (;;) {
        const log = this.logs[channel];
        if (this.ws !== ws || !log?.loaded) return;
        const seen = log.items.find((m) => !waits(m));
        const done = !this.older(channel) || !seen || seen.seq <= from + 1;
        if (done || unread().length >= COUNT_MOST || this.countedAll + unread().length >= COUNT_ALL) {
          if (!done) this.mentionsMore[channel] = true;
          break;
        }
        const before = log.items.length;
        await page(() => this.loadOlder(channel));
        if (this.logs[channel]?.items.length === before) break;
      }
      this.countedAll += unread().length;
      // All are opened by now; only those that name us are worth a check of who signed them.
      const serverId = this.info?.id;
      const mine = unread().filter((m) => m.ping && !this.blocked.includes(m.author) && !!serverId && this.signed(serverId, m));
      if ((this.lastRead[channel] ?? 0) <= from) this.mentions[channel] = mine.length;
    });
    this.counting = this.counting.catch((e) => console.error('[schatter] could not count', e));
    return this.counting;
  }

  /** Whether there is more before what is loaded that could be read here. */
  older(channel: string): boolean {
    const log = this.logs[channel];
    if (!log?.more) return false;
    const from = this.enc.held[channel]?.from;
    const first = log.items.find((x) => !waits(x));
    // What was written before this device was there stays closed: it is not asked for, page after page.
    return !(isEncrypted(channel) && from && first?.written && first.seal === 'shut' && compareAt(first.written, from) < 0);
  }

  /**
   * Takes what we wrote into an encrypted channel: sealed under the key there is now, and where that
   * was over by the time it arrived, once more under the next, until the server has answered.
   */
  private async goOut(channel: string, what: What, id: string, meta: string | undefined, text: string, put: (wire: { content: string; meta: string }) => boolean, state: (waits: boolean) => void): Promise<void> {
    let answered = false;
    const answer = new Promise<'there'>((ok) => this.encWaits.set(id, { channel, done: () => ((answered = true), ok('there')) }));
    try {
      for (;;) {
        state(true);
        const sealed = await this.enc.seal(channel, what, id, meta, text, KEY_WAIT_MS);
        if (answered) return;
        state(false);
        if (!put({ content: sealed.content, meta: sealed.meta })) throw new Error(t('core.conn.notConnected'));
        const end = await Promise.race([answer, this.enc.moved(channel, sealed.at, KEY_WAIT_MS)]);
        if (end === 'there') return;
        if (!end) throw new Error(t('core.conn.noResponse'));
        // The news of the key can be here before the answer, which another window's thread brought.
        await new Promise((r) => setTimeout(r, 300));
        if (answered) return;
      }
    } finally {
      if (this.encWaits.get(id)?.channel === channel) this.encWaits.delete(id);
    }
  }

  /** The channel went on without what we sent: it waits for the next key, and not for an answer. */
  private onStale(channel: string): void {
    for (const [id, w] of this.encWaits) {
      if (w.channel !== channel) continue;
      const timer = this.sendTimers.get(id);
      if (timer) clearTimeout(timer);
      this.sendTimers.delete(id);
      const item = this.logs[channel]?.items.find((m) => m.id === id);
      if (item?.pending) item.waits = true;
    }
  }

  /** Makes an encrypted channel, with us alone in it. Resolves to its id once it was asked for. */
  async createEncrypted(name: string): Promise<string> {
    const channel = await this.enc.ask<string>({ f: 'new_channel' });
    const made = await this.enc.ask<{ state: unknown; hash: string }>({ f: 'create', channel });
    const signed = this.signAct({ k: 'channel_create', name, kind: 'text', enc: 2, id: channel, state: made.hash });
    if (!signed || !this.send({ t: 'act', ...signed, state: made.state })) {
      await this.enc.ask({ f: 'forget', channel });
      throw new Error(t('core.conn.notConnected'));
    }
    this.encMade.set(signed.id, channel);
    this.encShow.add(channel);
    void navigator.storage?.persist?.();
    return channel;
  }
  /** How often this connection said which device it is: again, where this window took over from another (mls/worker.ts). */
  private greeted = 0;
  /** Channels asked for, by the action that makes them. */
  private encMade = new Map<string, string>();
  /** One we made: shown once it is there. */
  private encShow = new Set<string>();

  /** Who is on the server's list of an encrypted channel, by what it said last. */
  listed(channel: string): string[] {
    return (this.acl[channel]?.view ?? []).filter((s) => s.startsWith('u:')).map((s) => s.slice(2));
  }

  /** The action that makes the server's list `people`. */
  private listAct(channel: string, people: Iterable<string>): Omit<SignedAct, 'user'> | null {
    const subjects = [...new Set(people)].map((u) => `u:${u}`);
    return this.signAct({ k: 'acl_set', channel, perm: 'view', subjects });
  }

  private inside(channel: string): string[] {
    return (this.enc.held[channel]?.readers?.devices ?? []).map((d) => d.user);
  }

  /** A press of a keeper's, in words where it cannot be done now. */
  private async press(channel: string, ask: Record<string, unknown>): Promise<void> {
    await this.enc.ask({ ...ask, f: ask.f as string, channel }).catch((e: Error) => {
      console.warn('[schatter] not now', e.message);
      throw new Error(t('encrypted.busy'));
    });
    setTimeout(() => this.enc.held[channel]?.readers?.keepers.includes(this.me?.id ?? '') && this.loadAcl(channel), 1000);
  }

  /**
   * The server's list as it is now, for one to sign another from: with an older one we would sign
   * back in whoever was just taken off it. One that leaves out somebody who is still in, but for
   * `going`, is not signed from: it would take them out under our name.
   */
  private async listNow(channel: string, going: string[] = []): Promise<string[]> {
    const before = this.acl[channel];
    this.loadAcl(channel);
    for (let i = 0; i < 50 && this.acl[channel] === before; i++) await new Promise((r) => setTimeout(r, 100));
    const listed = this.listed(channel);
    if (this.acl[channel] === before || !this.inside(channel).every((u) => listed.includes(u) || going.includes(u))) throw new Error(t('encrypted.busy'));
    return listed;
  }

  /** A keeper lets people in, with all their devices. Whoever is on the list and waits stays on it. */
  async letIn(channel: string, users: string[]): Promise<void> {
    const listed = await this.listNow(channel);
    await this.press(channel, { f: 'let_in', users, act: this.listAct(channel, [...listed, ...users]) });
  }

  /** Takes people out: a keeper with the keys, an admin who is not in it by the server's list alone. */
  async takeOut(channel: string, users: string[]): Promise<void> {
    const keeps = this.enc.held[channel]?.readers?.keepers.includes(this.me?.id ?? '') && this.inside(channel).some((u) => users.includes(u));
    const act = this.listAct(channel, (await this.listNow(channel, users)).filter((u) => !users.includes(u)));
    if (keeps) return this.press(channel, { f: 'take_out', users, act });
    if (act) this.send({ t: 'act', ...act });
    this.loadAcl(channel);
  }

  /** Leaves an encrypted channel: our name goes from its list, and one of the others takes our devices out. */
  async leaveChannel(channel: string): Promise<void> {
    const act = this.listAct(channel, (await this.listNow(channel)).filter((u) => u !== this.me?.id));
    if (!act || !this.send({ t: 'act', ...act })) throw new Error(t('encrypted.busy'));
  }

  async nameKeepers(channel: string, keepers: string[]): Promise<void> {
    await this.press(channel, { f: 'name_keepers', keepers });
  }

  /** Whom repairing it would let in again; null for who cannot. */
  repairWith(channel: string, but: string[]): Promise<string[] | null> {
    return this.enc.ask({ f: 'restart_with', channel, but });
  }

  async repair(channel: string, but: string[]): Promise<void> {
    const people = await this.repairWith(channel, but);
    if (!people) throw new Error(t('encrypted.busy'));
    await this.press(channel, { f: 'restart', but, act: this.listAct(channel, people) });
  }

  /** The person looked at who is new in a channel, these, and it is right. If somebody else is by now, it goes on asking. */
  acceptStrangers(channel: string, shown: string[]): void {
    void this.enc.ask({ f: 'accept', channel, shown }).catch(() => {});
  }

  /** Lets go of an encrypted channel, with all that could be read there. */
  forgetChannel(channel: string): void {
    this.enc.found(channel);
    void this.enc.ask({ f: 'forget', channel }).catch(() => {});
  }

  /** One of our other devices is no longer used. */
  removeDevice(key: string): void {
    if (!this.info) return;
    const ts = Date.now();
    if (!this.send({ t: 'mls_device_del', key, ts, sig: sign(this.hooks.identity(), deviceDelPayload(this.info.id, key, ts)) })) return;
    // Answered only where it is refused: then it comes back.
    this.removing = this.devices.find((d) => d.key === key) ?? null;
    this.devices = this.devices.filter((d) => d.key !== key);
    if (this.deviceOut === 'full') setTimeout(() => this.deviceOut === 'full' && this.anew(), 500);
  }
  private removing: OwnDevice | null = null;

  private onOut(why: Why, names: Record<string, string>): void {
    this.copied = why === 'copied';
    this.deviceOut = why === 'copied' ? 'removed' : why;
    if (!this.copied || this.encSaid) return;
    // The server lists none of them to us now, and it is there that it is said.
    const away = Object.entries(names).filter(([id]) => isEncrypted(id) && !this.channel(id));
    if (away.length) this.channels = sortChannels([...this.channels, ...away.map(([id, name]): Channel => ({ id, name, kind: 'text', position: Number.MAX_SAFE_INTEGER, last_seq: 0 }))]);
  }
  private copied = false;

  /** The server has this device no more, or has no room for it. All windows of this browser are that device. */
  private out(why: 'full' | 'removed'): void {
    this.deviceOut = why;
    void this.enc.ask({ f: 'out', why }).catch(() => {});
  }

  /** This device was removed by another one, or is one of two: it becomes a new one, and keeps what it can read. */
  addDevice(): void {
    // Every window of this browser hears of it and connects again, so there may be nobody left to answer.
    void this.enc.ask({ f: 'renew' }).catch(() => {});
  }

  /** Begins the connection again: what a server says once a connection is said again. */
  private anew(): void {
    this.closeSocket();
    this.onClosed();
  }

  /** A frame about encrypted channels: what the page needs of it, and the rest is the module's. */
  private onMls(msg: Extract<ServerMsg, { t: `mls_${string}` }>): void {
    const mine = (d: OwnDevice) => d.user === this.me?.id && verify(d.user, devicePayload(this.info?.id ?? '', d.key, d.kind, d.ts), d.sig);
    if (msg.t === 'mls_ready') {
      this.devices = msg.devices.filter(mine);
      this.encSaid = true;
      // What is not listed by now is not there. Whether it was ended or is missing the module knows.
      const before = this.channels;
      this.channels = before.filter((c) => !isEncrypted(c.id) || this.encHere.has(c.id));
      for (const c of before) if (!this.channel(c.id)) this.encGone(c.id, c.name);
      this.stayAway(before);
    } else if (msg.t === 'mls_device' && mine(msg)) {
      this.devices = [...this.devices.filter((d) => d.key !== msg.key), ...(msg.gone ? [] : [msg])];
      if (msg.gone && msg.key === this.enc.key) this.out('removed');
      // There is room now: this device says again that it is there.
      else if (msg.gone && this.deviceOut === 'full') return this.anew();
    } else if (msg.t === 'mls_stale') this.onStale(msg.channel);
    else if (msg.t === 'mls_state') this.encOver.delete(msg.channel);
    else if (msg.t === 'mls_gone') return this.onGone(msg.channel, msg.act);
    // A device its person did not sign is none to warn them of either.
    this.enc.frame(msg.t === 'mls_ready' ? { ...msg, devices: this.devices } : msg);
  }

  /**
   * The encrypted channel that was open when it went, and what it was called. Nothing takes its
   * place by itself: whoever was writing in it would go on in a channel that is not encrypted, and
   * a server could choose the moment.
   */
  encLeft = $state<{ id: string; name: string } | null>(null);

  /** The open channel was among `before` and is there no more: where it was encrypted, no other is opened. */
  private stayAway(before: Channel[]): void {
    const was = before.find((c) => c.id === this.activeChannel);
    if (!was || !isEncrypted(was.id) || this.channel(was.id)) return;
    this.activeChannel = null;
    this.encLeft = { id: was.id, name: was.name };
  }

  /** An encrypted channel is gone from what the server lists. Unless somebody signed that it is over for us (`onGone`), it is missing. */
  private encGone(channel: string, name: string): void {
    if (this.enc.reads(channel) && !this.encOver.has(channel)) this.enc.lost(channel, name);
  }
  /** The server has answered on this connection which encrypted channels there are, and those it listed. */
  private encSaid = false;
  private encHere = new Set<string>();
  /** Encrypted channels that ended for us by a signed action, on this connection. */
  private encOver = new Set<string>();

  /** The server says how a channel ended for us. Where that is signed, its group goes now and its keys later. */
  private onGone(channel: string, act: SignedAct | undefined): void {
    if (!act || !this.endsIt(channel, act)) return;
    const left = act.user === this.me?.id && object(act.act)?.k !== 'channel_delete';
    void this.enc.ask<boolean>({ f: 'ended', channel, ts: act.ts }).then((counts) => {
      if (!counts) return;
      this.encOver.add(channel);
      this.enc.found(channel);
      // By our own press nothing of it stays. What others did might be a word too many: its keys go later.
      if (left) this.forgetChannel(channel);
    }, () => {});
  }

  /** Whether `act` is somebody's signed word that the channel is deleted, or that we are out of it. That they may is the server's word. */
  private endsIt(channel: string, act: SignedAct): boolean {
    const me = this.me?.id;
    if (!me || !signedBy(act.user, signedText.act(this.info?.id ?? '', act.id, act.ts, act.act), act.sig)) return false;
    const a = object(act.act);
    if (!a) return false;
    if (a.k === 'channel_delete') return a.id === channel;
    if (a.k === 'acl_set') return a.channel === channel && a.perm === 'view' && Array.isArray(a.subjects) && !a.subjects.includes(`u:${me}`);
    return ((a.k === 'kick' || a.k === 'ban') && a.user === me) || (a.k === 'leave' && act.user === me);
  }

  /** Says once a connection, to a server that has no statement of ours that holds, that we can open what is sealed. */
  private stateSeal(): void {
    if (!this.has('dm_enc') || !this.info || !this.me || this.canOpen(this.me.id, this.me.dm_key)) return;
    this.stateAgain = (this.me.dm_key?.ts ?? 0) + 1;
    this.stateAt(Date.now());
  }

  private stateAt(ts: number): void {
    if (this.info) this.send({ t: 'dm_key', enc: DM_ENC, ts, sig: sign(this.hooks.identity(), dmKeyPayload(this.info.id, DM_ENC, ts)) });
  }

  private handle(msg: ServerMsg): void {
    if (this.phase === 'ready' && this.later(msg)) return;
    this.apply(msg);
  }

  private apply(msg: ServerMsg): void {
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
      case 'acl':
        // The server's own list, or that of a channel there is: as many as there are channels.
        if (msg.channel === '' || this.channel(msg.channel)) this.acl[msg.channel] = msg.lists;
        break;
      case 'dm': {
        // A conversation has the id its two people give it and no other: under a channel's id, what
        // someone signed for everyone would show as said to us alone.
        if (!this.info || !this.me || msg.dm?.channel !== dmChannelId(this.info.id, this.me.id, msg.dm.peer)) break;
        if (!this.meet(msg.dm.channel, msg.dm.peer)) break;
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
      case 'poked': {
        const to = this.pokesSent.get(msg.id);
        this.pokesSent.delete(msg.id);
        if (to !== undefined) this.notice = t('people.poke.sent', { name: this.memberName(to) });
        break;
      }
      case 'mls_ready':
      case 'mls_device':
      case 'mls_state':
      case 'mls_packages':
      case 'mls_group':
      case 'mls_log':
      case 'mls_commit':
      case 'mls_welcome':
      case 'mls_due':
      case 'mls_gone':
      case 'mls_stale':
      case 'mls_restart':
      case 'mls_bad':
        this.onMls(msg);
        break;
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
        if (!this.filesOpen) break;
        if (msg.channel === '') {
          if (!this.allFiles) break;
          msg.entries = msg.entries.filter((e) => this.channel(e.channel ?? ''));
          this.filesMore = msg.more ?? false;
        } else if (!this.channel(msg.channel)) break;
        this.fileEntries = { ...this.fileEntries, [msg.channel]: msg.entries };
        for (const e of msg.entries) this.wantName(e.uploader);
        break;
      case 'history':
        this.onHistory(msg.channel, msg.messages, msg.more, msg.more_after ?? false);
        this.returnEdit(msg.channel);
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
        for (const m of msg.messages) if (m.author === this.me?.id) this.gotThrough(msg.channel, m.id);
        // Shown as the author's words, so each is checked like a message in the log first; until
        // then the reply shows that its original is on the way. Only what was asked for is taken,
        // and only for the channel it was asked in.
        for (const m of msg.messages) {
          if (!this.fits(m) || this.askedPreviews.get(m.id) !== msg.channel || Object.hasOwn(this.previews, m.id)) continue;
          if (this.previewChecks.some((x) => x.id === m.id)) continue;
          this.previewChecks.push(this.open({ ...m, channel: msg.channel }));
        }
        this.scheduleVerify();
        for (const id of msg.gone) if (this.askedPreviews.get(id) === msg.channel) this.previews[id] = null;
        break;
      case 'edited': {
        // A text no server takes is not put in the place of one that was signed.
        if (!this.fits(msg)) break;
        const item = this.logs[msg.channel]?.items.find((x) => x.id === msg.id);
        // An edit older than the one shown does not take its place (R10-9, as the core does): a
        // server that hands an earlier signed version on again would show it as the latest.
        if (item?.edit && typeof item.edit.ts === 'number' && !(msg.edit.ts > item.edit.ts)) break;
        const ours = this.mine.get(msg.id);
        // fix-10 (R16-11): what we remember of our own words changes only to what we signed.
        const ourEdit = editPayload(this.info?.id ?? '', msg.channel, msg.id, msg.edit.ts, msg.meta ?? '', msg.content);
        if (ours && ours.channel === msg.channel && this.me && verify(this.me.id, ourEdit, msg.edit.sig)) {
          const now = this.opened('edit', { ...msg, author: this.me.id });
          ours.text = this.wordsOf(now.content, now.meta, now.seal);
          this.saveMineSoon();
        }
        if (item) {
          Object.assign(item, this.opened('edit', { ...msg, author: item.author }));
          item.edit = msg.edit;
          item.verified = null;
          const log = this.logs[msg.channel];
          if (isEncrypted(msg.channel) && log) this.stand(log);
          this.queueVerify(msg.channel, msg.id);
        }
        // A preview follows the edit only if its author signed the new text; the frame does not
        // name the author, the preview does.
        const shown = this.previews[msg.id];
        if (shown && shown !== 'unsigned') {
          const payload = signedText.edit(this.info?.id ?? '', msg.channel, msg.id, msg.edit.ts, msg.meta, msg.content);
          const { content, meta, seal, why } = this.opened('edit', { ...msg, author: shown.author });
          this.previews[msg.id] = signedBy(shown.author, payload, msg.edit.sig) ? { author: shown.author, content, meta, seal, why } : 'unsigned';
        }
        // One whose check has not run yet is checked as edited.
        const waiting = this.previewChecks.find((x) => x.id === msg.id);
        if (waiting) Object.assign(waiting, this.opened('edit', { ...msg, author: waiting.author }), { edit: msg.edit });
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
          this.former(msg.member);
          this.drop('members', msg.member.id);
          this.drop('voice', msg.member.id);
          break;
        }
        // What it says of their card is held to what that can be. One more than the list holds is not taken.
        if (!this.put('members', msg.member.id, mendMember(msg.member))) break;
        if (this.me && msg.member.id === this.me.id) this.me = mendMember(msg.member);
        break;
      case 'members':
        for (const m of msg.members) this.former(m);
        break;
      case 'acted': {
        if (msg.id === this.leaveId) {
          if (this.info && this.me) dropShelf(this.info.id, this.me.id);
          this.hooks.onLeft(this);
        }
        this.encMade.delete(msg.id);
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
      case 'member_info':
        if (!this.put('memberInfo', msg.info?.user, msg.info)) break;
        if (msg.info.invited_by) this.wantName(msg.info.invited_by);
        break;
      case 'channel': {
        // A conversation comes as `dm`, under the id its two people give it, and in no other way.
        this.pins.look();
        if (!msg.channel || msg.channel.kind === 'dm' || !this.isRoom(msg.channel.id)) break;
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
        if (isEncrypted(msg.channel.id)) this.encThere(msg.channel.id);
        if (!this.activeChannel && !this.encLeft && msg.channel.kind === 'text') this.select(msg.channel.id);
        break;
      }
      case 'channel_deleted': {
        if (isEncrypted(msg.id)) this.encGone(msg.id, this.channel(msg.id)?.name ?? '');
        const before = this.channels;
        this.channels = before.filter((c) => c.id !== msg.id);
        this.stayAway(before);
        delete this.logs[msg.id];
        if (msg.id in this.fileEntries) {
          const { [msg.id]: _, ...rest } = this.fileEntries;
          this.fileEntries = rest;
        }
        this.refreshAllFiles();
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
        this.startEnc();
        this.hooks.onInfo(this);
        break;
      case 'invite':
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
        this.hooks.onVoiceAnswer(this, msg.sdp, msg.call);
        break;
      case 'voice_offer':
        this.hooks.onVoiceOffer(this, msg.sdp, msg.screen, msg.camera, msg.call);
        break;
      case 'screen_codecs':
        if (Array.isArray(msg.accepts)) this.hooks.onScreenCodecs(this, msg.accepts.map(String));
        break;
      case 'camera_codecs':
        this.hooks.onCameraCodecs(this, msg.accepts);
        break;
      case 'layers_wanted':
        this.hooks.onLayersWanted(this, msg.kind, msg.layers);
        break;
      case 'layer_shown':
        this.hooks.onLayerShown(this, msg.kind, msg.user, msg.layer, msg.layers);
        break;
      case 'line':
        this.hooks.onLine(this, msg.lost);
        break;
      case 'camera_snap':
        this.hooks.onCameraStill(this, msg.user, msg.data);
        break;
      case 'voice_closed':
        this.hooks.onVoiceClosed(this, msg.reason, msg.call);
        break;
      case 'error':
        // Said in the reader's language, wherever it ends up being shown.
        if (msg.code === 'guest') msg.message = t('core.guest.refused');
        // The answer to what was said unasked (`stateSeal`): nobody waits for it. Refused as it is, our
        // clock may be far ahead, and it was a statement from the future. Its time only says which of
        // two is the newer, so once more under any that is later than the last. Without it the other
        // person would read for good that we have no client that can.
        if (msg.ref === 'dm_key') {
          const ts = this.stateAgain;
          this.stateAgain = null;
          if (ts !== null && msg.code === 'bad_request') this.stateAt(ts);
          break;
        }
        if (msg.code === 'mls_stale' && msg.ref && this.encWaits.has(msg.ref)) {
          // Sealed anew once there is another key, without a word to the person (`goOut`).
          this.ephWaits.get(msg.ref)?.fail(new Error(STALE));
          break;
        }
        if (msg.ref === 'mls_hello') {
          // A server that hears that once: where the groups stand now it says to a new connection.
          if (this.greeted > 1) this.anew();
          break;
        }
        if (msg.ref === 'mls_device' && (msg.code === 'full' || msg.code === 'no_device')) {
          this.out(msg.code === 'full' ? 'full' : 'removed');
          this.devices = this.devices.filter((d) => d.key !== this.enc.key);
          break;
        }
        if (msg.ref === 'mls_device_del' && this.removing) this.devices = [...this.devices, this.removing];
        else if (msg.ref?.startsWith('mls_')) {
          // Asked for by the module and not by the person: it asks again by itself.
          console.warn('[schatter] refused', msg.ref, msg.code);
          break;
        }
        if (msg.ref && isEncrypted(msg.ref)) {
          void this.enc.ask({ f: 'refused', channel: msg.ref }).catch(() => {});
          this.notice = msg.message || msg.code;
          break;
        }
        if (msg.ref && this.encMade.has(msg.ref)) {
          const channel = this.encMade.get(msg.ref)!;
          this.encMade.delete(msg.ref);
          this.encShow.delete(channel);
          this.forgetChannel(channel);
          this.notice = msg.message || msg.code;
          break;
        }
        if (msg.ref) this.encWaits.get(msg.ref)?.done();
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
        if (msg.ref === 'case_craft') {
          // Nothing was fused, and this is why.
          if (this.fusing) this.fuseRefused = msg.code;
          this.fusing = false;
          break;
        }
        if (msg.ref && msg.ref === this.leaveId) this.leaveId = null;
        if (msg.ref && this.tables.has(msg.ref)) {
          this.tables.delete(msg.ref);
          this.hooks.onTableError(this, msg.ref, msg.message || msg.code);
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
          const channel = this.channelOf(msg.ref);
          if (channel) this.editRefused = { channel, id: msg.ref, content };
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
        if (msg.ref && Object.hasOwn(REFUSED_IN_VOICE, msg.ref)) {
          this.hooks.onVoiceRefused(this, REFUSED_IN_VOICE[msg.ref as keyof typeof REFUSED_IN_VOICE], msg.message || msg.code, msg.call);
          break;
        }
        // A still that came too soon is followed by the next one: nothing to tell anybody.
        if (msg.ref === 'camera_snap') break;
        if (msg.ref && this.hooks.onWatchRefused(this, msg.ref, msg.message || msg.code)) break;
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
      case 'case_crafted': {
        // As with a case: only what we asked for, and only an item that can be.
        const item = readItem(msg.item);
        if (!item || !this.fusing) break;
        this.fusing = false;
        this.fused = item;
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
    if (!this.has('card') || (picture && this.isGuest)) return false;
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

  /** A `case_craft` of ours the server has not answered yet: one at a time. */
  private fusing = false;

  /** How many items of a tier are fused into one of the next here; 0 on a server that fuses none, or names a number that cannot be. */
  get fuseTakes(): number {
    return this.has('case_craft') ? readTakes(this.info?.limits?.case_craft) : 0;
  }

  /** Fuses `ids` into one item of the next tier, for good. What comes of it arrives as `fused`; the server rolls. */
  fuse(ids: string[]): boolean {
    if (!this.casesOn || this.fuseTakes === 0 || new Set(ids).size !== this.fuseTakes || ids.length !== this.fuseTakes) return false;
    if (!ids.every((id) => id !== this.cases.worn && this.cases.items.some((i) => i.id === id))) return false;
    if (!this.send({ t: 'case_craft', ids: [...ids] })) return false;
    this.fused = null;
    this.fuseRefused = null;
    this.fusing = true;
    return true;
  }

  /** No answer came to what we asked to fuse: one that comes later is nobody's any more. */
  fuseGivenUp(): void {
    this.fusing = false;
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
    if (!this.has('table') || this.isGuest) return false;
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

    // Written by somebody else, or to another server: none of theirs.
    const unsent = resync || this.peersOf === `${proven} ${msg.me.id}` ? this.unsent() : {};
    if (!resync) {
      const at = (key: string) => ({ read: () => loadJson<unknown>(key, null), write: (text: string) => void saveJson(key, text) });
      // Not anew for the same server: where the storage is full or blocked, this page is all that knows.
      if (this.pinsOf !== proven) this.pins = new Pins(at(`schatter.sealed.${proven}`), at(`schatter.sealed-talks.${proven}`));
      this.pinsOf = proven;
      this.talks.clear();
      this.stated.clear();
      // What was a conversation before the connection was lost is one after it, whether or not the
      // server lists it: only another server or another identity has others.
      const whose = `${proven} ${msg.me.id}`;
      if (this.peersOf !== whose) {
        this.peers.clear();
        this.enc.forget();
      }
      this.peersOf = whose;
    }
    this.fileKey = msg.file_key ?? '';
    this.storage = msg.storage ?? null;
    this.info = msg.server;
    this.cachedName = msg.server.name;
    this.me = mendMember(msg.me);
    this.heldCall = msg.call ?? null;
    this.cases = readCases(msg.cases) ?? NO_CASES;
    // A new connection answers nothing asked on the old one: whoever waits is told now, not when
    // they lose patience.
    if (this.caseOpening > 0) this.caseRefused = 'silent';
    this.caseOpening = 0;
    if (this.fusing) this.fuseRefused = 'silent';
    this.fusing = false;
    this.caseMs = this.cases.ms;
    this.casesGroup = readCasesGroup(msg.cases_group, msg.groups ?? []);
    // Only conversations under their own id (see `dm`), and no channel that claims to be one.
    const dms = (msg.dms ?? [])
      .filter((d) => typeof d?.peer === 'string' && d.channel === dmChannelId(msg.server.id, msg.me.id, d.peer))
      .slice(0, MAX_DMS)
      .filter((d) => this.note(d.channel, d.peer))
      .map(dmChannel);
    const listed = new Set(dms.map((d) => d.id));
    // Whoever is remembered without their conversation, as an older version kept them, is so with it
    // from here on, before anything is taken for a channel.
    this.pins.look();
    if (!resync) {
      this.encSaid = false;
      this.encHere.clear();
      this.encOver.clear();
    }
    const people = new Set([...msg.members.map((m) => m?.id), ...dms.map((d) => d.peer)]);
    this.pins.add([...people].filter((id): id is string => typeof id === 'string' && this.pins.names(id)).map((id) => [id, dmChannelId(proven, msg.me.id, id)]));
    // A conversation just opened has no messages yet and is not listed by
    // the server; it stays if the connection never dropped. One in which a
    // message did not get through stays in any case: it is shown nowhere else.
    const fresh = this.channels
      .filter((c) => c.kind === 'dm' && !listed.has(c.id) && (resync || Object.hasOwn(unsent, c.id)))
      .slice(0, MAX_DMS - dms.length)
      .map((c) => (resync ? c : { ...c, read_seq: this.lastRead[c.id] ?? c.read_seq }));
    const rooms = msg.channels.filter((c) => c.kind !== 'dm' && this.isRoom(c.id)).slice(0, MAX_CHANNELS);
    const before = this.channels;
    for (const c of rooms) if (isEncrypted(c.id)) this.encHere.add(c.id);
    // The encrypted ones are listed once this device has said which one it is (`onMls`). Until then
    // those there were stay, or whoever reads in one would be somewhere else with every connection.
    const kept = this.encSaid || !this.has('mls') ? [] : before.filter((c) => this.enc.held[c.id] && !rooms.some((x) => x.id === c.id));
    this.channels = sortChannels([...rooms, ...dms, ...fresh, ...kept]);
    for (const c of before) if (isEncrypted(c.id) && !this.channel(c.id)) this.encGone(c.id, c.name);
    this.stayAway(before);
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
      if (this.listedAsGuest !== this.isGuest) this.forgetLogs();
    } else {
      // History is refetched on demand after a (re)connect. What did not get through is in none.
      this.logs = {};
      for (const [id, items] of Object.entries(unsent)) if (this.channel(id)) this.logs[id] = { ...emptyLog(), items };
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
      this.jumpTarget = null;
      this.leaveId = null;
      this.counted.clear();
      this.countedAll = 0;
      this.mentionsMore = {};
      this.encMade.clear();
    }

    // The browser may be open: what it holds could be stale after the gap.
    for (const id of Object.keys(this.fileEntries)) {
      if (id === '' ? this.allFiles : this.channel(id)) this.loadFiles(id);
    }
    // No longer an admin: what only admins are shown goes.
    if ('' in this.fileEntries && !this.allFiles) {
      const { '': _, ...rest } = this.fileEntries;
      this.fileEntries = rest;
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
        // What is said in an encrypted channel the server cannot count: that is done here (`countUnread`).
        mentions[c.id] = isEncrypted(c.id) ? 0 : (c.mentions ?? 0);
        continue;
      }
      if (c.kind === 'dm') {
        // Written to us and never opened: all of it is unread.
        read[c.id] = 0;
        continue;
      }
      // First time we see this channel: do not flag its whole past as unread.
      read[c.id] = local[c.id] ?? c.last_seq;
      // One that is not ours to read has nothing to be read.
      if (isEncrypted(c.id) && !this.can(c.id, 'view')) continue;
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
    // Whoever we have a conversation with and said that they can is remembered now, not only once
    // the conversation is looked at. So many at most: each is a signature to check.
    for (const d of dms.slice(0, TALKS_MAX)) if (d.peer) this.sealsTo(d.id, d.peer);
    if (!resync) this.stateSeal();
    this.startEnc();

    if (!this.encLeft && !this.hasChat(this.channel(this.activeChannel))) {
      // Without a text channel, as for a guest who sees the lobby alone: what is written in a voice channel.
      this.activeChannel = (this.textChannels[0] ?? this.voiceChannels.find((c) => this.hasChat(c)))?.id ?? null;
    }
    this.status = 'ready';
    if (!resync) this.askForUnsent();
    if (this.activeChannel) {
      this.ensureHistory(this.activeChannel);
      if (this.hooks.isViewing(this, this.activeChannel)) this.markRead(this.activeChannel);
    }
    for (const c of [...this.channels]) if (this.encHere.has(c.id)) this.encThere(c.id);
    this.hooks.onInfo(this);
    const admitted = this.listedAsGuest && !this.isGuest;
    this.listedAsGuest = this.isGuest;
    if (!resync) this.hooks.onReady(this);
    else if (admitted) this.hooks.onAdmitted(this);
  }

  /** Whether we were a guest when the server last listed what we see. Our role arrives before that does. */
  private listedAsGuest = false;

  /**
   * A guest is shown what was written since they joined, a member all of it: what was loaded as
   * the one is not what the other sees, and that a log goes no further back holds no longer.
   * What is on its way to the server stays where it was written.
   */
  private forgetLogs(): void {
    for (const [id, log] of Object.entries(this.logs)) {
      if (this.channel(id)?.kind === 'dm') continue;
      log.items = log.items.filter((m) => m.pending || m.failed);
      log.more = log.moreAfter = log.loaded = log.loading = false;
      this.historyCursor.delete(id);
      this.buffered.delete(id);
    }
    // What a reply points at may have been refused, or may be refused from now on.
    this.askedPreviews.clear();
    this.previewQueue.clear();
    this.previewChecks = [];
    this.previews = {};
    this.jumpTarget = null;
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

  private toUi(came: Message, verified: boolean | null = null): UiMessage {
    const m = this.open(came);
    this.wantName(m.author);
    const meta = decodeMeta(m.meta);
    // `here` only pinged those online then, which history knows and we do not.
    const ping = isEncrypted(m.channel)
      ? this.mentionsMe(m, { ...meta, here: false })
      : m.ping || (m.author !== this.me?.id && (!!meta.all || !!meta.at?.includes(this.me?.id ?? '')));
    return { ...m, verified, re: meta.re, ping };
  }

  /** What to show for the message `id` that something in `channel` replies to. */
  preview(channel: string, id: string): Preview | undefined {
    const loaded = this.logs[channel]?.items.find((x) => x.id === id);
    if (loaded) {
      // What is loaded is checked in the log, where a wrong signature is flagged on the message itself.
      if (loaded.verified === false) return 'unsigned';
      return { author: loaded.author, content: loaded.content, meta: loaded.meta, seal: loaded.seal, why: loaded.why };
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

  private onMessage(came: Message): void {
    // fix-10 (R16-1): a channel that is not in the list is none of ours. The server names it, and
    // nothing of it is counted, notified or kept: `markRead` could never clear a count for it.
    // Longer than a server takes from anyone: not put in a log and not announced.
    if (!this.fits(came)) return;
    const ch = this.channels.find((c) => c.id === came.channel);
    if (!ch) return;
    const m = this.open(came);
    if (m.seq > ch.last_seq) ch.last_seq = m.seq;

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
    } else {
      // Read when the channel is opened.
      this.gotThrough(m.channel, m.id);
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
  wordsOf(content: string, meta: string | undefined, seal?: Seal, why?: Shut): string {
    if (seal === 'shut') return shutText(why);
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
  private noteMine(m: Heard): void {
    if (!this.me || m.author !== this.me.id || typeof m.id !== 'string') return;
    this.loadMine();
    if (this.mine.has(m.id)) return;
    this.mine.set(m.id, { channel: m.channel, text: this.wordsOf(m.content, m.meta, m.seal, m.why) });
    for (const id of this.mine.keys()) {
      if (this.mine.size <= MINE_MAX) break;
      this.mine.delete(id);
    }
    this.saveMineSoon();
  }

  /** Written once for a burst: history brings many at once. Of an encrypted channel without the words: here they would lie open. */
  private saveMineSoon(): void {
    if (this.mineTimer) return;
    const key = this.mineKey;
    const user = this.me?.id;
    this.mineTimer = setTimeout(() => {
      this.mineTimer = null;
      if (this.mineFor !== `${key} ${user}`) return;
      saveJson(key, { user, items: [...this.mine].map(([id, m]) => [id, m.channel, isEncrypted(m.channel) ? '' : m.text]) });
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
    const text = signedItem ? this.wordsOf(signedItem.content, signedItem.meta, signedItem.seal, signedItem.why) : (knownHere?.text ?? '');
    this.hooks.onReactionToMine(this, { channel: r.channel, id: r.id, user: r.user, emoji: r.emoji, on: r.on, text });
  }

  /** Whether a message that just arrived mentions us. */
  private pingsMe(m: Message): boolean {
    if (!this.me || m.author === this.me.id) return false;
    const meta = decodeMeta(m.meta);
    if (isEncrypted(m.channel)) return this.mentionsMe(m, meta);
    return !!meta.all || !!meta.here || !!meta.at?.includes(this.me.id);
  }

  private insertLive(log: ChannelLog, m: Message): void {
    const existing = log.items.findIndex((x) => x.id === m.id);
    if (existing >= 0) {
      if (!waits(log.items[existing])) return; // duplicate delivery
      log.items.splice(existing, 1);
    }
    // Confirmed messages stay in seq order, ahead of anything still pending.
    let at = log.items.length;
    while (at > 0 && (log.items[at - 1].pending || log.items[at - 1].failed || log.items[at - 1].seq > m.seq)) at--;
    log.items.splice(at, 0, this.toUi(m));
    if (isEncrypted(m.channel)) this.stand(log);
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

  /** The channel in whose loaded part this message is. */
  private channelOf(id: string): string | undefined {
    return Object.keys(this.logs).find((c) => this.logs[c].items.some((x) => x.id === id));
  }

  /** An edit nobody answered goes back into the composer, unless the message reads that way now. */
  private returnEdit(channel: string): void {
    const at = this.lostEdits.findIndex((e) => e.channel === channel && this.logs[channel]?.items.some((x) => x.id === e.id));
    if (at < 0) return;
    const [lost] = this.lostEdits.splice(at, 1);
    if (this.logs[channel].items.find((x) => x.id === lost.id)?.content === lost.content) return;
    this.editRefused = lost;
    this.notice = t('core.conn.lostMessage');
  }

  private onHistory(channel: string, all: Message[], more: boolean, moreAfter: boolean): void {
    this.onPage(channel, all, more, moreAfter);
    const log = this.logs[channel];
    if (log && isEncrypted(channel)) this.stand(log);
    this.paged.get(channel)?.();
  }

  private onPage(channel: string, all: Message[], more: boolean, moreAfter: boolean): void {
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
      // What arrived meanwhile is fetched on the way back; one of ours among it does not wait any more.
      const came = (this.buffered.get(channel) ?? []).filter((m) => m.author === this.me?.id);
      this.buffered.delete(channel);
      const there = new Set([...items, ...came].map((m) => m.id));
      log.items = [...items, ...log.items.filter((x) => waits(x) && !there.has(x.id))];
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

    // One of ours that did get through, further back than was looked: it takes the place of what waits.
    const came = new Set(messages.map((m) => m.id));
    log.items = log.items.filter((x) => !waits(x) || !came.has(x.id));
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
      this.letGo(old);
      this.buffered.delete(old);
      this.historyCursor.delete(old);
    }
  }

  /** What of ours waits in a channel. */
  private unsentIn(channelId: string): UiMessage[] {
    return this.logs[channelId]?.items.filter(waits) ?? [];
  }

  /** The same of all channels in which anything does. */
  private unsent(): Record<string, UiMessage[]> {
    const all = Object.keys(this.logs).map((id) => [id, this.unsentIn(id)] as const);
    return Object.fromEntries(all.filter(([, items]) => items.length > 0));
  }

  /** Lets go of a channel's log, to be fetched again: all but what waits, which is nowhere else. */
  private letGo(channelId: string): void {
    const items = this.unsentIn(channelId);
    if (items.length) this.logs[channelId] = { ...emptyLog(), items };
    else delete this.logs[channelId];
  }

  /**
   * One more message is to wait: the oldest that failed goes where there are too many. Throws where all
   * are on their way: the server is not keeping up, and is not given more. One that takes the place of
   * another (`instead`) needs none.
   */
  private makeRoom(instead?: string): void {
    const all = Object.values(this.unsent()).flat().filter((m) => m.id !== instead);
    if (all.length < UNSENT_MAX) return;
    const failed = all.filter((m) => m.failed);
    if (!failed.length) throw new Error(t('chat.message.notSent'));
    const oldest = failed.reduce((a, b) => (b.ts < a.ts ? b : a));
    this.discardMessage(oldest.channel, oldest.id);
  }

  /**
   * Connected again: what was on its way when the connection went may have got through although nobody
   * said so. It is asked for by its id; what did not get through is not among the answers.
   */
  private askForUnsent(): void {
    if (!this.has('reply')) return;
    for (const [channel, items] of Object.entries(this.unsent())) {
      const ids = items.map((m) => m.id);
      while (ids.length > 0) this.send({ t: 'messages_get', channel, ids: ids.splice(0, 50) });
    }
  }

  /** The server has this message of ours: it is not offered to be sent again beside itself. */
  private gotThrough(channelId: string, id: string): void {
    const log = this.logs[channelId];
    if (log?.items.some((x) => x.id === id && waits(x))) log.items = log.items.filter((x) => x.id !== id);
  }

  /** Load the newest page of a channel if it has not been loaded yet. */
  ensureHistory(channelId: string): void {
    const existing = this.logs[channelId];
    if (existing && (existing.loaded || existing.loading)) return;
    if (!this.connected) return;
    // Not in it: the server would only refuse. Asked for once we are (`onHeld`).
    if (isEncrypted(channelId) && !(this.encHere.has(channelId) && this.enc.reads(channelId))) return;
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
    if (!log || !log.loaded || log.loading || !this.older(channelId)) return;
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
    this.logs[channelId] = { ...emptyLog(), items: this.unsentIn(channelId), loading: true };
    this.historyCursor.set(channelId, 'around');
    this.jumpTarget = id;
    this.send({ t: 'history', channel: channelId, around: id, limit: HISTORY_PAGE });
  }

  /** Back to the newest messages after a jump. */
  present(channelId: string): void {
    this.letGo(channelId);
    this.historyCursor.delete(channelId);
    this.ensureHistory(channelId);
  }

  sendMessage(channelId: string, content: string, fields: MetaFields = {}, instead?: string): void {
    const text = content.trim();
    if ((!text && !fields.files?.length) || !this.info || !this.me) return;
    const identity = this.hooks.identity();
    const id = ulid();
    const ts = Date.now();
    const meta = encodeMeta(this.has('mention') ? fields : { re: fields.re });
    const lim = this.info.limits;
    if (lim?.files_per_msg && (fields.files?.length ?? 0) > lim.files_per_msg) {
      throw new Error(tn('core.msg.filesPerMsg', lim.files_per_msg));
    }
    if (lim && meta !== undefined && new TextEncoder().encode(meta).length > lim.meta) {
      throw new Error(t('core.msg.metaTooBig'));
    }
    if (isEncrypted(channelId)) return this.sendEncrypted(channelId, id, text, meta, instead);
    const wire = this.sealed('msg', channelId, id, text, meta);
    const frame: ClientMsg = { t: 'send', channel: channelId, id, ts, content: wire?.content ?? text, sig: '' };
    const goes = wire ? wire.meta : meta;
    if (goes !== undefined) frame.meta = goes;
    const sig = (frame.sig = sign(
      identity,
      goes === undefined
        ? messagePayload(this.info.id, channelId, id, ts, frame.content)
        : messagePayloadV2(this.info.id, channelId, id, ts, goes, frame.content),
    ));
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
      ...(wire ? { seal: 'open' as const, wire } : {}),
    };
    this.makeRoom(instead);
    let log = this.logs[channelId];
    if (!log) {
      this.logs[channelId] = emptyLog();
      log = this.logs[channelId];
    }
    log.items.push(item);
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

  /** The same into an encrypted channel: it stands there at once, and goes when it is sealed. */
  private sendEncrypted(channel: string, id: string, text: string, meta: string | undefined, instead?: string): void {
    if (!this.me) return;
    if (!this.enc.reads(channel)) throw new Error(t('encrypted.notNow'));
    const ts = Date.now();
    this.makeRoom(instead);
    this.logs[channel] ??= emptyLog();
    const re = decodeMeta(meta).re;
    this.logs[channel].items.push({ seq: PENDING_SEQ, id, channel, author: this.me.id, content: text, meta, re, ts, at: ts, sig: '', pending: true, verified: true, seal: 'open', wire: { content: '' } });
    const item = () => this.logs[channel]?.items.find((m) => m.id === id && m.pending);
    const put = (wire: { content: string; meta: string }) => {
      const m = item();
      if (!m || !this.info) return false;
      const sig = sign(this.hooks.identity(), messagePayloadV2(this.info.id, channel, id, ts, wire.meta, wire.content));
      Object.assign(m, { wire, sig });
      const gone = this.send({ t: 'send', channel, id, ts, content: wire.content, meta: wire.meta, sig });
      const before = this.sendTimers.get(id);
      if (before) clearTimeout(before);
      if (gone) this.sendTimers.set(id, setTimeout(() => (this.sendTimers.delete(id), this.encWaits.get(id)?.done(), this.markFailed(id, t('core.conn.noResponse'))), SEND_TIMEOUT_MS));
      return gone;
    };
    const waiting = (waits: boolean) => {
      const m = item();
      if (m) m.waits = waits;
    };
    this.goOut(channel, 'message', id, meta, text, put, waiting).catch((e) => this.markFailed(id, e instanceof Error ? e.message : t('core.msg.sendingFailed')));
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
   * Photos go without where they were taken, as uploads do: what is measured, signed, sent and
   * shown here is what is left of them.
   */
  async sendEphemeral(channelId: string, content: string, files: { file: File; spoiler: boolean }[], ttl: number): Promise<void> {
    const text = content.trim();
    if ((!text && !files.length) || !this.info || !this.me) return;
    if (isEncrypted(channelId)) return this.ephEncrypted(channelId, text, files.length, ttl);
    const lim = this.info.limits;
    const most = lim?.eph_files ?? 0;
    const tooLarge = () => new Error(t('chat.eph.tooLarge', { size: formatBytes(most) }));
    // What is too large by itself is not read.
    if (files.some((f) => f.file.size > most)) throw tooLarge();
    if (lim?.files_per_msg && files.length > lim.files_per_msg) throw new Error(tn('core.msg.filesPerMsg', lim.files_per_msg));
    if (files.some((f) => f.file.size === 0)) throw new Error(t('core.file.empty'));
    const strip = this.hooks.stripLocation();
    const bytes = await Promise.all(
      files.map(async (f) => {
        const read = new Uint8Array(await f.file.arrayBuffer());
        return strip ? stripMetadata(read) : read;
      }),
    );
    if (bytes.reduce((a, b) => a + b.length, 0) > most) throw tooLarge();
    const listed: MetaFile[] = await Promise.all(
      files.map(async ({ file, spoiler }, i) => ({
        n: safeFileName(file.name),
        s: bytes[i].length,
        h: await sha256Hex(bytes[i] as BufferSource),
        m: sentType(file),
        ...(spoiler ? { sp: true as const } : {}),
      })),
    );
    if (new Set(listed.map((f) => f.h)).size < listed.length) throw new Error(t('chat.file.duplicate'));
    const meta = listed.length ? JSON.stringify({ files: listed }) : undefined;
    if (lim && meta !== undefined && new TextEncoder().encode(meta).length > lim.meta) throw new Error(t('core.msg.metaTooBig'));
    if (!this.connected) throw new Error(t('core.conn.notConnected'));

    const id = ulid();
    const ts = Date.now();
    const me = this.me.id;
    // In a sealed conversation everything of it is: the text, what its files are called, and they.
    const talk = this.talkOut(channelId);
    const goes = talk ? bytes.map((b, i) => talk.sealFile(me, id, i, b)) : bytes;
    if (talk && goes.reduce((a, b) => a + b.length, 0) > most && files.length) throw new Error(t('chat.eph.tooLarge', { size: formatBytes(most) }));
    const words = talk ? talk.seal('eph', me, id, meta ?? '', text) : text;
    if (words === null) throw new Error(t('chat.message.tooLong'));
    const outer = talk ? outerFiles(await Promise.all(goes.map(async (b) => ({ s: b.length, h: await sha256Hex(b as BufferSource) })))) : meta;
    const sig = sign(this.hooks.identity(), ephemeralPayload(this.info.id, channelId, id, ts, ttl, outer ?? '', words));
    this.ephAdd({
      id,
      channel: channelId,
      author: this.me.id,
      content: text,
      at: ts,
      until: ts + ttl * 1000,
      // What we send, we can see: the type comes from the bytes, as for every file shown.
      files: listed.map((f, i) => ({ ...f, got: 0, url: URL.createObjectURL(new Blob([bytes[i] as BlobPart], { type: heldType(bytes[i], f) })) })),
      ...(talk ? { seal: 'open' as const } : {}),
      mine: true,
      sending: true,
    });
    const item = this.ephFind(id)!;
    try {
      const frame: ClientMsg = { t: 'eph', channel: channelId, id, ts, ttl, content: words, sig };
      if (outer !== undefined) frame.meta = outer;
      const sent = this.send(frame) ? await this.ephWait(id, SEND_TIMEOUT_MS) : null;
      if (!sent) throw new Error(t('core.conn.notConnected'));
      item.to = sent.to;
      if (!sent.relay) return;
      const piece = Math.min(lim?.eph_piece || EPH_PIECE_MAX, EPH_PIECE_MAX);
      for (const [i, data] of goes.entries()) {
        for (let at = 0; at < data.length; at += piece) {
          if (!item.sending) return;
          const chunk = data.subarray(at, at + piece);
          if (!this.send({ t: 'eph_piece', id, file: i, at, data: toBase64(chunk) })) throw new Error(t('core.conn.brokeOff'));
          await this.ephWait(id, EPH_ACK_MS);
          item.files[i].got = Math.min(at + chunk.length, item.files[i].s);
        }
      }
    } catch (e) {
      if (item.sending) item.failed = e instanceof Error ? e.message : t('core.msg.sendingFailed');
    } finally {
      item.sending = false;
      this.ephWaits.delete(id);
    }
  }

  /** An ephemeral message into an encrypted channel, sealed with the key that goes with its epoch. */
  private async ephEncrypted(channel: string, text: string, files: number, ttl: number): Promise<void> {
    if (files) throw new Error(t('encrypted.noFiles'));
    if (!this.enc.reads(channel) || !this.me) throw new Error(t('encrypted.notNow'));
    const id = ulid();
    const now = Date.now();
    this.ephAdd({ id, channel, author: this.me.id, content: text, at: now, until: now + ttl * 1000, files: [], seal: 'open', mine: true, sending: true });
    const item = this.ephFind(id)!;
    const put = (wire: { content: string; meta: string }) => {
      if (!this.info || !this.ephFind(id)) return false;
      const ts = Date.now();
      const sig = sign(this.hooks.identity(), ephemeralPayload(this.info.id, channel, id, ts, ttl, wire.meta, wire.content));
      void this.ephWait(id, SEND_TIMEOUT_MS).then(
        (v) => {
          if (v) item.to = v.to;
          this.encWaits.get(id)?.done();
        },
        (e: Error) => {
          if (e.message === STALE) return;
          item.failed = e.message;
          this.encWaits.get(id)?.done();
        },
      );
      return this.send({ t: 'eph', channel, id, ts, ttl, content: wire.content, meta: wire.meta, sig });
    };
    try {
      await this.goOut(channel, 'ephemeral', id, undefined, text, put, () => {});
    } catch (e) {
      item.failed = e instanceof Error ? e.message : t('core.msg.sendingFailed');
    } finally {
      item.sending = false;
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
    this.ephSealed.delete(item.id);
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

  /** Forgets one shown message for the next: the first to run out of the author with the most, so that nobody's flood costs the others theirs. */
  private ephForget(): void {
    const of = new Map<string, number>();
    const authorOf = (key: string) => key.slice(0, key.indexOf(' '));
    for (const key of this.ephSeen.keys()) of.set(authorOf(key), (of.get(authorOf(key)) ?? 0) + 1);
    const [most] = [...of].reduce((a, b) => (b[1] > a[1] ? b : a));
    const theirs = [...this.ephSeen].filter(([key]) => authorOf(key) === most);
    this.ephSeen.delete(theirs.reduce((a, b) => (b[1] < a[1] ? b : a))[0]);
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
    if (e.meta !== undefined && typeof e.meta !== 'string') return;
    const sealed = isSealed(e.meta) || isEncrypted(e.channel);
    if (e.content.length > (sealed ? MAX_SEALED_LEN : MAX_CONTENT_LEN * 2)) return;
    const plain = sealed ? [] : parseEphFiles(e.meta);
    if (!plain || (!sealed && !e.content.trim() && !plain.length)) return;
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
      if (this.ephSeen.size >= EPH_SEEN_MAX) this.ephForget();
    }
    const held = Object.values(this.ephemeral).flat();
    if (held.length >= EPH_ITEMS_MAX || held.filter((x) => x.author === e.author && !x.mine).length >= EPH_AUTHOR_MAX) return;

    const inside = sealed ? this.openEph(e) : { content: e.content, files: plain, seal: undefined };
    const { content, files, seal } = inside;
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
      content,
      ...(seal ? { seal } : {}),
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
    } else this.ephSealed.delete(e.id);
    if (this.channel(e.channel)) return this.ephArrived(e);
    // From someone we have no conversation with yet: it is ours if its id says so.
    const id = dmChannelId(info.id, this.me.id, e.author);
    if (id !== e.channel || mine) return this.dismissEphemeral(e.id);
    if (!this.channel(id)) {
      if (!this.roomFor('dm') || !this.meet(id, e.author)) return this.dismissEphemeral(e.id);
      this.channels.push(dmChannel({ channel: id, peer: e.author, last_seq: 0, read_seq: 0 }));
    }
    this.ephArrived(e);
  }

  /** A sealed one whose signature held, opened; what of it does not fit together does not open at all. */
  private openEph(e: Ephemeral): { content: string; files: MetaFile[]; seal: Seal } {
    const shut = { content: '', files: [], seal: 'shut' as const };
    if (isEncrypted(e.channel)) {
      const inside = this.encEph.get(e);
      return inside?.seal === 'open' ? { content: inside.content, files: [], seal: 'open' } : shut;
    }
    const peer = this.peerIn(e.channel, e.author);
    const talk = peer === null ? null : this.talkWith(peer);
    const inside = talk?.open('eph', e.author, e.id, e.content);
    const outer = readOuterFiles(e.meta);
    const files = inside ? parseEphFiles(inside.meta || undefined) : null;
    if (!talk || !inside || !outer || !files || outer.length !== files.length) return shut;
    if (files.some((f, i) => sealedFileLen(f.s) !== outer[i].s) || (!files.length && blank(inside.text))) return shut;
    this.sealSeen(e.channel, e.author);
    if (files.length) this.ephSealed.set(e.id, { talk, files: outer });
    return { content: inside.text, files, seal: 'open' };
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
    // What arrives of a sealed file is a little more than the file.
    const size = this.ephSealed.get(msg.id)?.files[msg.file]?.s ?? f.s;
    const have = parts.reduce((a, b) => a + b.length, 0);
    if (msg.at !== have || bytes.length === 0 || have + bytes.length > size) {
      return this.ephBroken(item, msg.file, t('chat.eph.damaged'));
    }
    parts.push(bytes);
    f.got = Math.min(have + bytes.length, f.s);
    if (have + bytes.length === size) void this.ephWhole(item, msg.file);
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
    const came = new Uint8Array(await new Blob(parts[file] as BlobPart[]).arrayBuffer());
    const sealed = this.ephSealed.get(item.id);
    // Of a sealed one what arrived is what was signed, and what is inside is what was listed there.
    const inside = !sealed ? came : (await sha256Hex(came)) === sealed.files[file].h ? sealed.talk.openFile(item.author, item.id, file, f.s, came) : null;
    const bytes = inside ?? new Uint8Array();
    const hash = inside ? await sha256Hex(bytes) : '';
    // Dismissed or gone meanwhile: nothing to show it in.
    if (this.ephParts.get(item.id) !== parts || f.url || f.error) return;
    parts[file] = [];
    this.ephHeld -= f.s;
    if (hash !== f.h) {
      f.error = t('core.file.notSigned');
      return;
    }
    f.url = URL.createObjectURL(new Blob([bytes], { type: heldType(bytes, f) }));
    this.ephKept += f.s;
    if (item.files.every((x) => x.url || x.error)) {
      this.ephParts.delete(item.id);
      this.ephSealed.delete(item.id);
    }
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
    let res = await fetch(this.fileUrl(hash, name)).catch(() => null);
    // A server that is slowing down our downloads (429) is asked again a little later, a few
    // times, as the native client does: many pictures at once are otherwise shown as broken.
    // How long to wait is the server's word, but only from one to five seconds.
    for (let slowed = 0; res?.status === 429 && slowed < SLOWED; slowed++) {
      const after = Number(res.headers.get('retry-after'));
      const wait = Number.isFinite(after) ? Math.min(Math.max(after, 1), 5) : 1;
      await new Promise((r) => setTimeout(r, wait * 1000));
      res = await fetch(this.fileUrl(hash, name)).catch(() => null);
    }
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
   * address: under the type it is played as (`playedType`), which a player needs and which makes no
   * page of it.
   */
  async checkedMedia(hash: string, name: string, type: string): Promise<string> {
    return URL.createObjectURL(await this.checkedBlob(hash, name, CHECKED_MAX, mediaType(type) ?? undefined));
  }

  /** The files a message shows: what its signed `meta` lists, joined by hash with what the server still holds. */
  filesOf(m: UiMessage): ShownFile[] {
    const { files: listed = [], ttl } = decodeMeta(m.meta);
    // Counted by the server from when the message reached it; ours has not yet.
    const ends = ttl && !m.pending ? m.at + ttl * 1000 : undefined;
    // The server's list is not signed either; a broken one must not stop the channel from showing.
    const refs = Array.isArray(m.files) ? m.files : [];
    return listed.map((f) => {
      const ref = refs.find((r) => r?.h === f.h);
      // Shown and saved under the name its author signed. The server's name for it is not signed:
      // it stands beside the other where it differs, as the server's.
      if (ref) return { ...f, id: ref.id, name: f.n, filed: filedAs(f.n, ref.n), gone: false, ends };
      // Our own message waits for the server's answer, which carries the refs.
      return { ...f, name: f.n, gone: !m.pending, ends };
    });
  }

  /** Asks for the files of a channel (`''`: of all) for the open browser; they arrive in `fileEntries`. */
  loadFiles(channelId: string): void {
    this.filesOpen = true;
    this.send({ t: 'files_list', channel: channelId });
  }

  /** The browser closed: its lists are let go of and no longer kept current. */
  forgetFiles(): void {
    this.filesOpen = false;
    if (this.allFilesSoon) clearTimeout(this.allFilesSoon);
    this.allFilesSoon = null;
    this.fileEntries = {};
  }

  /** Keeps a list we already hold current. */
  private refreshFiles(channelId: string): void {
    if (channelId in this.fileEntries) this.loadFiles(channelId);
    this.refreshAllFiles();
  }

  /** The same for the list of all channels, asked for once a second at most: any channel changes it. */
  private refreshAllFiles(): void {
    if (!('' in this.fileEntries) || this.allFilesSoon) return;
    this.allFilesSoon = setTimeout(() => {
      this.allFilesSoon = null;
      if ('' in this.fileEntries && this.allFiles) this.loadFiles('');
    }, 1000);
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
    // A file goes up as it is: not into a conversation, whatever the server calls it by now.
    if (isEncrypted(channelId)) throw new Error(t('encrypted.noFiles'));
    this.pins.look();
    if (!this.isRoom(channelId)) throw new Error(t('chat.sealed.doubt'));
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
    const out: MetaFile = { h, n: safeFileName(file.name), s: bytes.length, m: sentType(file) };
    if (thumb) Object.assign(out, { w: thumb.w, ht: thumb.h, t: thumbHash });
    if (opts.spoiler) out.sp = true;
    return out;
  }

  retryMessage(channelId: string, id: string): void {
    const log = this.logs[channelId];
    const idx = log?.items.findIndex((x) => x.id === id) ?? -1;
    if (!log || idx < 0) return;
    // Taken out once it went: what is refused here stays where it can be tried again.
    const old = log.items[idx];
    // What was sealed once does not go out in the clear, whatever became of the conversation.
    if (old.seal && !this.seals(channelId)) throw new Error(t('chat.message.notSent'));
    this.sendMessage(channelId, old.content, decodeMeta(old.meta), id);
    this.discardMessage(channelId, id);
  }

  /** Replace the text of one of our own messages. */
  editMessage(m: UiMessage, content: string): void {
    const text = content.trim();
    if (!text || !this.info || text === m.content) return;
    const ts = Date.now();
    if (isEncrypted(m.channel)) {
      const { id, channel } = m;
      if (m.seal !== 'open' || !m.written) throw new Error(t('encrypted.noEdit'));
      const put = (wire: { content: string; meta: string }) => {
        if (!this.info) return false;
        const sig = sign(this.hooks.identity(), editPayload(this.info.id, channel, id, ts, wire.meta, wire.content));
        this.edits.set(id, text);
        return this.send({ t: 'edit', channel, id, ts, content: wire.content, meta: wire.meta, sig });
      };
      this.goOut(channel, { edit: { of: $state.snapshot(m.written) } }, id, m.meta, text, put, () => {}).catch((e) => {
        // Back to where it was typed, with the reason.
        this.edits.delete(id);
        this.editRefused = { channel, id, content: text };
        this.notice = e instanceof Error ? e.message : t('chat.message.notSent');
      });
      return;
    }
    // Sealed also where the message was not: nothing goes back into the clear.
    const { content: goes, meta } = this.sealed('edit', m.channel, m.id, text, m.meta) ?? { content: text, meta: m.meta };
    const sig = sign(this.hooks.identity(), editPayload(this.info.id, m.channel, m.id, ts, meta ?? '', goes));
    const frame: ClientMsg = { t: 'edit', channel: m.channel, id: m.id, ts, content: goes, sig };
    if (meta !== undefined) frame.meta = meta;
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
  private signed(serverId: string, m: Heard): boolean {
    const came = m.wire ? { ...m, ...m.wire } : m;
    const holds = signedBy(m.author, signedText.message(serverId, came), m.edit ? m.edit.sig : m.sig);
    if (holds && m.seal === 'open') this.sealSeen(m.channel, m.author);
    return holds;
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
      this.previews[m.id] = this.signed(serverId, m) ? { author: m.author, content: m.content, meta: m.meta, seal: m.seal, why: m.why } : 'unsigned';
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
   * Not whom nothing is written to in the clear any more (`schatter.sealed.<id>`): a server joined
   * again does not get to begin again.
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
    delete this.mentionsMore[channelId];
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
    this.encLeft = null;
    if (ch?.kind !== 'dm') this.lastText = channelId;
    // Asked for on a press: some browsers put the question to the person.
    if (this.enc.reads(channelId)) void navigator.storage?.persist?.();
    this.ensureHistory(channelId);
    if (this.hooks.isViewing(this, channelId)) this.markRead(channelId);
  }

  setName(name: string): void {
    this.send({ t: 'set_name', name });
  }

  /** `picture` is a `data:` URL, or null to remove the picture. */
  setAvatar(picture: string | null): void {
    // A bot has no picture of its own.
    if (this.has('avatar') && !(picture && (this.isGuest || this.me?.bot))) this.send({ t: 'set_avatar', data: picture?.split(',')[1] });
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

  loadPresence(user: string): void {
    // How others are connected is not told to a guest.
    if (this.isGuest && user !== this.me?.id) return;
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
    const signed = this.signAct(action);
    return signed && this.send({ t: 'act', ...signed }) ? signed.id : null;
  }

  private signAct(action: Action): Omit<SignedAct, 'user'> | null {
    if (!this.info) return null;
    const id = ulid();
    const ts = Date.now();
    const act = JSON.stringify(action);
    return { id, ts, act, sig: sign(this.hooks.identity(), actPayload(this.info.id, id, ts, act)) };
  }

  /** `view`: who sees it from the start, where the server knows guest mode; without it, the default. */
  createChannel(name: string, kind: ChannelKind, view?: string[] | null): void {
    this.act({ k: 'channel_create', name, kind, ...(view?.length ? { view } : {}) }, { t: 'channel_create', name, kind });
  }

  /** Guest mode on or off. Going on, it can make the guests there are members, and open a lobby. */
  setGuests(on: boolean, opts: { promote?: boolean; lobby?: string } = {}): void {
    if (!this.canSwitchGuests) return;
    const action: Action = { k: 'guests', on };
    if (on && opts.promote) action.promote = true;
    if (on && opts.lobby) action.lobby = opts.lobby;
    this.act(action);
  }

  /** Our conversation with someone here, if there is one. */
  dmWith(user: string): Channel | undefined {
    return this.channels.find((c) => c.kind === 'dm' && c.peer === user);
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

  setBot(user: string, on: boolean): void {
    this.act({ k: 'bot', user, on });
  }

  voiceMute(user: string, on: boolean): void {
    this.act({ k: 'voice_mute', user, on });
  }

  voiceKick(user: string): void {
    this.act({ k: 'voice_kick', user });
  }

  revokeInvite(code: string): void {
    // A link that lets nobody in is not handed out again (`madeInvite`).
    for (const [options, made] of this.invitesMade) if (made.code === code) this.invitesMade.delete(options);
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
    const existing = this.dmWith(user);
    if (existing) {
      this.select(existing.id);
      return;
    }
    if (!this.canReach(user) || !this.info || !this.me) return;
    // Whoever asks for it knows whose it is, whatever the server answers with. Where no more can be
    // known it is not asked for: it could not be shown.
    if (user !== this.me.id && (!this.roomFor('dm') || !this.meet(dmChannelId(this.info.id, this.me.id, user), user))) {
      this.notice = t('sidebar.dm.full');
      return;
    }
    this.pendingDm = user;
    this.send({ t: 'dm_open', user });
  }

  /** Pokes that reached us and are not dismissed yet, newest last. */
  pokes = $state<Poke[]>([]);
  private pokesSeen = new Set<string>();
  /** Pokes on their way, by id: whom they are for. */
  private pokesSent = new Map<string, string>();

  /** Asks `user` for their attention, with a line that may be empty. */
  poke(user: string, text: string): void {
    if (!this.info || !this.has('poke') || !this.canReach(user)) return;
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
        member: this.has('guests') ? t('core.acl.guestsUp') : t('core.acl.everyone'),
        regular: t('core.acl.membersUp'),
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
