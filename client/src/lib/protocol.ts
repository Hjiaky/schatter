// Wire protocol v1 — mirrors server/src/proto.rs.

export type ChannelKind = 'text' | 'voice';
export type Role = 'member' | 'admin' | 'owner';

export interface ServerInfo {
  id: string;
  name: string;
  open: boolean;
  version: string;
  /** What the server can do beyond protocol v1. Absent on older servers. */
  features?: string[];
  limits?: { content: number; meta: number; name: number; channel_name: number };
}

export interface Member {
  id: string;
  name: string;
  role: Role;
  online: boolean;
  /** Set in the `member` frame that says someone is no longer a member. */
  gone?: boolean;
}

/** The name behind an id that is not in the member list. */
export interface MemberName {
  id: string;
  name: string;
  gone?: boolean;
}

/** What an `act` frame can state. Sent as compact JSON, signed as sent. */
export type Action =
  | { k: 'leave' }
  | { k: 'role'; user: string; role: Role }
  | { k: 'invite_create'; max_uses?: number; expires_in?: number }
  | { k: 'channel_create'; name: string; kind: ChannelKind }
  | { k: 'channel_delete'; id: string }
  | { k: 'server_update'; name?: string };

export interface Channel {
  id: string;
  name: string;
  kind: ChannelKind;
  position: number;
  last_seq: number;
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
}

export interface VoiceState {
  user: string;
  channel: string | null;
  muted: boolean;
  deafened: boolean;
  /** Whether the user is sharing their screen in this channel. */
  screen: boolean;
}

/** Mids of the m-lines in a `voice_offer` that wait for our screen capture. */
export interface ScreenSlots {
  video: string;
  audio?: string;
}

export type ClientMsg =
  | { t: 'hello'; nonce: string }
  | { t: 'auth'; user: string; sig: string; name: string; host: string; invite?: string; claim?: string }
  | { t: 'send'; channel: string; id: string; ts: number; content: string; meta?: string; sig: string }
  | { t: 'act'; id: string; ts: number; act: string; sig: string }
  | { t: 'members_get'; ids: string[] }
  | { t: 'history'; channel: string; before?: number; limit?: number }
  | { t: 'set_name'; name: string }
  | { t: 'channel_create'; name: string; kind: ChannelKind }
  | { t: 'channel_delete'; id: string }
  | { t: 'server_rename'; name: string }
  | { t: 'invite_create'; max_uses?: number; expires_in?: number }
  | { t: 'set_role'; user: string; role: Role }
  | { t: 'voice_join'; channel: string; sdp: string }
  | { t: 'voice_sdp'; sdp: string }
  | { t: 'voice_leave' }
  | { t: 'voice_state'; muted: boolean; deafened: boolean }
  | { t: 'screen_start'; audio: boolean }
  | { t: 'screen_stop' }
  | { t: 'screen_watch'; user: string; watch: boolean };

export type ServerMsg =
  | { t: 'challenge'; v: number; server: ServerInfo; nonce: string; sig: string }
  | { t: 'ready'; me: Member; server: ServerInfo; channels: Channel[]; members: Member[]; voice: VoiceState[] }
  | { t: 'error'; code: string; message: string; ref?: string }
  | { t: 'message'; m: Message }
  | { t: 'history'; channel: string; messages: Message[]; more: boolean }
  | { t: 'member'; member: Member }
  | { t: 'channel'; channel: Channel }
  | { t: 'channel_deleted'; id: string }
  | { t: 'server'; server: ServerInfo }
  | { t: 'invite'; code: string }
  | { t: 'acted'; id: string }
  | { t: 'members'; members: MemberName[] }
  | { t: 'voice_state'; state: VoiceState }
  | { t: 'voice_answer'; sdp: string }
  | { t: 'voice_offer'; sdp: string; screen?: ScreenSlots }
  | { t: 'voice_closed'; reason: string };

export const PROTOCOL_VERSION = 1;
export const MAX_NAME_LEN = 32;
export const MAX_CHANNEL_NAME_LEN = 48;
export const MAX_CONTENT_LEN = 4000;
export const HISTORY_PAGE = 50;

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

export const actPayload = (serverId: string, actId: string, ts: number, act: string) =>
  `schatter-act-v1\n${serverId}\n${actId}\n${ts}\n${act}`;
