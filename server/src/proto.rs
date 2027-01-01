//! Wire protocol (v1): JSON text frames over a WebSocket at `/ws`.
//!
//! Every frame is an object tagged by `t`. See `docs/ARCHITECTURE.md` for the
//! handshake and the exact byte strings that are signed.

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::layers::{Layer, Layers};

pub use schatter_proto::{
    DM_ENC, MAX_COMMAND_LEN, MAX_COMMANDS, MAX_SCREEN_TITLE, MAX_TIME_MS, PROTOCOL_VERSION,
};

pub const MAX_NAME_LEN: usize = 32;
pub const MAX_CHANNEL_NAME_LEN: usize = 48;
pub const MAX_SERVER_NAME_LEN: usize = 48;
pub const MAX_CONTENT_LEN: usize = 4000;
pub const HISTORY_PAGE: u32 = 50;
/// Longest `meta` of a message and `act` of an action, in bytes.
pub const MAX_META_LEN: usize = 4096;
pub const MAX_MEMBERS_GET: usize = 50;
/// Largest avatar or server picture, in bytes of the file.
pub const MAX_AVATAR_LEN: usize = 256 * 1024;
/// Largest width and height such a picture may claim.
pub const MAX_AVATAR_SIDE: u32 = 1024;
/// Largest picture behind the top of a member's card (feature `card`), in
/// bytes of the file. No larger than an avatar, so that the largest frame
/// stays what it was.
pub const MAX_CARD_LEN: usize = MAX_AVATAR_LEN;
/// Largest width and height such a picture may claim. It is a wide band:
/// between twice and four times as wide as it is high.
pub const MAX_CARD_WIDTH: u32 = 1536;
pub const MAX_CARD_HEIGHT: u32 = 512;
/// Most sounds the server's soundboard holds, and most buttons of their own
/// a role can be given.
pub const MAX_SOUNDS: usize = 48;
pub const MAX_SOUND_SLOTS: u32 = 64;
/// Largest WebSocket message: an avatar in base64 inside its frame.
pub const MAX_FRAME_LEN: usize = MAX_AVATAR_LEN / 3 * 4 + 4096;

/// What this server can do beyond protocol version 1. A client offers a
/// feature only if the server lists it, so one client works with servers of
/// any age. One tag per capability that ships by itself.
///
/// Some are listed only some of the time: `table` while tables are on (an
/// admin's setting, `--no-tables` the operator's), and `table_switch`
/// unless the operator keeps tables off, since only then can the `tables`
/// action switch anything; `cases` while cases are on (the owner's
/// setting), next to `cases_switch`, which says that this server has
/// cases to switch. `case_craft` is listed with it, cases on or off: a
/// client says why it cannot be done then, rather than not offer it. And
/// `mls`, encrypted channels, only where the operator tries them out
/// (`--trial-encrypted-channels`).
pub const FEATURES: &[&str] = &[
    "msg2",
    "act",
    "mod",
    "edit",
    "reply",
    "react",
    "read",
    "mention",
    "acl",
    "dm",
    "presence",
    "avatar",
    "sound",
    "files",
    "codecs",
    "archive",
    "eph",
    "poke",
    "table",
    "table_switch",
    "voice_text",
    "card",
    "cases",
    "cases_switch",
    "case_craft",
    "regular",
    "screen_title",
    "guests",
    "files_all",
    "bot",
    "files_ttl",
    "camera",
    "dm_enc",
    "simulcast",
    "call",
    "mls",
];

pub const MAX_TOPIC_LEN: usize = 200;
/// Entries one access list can hold.
pub const MAX_ACL_SUBJECTS: usize = 100;
/// Encrypted channels a server can have, and ids of such that it remembers,
/// those of deleted ones among them: an id is never taken twice.
pub const MAX_ENC_CHANNELS: usize = 50;
pub const MAX_ENC_IDS: usize = 10_000;
/// Longest `act` that says who is in an encrypted channel, in bytes: the
/// list names each person, and a hundred of them do not fit
/// [`MAX_META_LEN`].
pub const MAX_ENC_ACT_LEN: usize = 8192;

/// Members one message can ping by name.
pub const MAX_MENTIONS: usize = 20;

pub const MAX_MESSAGES_GET: usize = 50;
/// Different emoji one message can carry as reactions.
pub const MAX_REACTION_EMOJI: usize = 20;

/// People one member can block.
pub const MAX_BLOCKS: usize = 1000;
/// Conversations one member is part of that nothing was ever written in.
/// Opening one more lets the oldest of them go.
pub const MAX_EMPTY_DMS: usize = 100;
/// Invites that still work which one person can have made: a member where
/// members may invite, and a moderator or above.
pub const MAX_INVITES_PER_MEMBER: usize = 50;
pub const MAX_INVITES_PER_MOD: usize = 1000;
/// People in one voice channel. Everyone hears everyone through the
/// server, and each coming and going costs all the others a track.
pub const MAX_VOICE_MEMBERS: usize = 50;
/// Screens and cameras one person watches at once. Each takes lines in
/// their voice connection, which has room for so many (`voice.rs`,
/// `MAX_LINES`): with everyone in a full channel to hear, these to see and
/// a screen and a camera of one's own, a new connection stays below where
/// it would have to start over.
pub const MAX_WATCHED: usize = 9;

/// A picture that moves, of someone in a voice channel. (Their voice is
/// always there, a video only for who asks to watch it.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Video {
    Screen,
    Camera,
}

/// Channels and groups a server can have. Both are listed whole in every
/// `ready`.
pub const MAX_CHANNELS: usize = 500;
pub const MAX_GROUPS: usize = 250;
/// Groups one member can be in. `ready` lists every member with theirs.
pub const MAX_GROUPS_PER_MEMBER: usize = 50;
/// Bytes of a member's daily text allowance that a stored row counts as,
/// whatever is in it: a message, each person it pings, a reaction, an
/// entry in the audit log. A message of one letter takes about this much
/// room with its signature and its place in the indexes.
pub const ROW_COST: usize = 250;

/// Entries in the list of invites and in the list of bans. Both go out as
/// one frame, which has to stay far below what a connection may have queued.
pub const MAX_LIST: usize = 1000;

/// Reactions in one answer to `reactions_get` (fix-05, R02-4). Each takes
/// about 260 bytes, so the answer stays far below what a connection may
/// have queued, however many reacted.
pub const MAX_REACTIONS_LISTED: usize = 2000;

/// Longest timeout a moderator can give, in milliseconds.
pub const MAX_TIMEOUT_MS: i64 = 28 * 24 * 3600 * 1000;
/// How far past that the end of a timeout may lie: it is named by the
/// moderator's clock, which may run ahead of the server's.
pub const TIMEOUT_SLACK_MS: i64 = 3600 * 1000;
pub const MAX_REASON_LEN: usize = 200;
/// Characters of the line a poke may carry.
pub const MAX_POKE_LEN: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    Text,
    Voice,
    /// A conversation between two members. Never listed among the
    /// channels; see [`Dm`].
    Dm,
}

impl ChannelKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ChannelKind::Text => "text",
            ChannelKind::Voice => "voice",
            ChannelKind::Dm => "dm",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "text" => Some(ChannelKind::Text),
            "voice" => Some(ChannelKind::Voice),
            "dm" => Some(ChannelKind::Dm),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// A guest: anyone who joined. Listed folded away at the bottom.
    Member,
    /// "Mitglied": given by a moderator; earns cases.
    Regular,
    Mod,
    Admin,
    Owner,
}

impl Role {
    pub const ALL: [Role; 5] = [
        Role::Member,
        Role::Regular,
        Role::Mod,
        Role::Admin,
        Role::Owner,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Role::Member => "member",
            Role::Regular => "regular",
            Role::Mod => "mod",
            Role::Admin => "admin",
            Role::Owner => "owner",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "member" => Some(Role::Member),
            "regular" => Some(Role::Regular),
            "mod" => Some(Role::Mod),
            "admin" => Some(Role::Admin),
            "owner" => Some(Role::Owner),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ServerInfo {
    /// Hex Ed25519 public key of the server.
    pub id: String,
    pub name: String,
    /// Whether anyone may join without an invite.
    pub open: bool,
    pub version: &'static str,
    /// Which build of the web client this binary serves; absent without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    pub features: Vec<&'static str>,
    pub limits: Limits,
    /// Whether every member may create invites, not only moderators.
    pub member_invites: bool,
    /// Whether guest mode is on: a `member` is a guest, who sees only what
    /// is open to guests. Absent where the feature is not listed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guests: Option<bool>,
    /// The server's picture: `/api/avatar/{icon}`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Desktop app packages this server hands out (`desktop.rs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desktop: Option<serde_json::Value>,
    /// The native client's packages, the same way.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native: Option<serde_json::Value>,
}

/// Limits a client has to respect, sent instead of compiled into it.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Limits {
    /// Characters in a message.
    pub content: usize,
    /// Bytes of a message's `meta` and of an action.
    pub meta: usize,
    pub name: usize,
    pub channel_name: usize,
    /// Characters in the server's name.
    pub server_name: usize,
    /// Characters in a channel's topic.
    pub topic: usize,
    /// Characters in the reason given with a timeout, a kick or a ban.
    pub reason: usize,
    /// Bytes of an avatar file.
    pub avatar: usize,
    /// Pixels of its longer side.
    pub avatar_side: u32,
    /// Bytes of one uploaded file; 0 when this server takes no uploads.
    pub upload: u64,
    /// Bytes of one piece of an upload.
    pub upload_chunk: usize,
    /// Files one message can carry.
    pub files_per_msg: usize,
    /// Mbit/s the server passes on of one screen share; what is sent beyond
    /// that is dropped.
    pub screen_mbit: u32,
    /// The same of one camera, in kbit/s.
    pub camera_kbit: u32,
    /// Bytes of a camera's still, and pixels of its longer side.
    pub still: usize,
    pub still_side: u32,
    /// Seconds between two stills of one camera at least, over time.
    pub still_every: u32,
    /// Screens and cameras one can watch at once.
    pub watched: usize,
    /// Bytes all files of one ephemeral message may have together.
    pub eph_files: u64,
    /// Bytes of one piece of such a file, before base64.
    pub eph_piece: usize,
    /// Bytes of the picture behind a card, and the most pixels it is wide
    /// and high. It is at least twice and at most four times as wide as
    /// it is high.
    pub card: usize,
    pub card_width: u32,
    pub card_height: u32,
    /// Unopened cases and items one member holds at most.
    pub cases: u32,
    pub items: usize,
    /// Minutes of counted time in voice that give a case, and the cases a
    /// UTC day gives at most.
    pub case_minutes: u32,
    pub cases_daily: u32,
    /// Cases the owner gives with one action at most.
    pub case_gift: u32,
    /// Items of one tier that are fused into one of the next (feature
    /// `case_craft`): exactly so many.
    pub case_craft: usize,
    /// Commands one message of a bot offers at most, and the characters of
    /// one.
    pub commands: usize,
    pub command: usize,
}

/// Small enough to pass a proxy that limits bodies to 1 MB.
pub const UPLOAD_CHUNK: usize = 512 * 1024;
pub const FILES_PER_MSG: usize = 10;
/// How long the files of a message may be kept where its author wants them
/// gone again (`meta.ttl`, in seconds): a minute to thirty days.
pub const FILES_TTL: std::ops::RangeInclusive<i64> = 60..=30 * 86_400;

pub fn limits(cfg: &Config) -> Limits {
    Limits {
        content: MAX_CONTENT_LEN,
        meta: MAX_META_LEN,
        name: MAX_NAME_LEN,
        channel_name: MAX_CHANNEL_NAME_LEN,
        server_name: MAX_SERVER_NAME_LEN,
        topic: MAX_TOPIC_LEN,
        reason: MAX_REASON_LEN,
        avatar: MAX_AVATAR_LEN,
        avatar_side: MAX_AVATAR_SIDE,
        upload: if cfg.no_uploads {
            0
        } else {
            cfg.max_upload_mb.saturating_mul(1_000_000)
        },
        upload_chunk: UPLOAD_CHUNK,
        files_per_msg: FILES_PER_MSG,
        screen_mbit: cfg.screen_max_mbit.max(1),
        camera_kbit: cfg.camera_kbit(),
        still: schatter_proto::MAX_STILL_LEN,
        still_side: schatter_proto::MAX_STILL_SIDE,
        still_every: crate::budget::STILL_EVERY_SECS,
        watched: MAX_WATCHED,
        eph_files: crate::ephemeral::MAX_BYTES,
        eph_piece: crate::ephemeral::PIECE,
        card: MAX_CARD_LEN,
        card_width: MAX_CARD_WIDTH,
        card_height: MAX_CARD_HEIGHT,
        cases: crate::cases::MAX_CASES,
        items: crate::cases::MAX_ITEMS,
        case_minutes: (crate::cases::CASE_MS / 60_000) as u32,
        cases_daily: crate::cases::DAILY_CASES,
        case_gift: crate::cases::MAX_GIFT,
        case_craft: crate::cases::CRAFT,
        commands: MAX_COMMANDS,
        command: MAX_COMMAND_LEN,
    }
}

/// An ephemeral message on its way through.
#[derive(Debug, Clone, Serialize)]
pub struct Ephemeral {
    pub id: String,
    pub channel: String,
    pub author: String,
    /// Author's clock (unix ms) and how many seconds they want it shown.
    pub ts: i64,
    pub ttl: u32,
    pub content: String,
    /// Its files, as compact JSON; see [`crate::auth::ephemeral_payload`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<String>,
    pub sig: String,
    /// Server receive time (unix ms).
    pub at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Member {
    /// Hex Ed25519 public key of the user.
    pub id: String,
    pub name: String,
    pub role: Role,
    pub online: bool,
    /// Set in the `member` frame that says someone is no longer a member.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
    /// A program, not a person: an admin said so (feature `bot`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bot: bool,
    /// Timed out until then (unix ms): may read, may not take part.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub muted_until: Option<i64>,
    /// `seq` of the newest message there was when they joined. To a guest,
    /// what is not after it does not exist. Never sent.
    #[serde(skip)]
    pub join_seq: i64,
    /// Ids of the groups the member is in.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<String>,
    /// Their picture: `/api/avatar/{avatar}`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    /// The picture they uploaded for the top of their card:
    /// `/api/avatar/{card}`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    /// The item they wear on their card. With `card` as well, a client
    /// shows the uploaded picture; the server says both.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skin: Option<Skin>,
    /// Their statement that they have a client that opens sealed messages
    /// (feature `dm_enc`), as they signed it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dm_key: Option<DmKey>,
}

/// `sig` is the member's over [`crate::auth::dm_key_payload`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DmKey {
    pub enc: u32,
    pub ts: i64,
    pub sig: String,
}

/// What an item looks like, as far as the server knows: nothing. The
/// client draws it from these three (`client/src/lib/skin.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Skin {
    /// Its rank, 0 (the commonest) to 4. What a tier is called is the
    /// client's business.
    pub tier: u32,
    pub seed: u32,
    /// 0 to 1000, in per mille.
    pub heat: u32,
}

/// An item a member got out of a case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Item {
    pub id: String,
    pub tier: u32,
    pub seed: u32,
    pub heat: u32,
}

/// What a member has of cases apart from the items themselves, told to
/// them alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaseCounts {
    /// Unopened cases.
    pub n: u32,
    /// Cases earned today (the UTC day), of `limits.cases_daily`.
    pub today: u32,
    /// Milliseconds counted towards the next case, as of this frame.
    pub ms: u32,
    /// The id of the item they wear.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worn: Option<String>,
}

/// What a member has of cases, whole: only `ready` carries it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaseState {
    #[serde(flatten)]
    pub counts: CaseCounts,
    /// Their items, oldest first; at most `limits.items`.
    pub items: Vec<Item>,
}

/// A button of the server's soundboard.
#[derive(Debug, Clone, Serialize)]
pub struct Sound {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// The lowest role that may play it.
    pub role: Role,
    /// The sound file: `/api/file/{file}`.
    pub file: String,
}

/// How many sounds of their own each role may keep on its board. The sounds
/// themselves stay in the member's browser; the owner has as many as an admin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SoundSlots {
    pub member: u32,
    #[serde(rename = "mod")]
    pub moderator: u32,
    pub admin: u32,
}

impl Default for SoundSlots {
    fn default() -> Self {
        Self {
            member: 4,
            moderator: 8,
            admin: 16,
        }
    }
}

/// The soundboard as one member gets it: only the sounds their role may play.
#[derive(Debug, Clone, Serialize)]
pub struct Soundboard {
    pub slots: SoundSlots,
    pub sounds: Vec<Sound>,
}

/// What any member may know about how another is connected right now.
/// No addresses: those are personal data and nobody's business here.
#[derive(Debug, Clone, Serialize)]
pub struct Presence {
    pub user: String,
    /// Member since (unix ms).
    pub joined_at: i64,
    /// Since when they are connected; absent when offline.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub online_since: Option<i64>,
    /// When they last did something (typed, clicked, spoke).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_at: Option<i64>,
    /// Connections they have open (tabs, devices).
    pub devices: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice: Option<VoiceLink>,
}

/// The voice connection of someone, as the server measures it. "Up" is from
/// them to the server.
#[derive(Debug, Clone, Default, Serialize)]
pub struct VoiceLink {
    /// In the voice channel since (unix ms).
    pub since: i64,
    /// Round trip time in milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rtt: Option<f32>,
    /// Share of packets lost, 0..1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loss_up: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loss_down: Option<f32>,
    pub bytes_up: u64,
    pub bytes_down: u64,
    /// Bytes per second over the last few seconds.
    pub rate_up: u64,
    pub rate_down: u64,
}

/// A direct-message conversation, as one of its two members sees it.
#[derive(Debug, Clone, Serialize)]
pub struct Dm {
    pub channel: String,
    /// The other member.
    pub peer: String,
    pub last_seq: i64,
    pub read_seq: Option<i64>,
    /// Set while the member has put the conversation away: the newest
    /// message they had of it at that moment. A newer one brings it back,
    /// which a client tells by comparing with `last_seq`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archived: Option<i64>,
}

/// A named set of members. It grants nothing by itself; it exists to be
/// named in the access list of a channel.
#[derive(Debug, Clone, Serialize)]
pub struct Group {
    pub id: String,
    pub name: String,
    /// `#rrggbb`, for the tag shown on its members.
    pub color: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Ban {
    pub user: String,
    /// Their name, if they were ever a member.
    pub name: Option<String>,
    pub by: String,
    pub at: i64,
    pub until: Option<i64>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct InviteInfo {
    pub code: String,
    pub created_by: String,
    pub created_at: i64,
    pub max_uses: Option<u32>,
    pub uses: u32,
    pub expires_at: Option<i64>,
}

/// How someone got here; for moderators.
#[derive(Debug, Clone, Serialize)]
pub struct MemberInfo {
    pub user: String,
    pub name: String,
    pub status: String,
    pub joined_at: i64,
    /// The invite they joined with, and who made it (if it still exists).
    pub invite: Option<String>,
    pub invited_by: Option<String>,
}

/// An audit log entry. With `sig`, the actor signed
/// [`crate::auth::act_payload`] over `id`, `ts` and `act`.
#[derive(Debug, Clone, Serialize)]
pub struct AuditEntry {
    pub seq: i64,
    pub id: String,
    pub actor: String,
    pub ts: i64,
    pub at: i64,
    pub act: String,
    pub sig: Option<String>,
    /// The channel the entry is about; decides who reads it, and is not
    /// itself sent.
    #[serde(skip)]
    pub scope: Option<String>,
}

/// The name behind an id, for authors who are not in the member list.
#[derive(Debug, Clone, Serialize)]
pub struct MemberName {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bot: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Channel {
    pub id: String,
    pub name: String,
    pub kind: ChannelKind,
    pub position: i64,
    /// `seq` of the newest message (text channels), 0 if empty.
    pub last_seq: i64,
    /// How far the receiving user has read; `null` if they never opened it.
    pub read_seq: Option<i64>,
    /// Unread messages that ping the receiving user.
    pub mentions: u32,
    /// One line about what the channel is for.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub topic: String,
    /// What the receiving user may do here, see [`crate::app::Perm`].
    pub can: Vec<&'static str>,
    /// Whether there are members who cannot see this channel (in guest
    /// mode: apart from guests, who see none that is not opened to them).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub restricted: bool,
    /// Whether the channel's own list opens it to everyone, guests
    /// included.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub guests: bool,
}

/// An attachment of a message that still exists, under its current name.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FileRef {
    pub id: String,
    pub h: String,
    pub n: String,
}

/// A file of a channel as the browser lists it.
#[derive(Debug, Clone, Serialize)]
pub struct FileEntry {
    pub id: String,
    #[serde(skip)]
    pub channel: String,
    /// The same, said where the list is that of all channels.
    #[serde(rename = "channel", skip_serializing_if = "Option::is_none")]
    pub listed_in: Option<String>,
    pub folder: String,
    pub name: String,
    pub hash: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumb: Option<String>,
    pub size: i64,
    pub mime: String,
    pub uploader: String,
    pub ts: i64,
    pub msg: String,
}

/// Bytes of files kept, and the most the server is set to keep.
#[derive(Debug, Clone, Serialize)]
pub struct Storage {
    pub used: i64,
    pub quota: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Message {
    /// Server-assigned, strictly increasing per server. Defines ordering.
    pub seq: i64,
    /// Client-chosen unique id.
    pub id: String,
    pub channel: String,
    pub author: String,
    pub content: String,
    /// Signed structured data next to the content, exactly as the author
    /// sent it. Present: `sig` is over [`crate::auth::message_payload_v2`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<String>,
    /// Author's clock (unix ms). Part of the signature.
    pub ts: i64,
    /// Server receive time (unix ms).
    pub at: i64,
    /// Hex Ed25519 signature by `author`, see [`crate::auth::message_payload`].
    pub sig: String,
    /// Present on an edited message: `content` and `meta` are then the
    /// edited ones and covered by this signature, not by `sig`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit: Option<Edit>,
    /// Who reacted how often, as the receiving user sees it. Asserted by
    /// the server; the signed reactions come with `reactions_get`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reactions: Vec<ReactionCount>,
    /// Whether the message pings the receiving user. Set in history; for a
    /// live message the client reads it from `meta`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub ping: bool,
    /// The attachments that still exist. Set by the server, not signed: an
    /// entry of the signed `meta.files` that is missing here was removed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileRef>,
}

/// `sig` is by the author over [`crate::auth::edit_payload`].
#[derive(Debug, Clone, Serialize)]
pub struct Edit {
    pub ts: i64,
    pub sig: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReactionCount {
    pub e: String,
    pub n: u32,
    pub me: bool,
}

/// One reaction; `sig` is by `user` over [`crate::auth::react_payload`]
/// with `on = true`.
#[derive(Debug, Clone, Serialize)]
pub struct Reaction {
    pub user: String,
    pub emoji: String,
    pub ts: i64,
    pub sig: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct VoiceState {
    pub user: String,
    /// `None` means the user left voice.
    pub channel: Option<String>,
    pub muted: bool,
    pub deafened: bool,
    /// Whether the user is sharing their screen in this channel.
    pub screen: bool,
    /// Muted by a moderator: nothing they send is passed on.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gagged: bool,
    /// The channel lets them listen, not speak: nothing they send is passed
    /// on. Apart from `gagged`, because a moderator can lift only that.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub listen_only: bool,
    /// Who chose to watch this user's screen, by user id.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub viewers: Vec<String>,
    /// What the sharer says their screen shows (feature `screen_title`):
    /// always [`schatter_proto::screen_title_ok`], and only while `screen`.
    /// Absent when they said nothing, as for a client from before it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Whether their camera is on in this channel (feature `camera`), and
    /// who chose to watch it, by user id.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub camera: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub camera_viewers: Vec<String>,
}

/// Which m-lines of a `voice_offer` are waiting for the client's screen
/// capture. The client attaches its tracks to the transceivers with these
/// mids and answers `sendonly` for them.
#[derive(Debug, Clone, Serialize)]
pub struct ScreenSlots {
    pub video: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio: Option<String>,
}

/// The m-line of a `voice_offer` that waits for the client's camera, like
/// [`ScreenSlots`]. A camera has no sound: that is the microphone's.
#[derive(Debug, Clone, Serialize)]
pub struct CameraSlots {
    pub video: String,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ClientMsg {
    /// First frame. `nonce` is 32 random bytes, hex.
    Hello {
        nonce: String,
    },
    Auth {
        user: String,
        sig: String,
        name: String,
        /// Host (`host[:port]`) of the URL the client connected to.
        host: String,
        #[serde(default)]
        invite: Option<String>,
        #[serde(default)]
        claim: Option<String>,
    },
    Send {
        channel: String,
        id: String,
        ts: i64,
        content: String,
        #[serde(default)]
        meta: Option<String>,
        sig: String,
    },
    /// A signed statement that changes the server: administration,
    /// moderation, leaving. `act` is compact JSON, see [`Action`]; `sig` is
    /// over [`crate::auth::act_payload`]. Answered with `acted`.
    Act {
        id: String,
        ts: i64,
        act: String,
        sig: String,
        /// Of a `channel_create` with `enc`: what its group begins with.
        #[serde(default)]
        state: Option<schatter_mls::wire::State>,
    },
    /// Delete a message: one's own, or as a moderator. `sig` is over
    /// [`crate::auth::delete_payload`].
    Delete {
        channel: String,
        id: String,
        ts: i64,
        sig: String,
    },
    // For moderators.
    InviteList,
    BansGet,
    AuditGet {
        #[serde(default)]
        before: Option<i64>,
        #[serde(default)]
        limit: Option<u32>,
    },
    MemberInfo {
        user: String,
    },
    /// How someone is connected right now. Answered with `presence`.
    PresenceGet {
        user: String,
    },
    /// The person at this client did something. Sent sparingly.
    Active,
    /// Sets (base64 of a PNG, JPEG or GIF file) or removes the own picture.
    SetAvatar {
        #[serde(default)]
        data: Option<String>,
    },
    /// Sets (base64 of a PNG, JPEG or GIF file, a wide band) or removes the
    /// picture behind the top of the own card (feature `card`).
    SetCard {
        #[serde(default)]
        data: Option<String>,
    },
    /// Opens one of my cases (feature `cases`). It names nothing: the
    /// server rolls. Answered with `case_opened` to this connection, and
    /// with `cases` to all of mine.
    CaseOpen,
    /// Wear the item `id` of mine on my card, or none.
    CaseWear {
        #[serde(default)]
        id: Option<String>,
    },
    /// Throw the item `id` of mine away.
    CaseDrop {
        id: String,
    },
    /// Fuse the items `ids` of mine, exactly `limits.case_craft` of one
    /// tier and none of them worn, into one of the next tier (feature
    /// `case_craft`). The server rolls it. Answered with `case_crafted` to
    /// this connection, and with `cases` to all of mine.
    CaseCraft {
        ids: Vec<String>,
    },
    /// A new button on the server's soundboard; `data` is base64 of a sound
    /// file. Admins.
    SoundAdd {
        name: String,
        #[serde(default)]
        color: Option<String>,
        role: Role,
        data: String,
    },
    SoundUpdate {
        id: String,
        name: String,
        #[serde(default)]
        color: Option<String>,
        role: Role,
    },
    SoundDelete {
        id: String,
    },
    /// How many sounds of their own each role may keep. The owner's to set.
    SoundSlots {
        member: u32,
        #[serde(rename = "mod")]
        moderator: u32,
        admin: u32,
    },
    /// The same for the server's picture; the owner's to set.
    SetIcon {
        #[serde(default)]
        data: Option<String>,
    },
    /// Names of people who are not in the member list (anymore).
    MembersGet {
        ids: Vec<String>,
    },
    /// A page of a channel: the newest, or the one `before` or `after` a
    /// `seq`, or the one `around` a message id.
    History {
        channel: String,
        #[serde(default)]
        before: Option<i64>,
        #[serde(default)]
        after: Option<i64>,
        #[serde(default)]
        around: Option<String>,
        #[serde(default)]
        limit: Option<u32>,
    },
    /// Single messages by id, for showing what a reply refers to.
    MessagesGet {
        channel: String,
        ids: Vec<String>,
    },
    /// Replace the text of one's own message. `sig` is over
    /// [`crate::auth::edit_payload`].
    Edit {
        channel: String,
        id: String,
        ts: i64,
        content: String,
        #[serde(default)]
        meta: Option<String>,
        sig: String,
    },
    /// Add (`on`) or take back a reaction. `sig` is over
    /// [`crate::auth::react_payload`].
    React {
        channel: String,
        id: String,
        emoji: String,
        on: bool,
        ts: i64,
        sig: String,
    },
    /// "I have a client that opens sealed messages, up to the form `enc`"
    /// (feature `dm_enc`), passed on to everyone with the member. `sig` is
    /// over [`crate::auth::dm_key_payload`]. Not answered.
    DmKey {
        enc: u32,
        ts: i64,
        sig: String,
    },
    /// Start or find the conversation with another member. Answered with
    /// `dm`, which names the channel to write to.
    DmOpen {
        user: String,
    },
    /// Refuse or accept direct messages from someone. They are not told.
    Block {
        user: String,
        on: bool,
    },
    /// Ask `to`, who is online, for their attention, with a line of text
    /// that may be empty. Nothing is kept. `sig` is over
    /// [`crate::auth::poke_payload`]. Answered with `poked`.
    Poke {
        to: String,
        id: String,
        ts: i64,
        #[serde(default)]
        text: String,
        sig: String,
    },
    /// Who may start a conversation with me: `everyone` or `nobody`.
    DmPolicy {
        allow: String,
    },
    /// Put one of my conversations away, or take it out again (feature
    /// `archive`). `seq` is the newest message I have of it, so that one
    /// that arrives meanwhile brings it back at once; without it, the
    /// newest there is. Answered with `dm` to all my devices if it changed;
    /// the other person is not told.
    DmArchive {
        channel: String,
        on: bool,
        #[serde(default)]
        seq: Option<i64>,
    },
    /// The access lists of a channel (`""`: the server's defaults). Admins.
    AclGet {
        channel: String,
    },
    /// "I have read this channel up to `seq`." Nobody else learns it.
    Read {
        channel: String,
        seq: i64,
    },
    /// When to be notified: `scope` is `server` or a channel id, `level` is
    /// `all`, `mentions`, `none`, or `null` for the default.
    NotifySet {
        scope: String,
        #[serde(default)]
        level: Option<String>,
    },
    /// Asks to upload a file; the answer is a `file_ticket`.
    FileBegin {
        id: String,
        channel: String,
        size: u64,
        sha256: String,
    },
    /// The upload begun as `id` was given up; its ticket can go.
    FileCancel {
        id: String,
    },
    /// An ephemeral message: passed on to whoever is connected and may see
    /// the channel, and stored nowhere. `sig` is over
    /// [`crate::auth::ephemeral_payload`]. `meta` lists its files, which
    /// follow as `eph_piece`s once the server answers with `eph_sent`.
    Eph {
        channel: String,
        id: String,
        ts: i64,
        ttl: u32,
        content: String,
        #[serde(default)]
        meta: Option<String>,
        sig: String,
    },
    /// The piece of file `file` (its place in `meta`) that starts at byte
    /// `at`; `data` is base64. The next waits for `eph_ack`.
    EphPiece {
        id: String,
        file: u32,
        at: u64,
        data: String,
    },
    /// The sender gives up passing on the files of `id`.
    EphCancel {
        id: String,
    },
    /// The files of a channel, for those who manage its messages; with
    /// `""`, those of every channel, for owner and admins.
    FilesList {
        channel: String,
    },
    /// Who reacted to a message, with signatures.
    ReactionsGet {
        id: String,
    },
    SetName {
        name: String,
    },
    /// What clients from before `act` sent to administrate, unsigned. No
    /// longer acted on: whatever changes the server is a statement its
    /// maker signed, so that holding someone's connection is not holding
    /// their authority. Still recognised, to be refused in so many words.
    ChannelCreate {},
    ChannelDelete {},
    ServerRename {},
    InviteCreate {},
    SetRole {},
    /// Join a voice channel. `sdp` is the client's WebRTC offer carrying its
    /// microphone track. `call` is the client's own name for this join
    /// (feature `call`, [`schatter_proto::valid_id`]): whatever is said of
    /// it comes back with that name, so that what was still on its way of
    /// the one before is not taken for it.
    VoiceJoin {
        channel: String,
        sdp: String,
        #[serde(default)]
        call: Option<String>,
    },
    /// Answer to a server-initiated `voice_offer`.
    VoiceSdp {
        sdp: String,
    },
    VoiceLeave,
    VoiceState {
        muted: bool,
        deafened: bool,
    },
    /// Start sharing a screen in the current voice channel. The server
    /// answers with a `voice_offer` carrying `screen` slots. `audio` says
    /// whether the capture has an audio track. `title` says what is shown
    /// (feature `screen_title`); it is taken when a share starts, and a
    /// share started again while it runs keeps the title it has. `layers`
    /// (feature `simulcast`) says that this client can send the picture in
    /// several sizes at once, and in which: `h` and with it `l`. The slot
    /// then asks for them; `layers_wanted` says which are looked at.
    ScreenStart {
        #[serde(default)]
        audio: bool,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        layers: Option<Layers>,
    },
    ScreenStop,
    /// What this connection's running share shows (feature `screen_title`):
    /// one line of at most 64 characters, told to everyone who sees the
    /// channel. Empty or absent takes the title away.
    ScreenTitle {
        #[serde(default)]
        title: Option<String>,
    },
    /// Start or stop receiving `user`'s screen. Nobody is sent video they
    /// did not ask for.
    ScreenWatch {
        user: String,
        watch: bool,
    },
    /// The same for either video of `user` (feature `camera`). `layer`
    /// (feature `simulcast`) is the largest size this viewer has use for;
    /// without it that is the high one. Watching again in another changes
    /// that and nothing else, and tells nobody.
    Watch {
        user: String,
        kind: Video,
        on: bool,
        #[serde(default)]
        layer: Option<Layer>,
    },
    /// Turn the camera on in the current voice channel (feature `camera`).
    /// The server answers with a `voice_offer` carrying a `camera` slot.
    /// `layers` as for a screen, with `m` between the two.
    CameraStart {
        #[serde(default)]
        layers: Option<Layers>,
    },
    CameraStop,
    /// A still picture of the camera that is on, for everyone in the call,
    /// whether they watch or not: base64 of a JPEG
    /// ([`schatter_proto::still_ok`]). One every
    /// [`crate::budget::STILL_EVERY_SECS`] seconds; the next replaces it.
    CameraSnap {
        data: String,
    },
    /// Sit down at table `id` (feature `table`), making it if there is
    /// none, bound to `channel`. Answered with `table` to everyone there.
    TableJoin {
        id: String,
        channel: String,
    },
    /// Get up from table `id`.
    TableLeave {
        id: String,
    },
    /// Pass `data` (base64 of at most 4096 bytes) to everyone at table
    /// `id`, oneself included, as `table_data`. Never stored.
    TableSend {
        id: String,
        data: String,
    },
    /// What is about encrypted channels (feature `mls`).
    #[serde(untagged)]
    Mls(Box<schatter_mls::wire::Request>),
}

/// What an `act` frame can state, tagged by `k`. Fields this version does
/// not know are ignored.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "snake_case")]
pub enum Action {
    Leave,
    /// `role: owner` hands the server over; the owner becomes an admin.
    Role {
        user: String,
        role: Role,
    },
    /// Says that a member is a program, or takes it back. Admins, about
    /// someone below them. A bot has no picture of its own, and only a
    /// bot's messages may offer commands.
    Bot {
        user: String,
        on: bool,
    },
    /// Until `until` (unix ms) the member may read but not take part.
    /// `until: null` ends it.
    Timeout {
        user: String,
        until: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    Kick {
        user: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    Ban {
        user: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        /// Also delete what they wrote in the last so many seconds.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        purge: Option<i64>,
        /// Also refuse their current network address for 24 hours.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        block_addr: bool,
    },
    Unban {
        user: String,
    },
    /// Stop passing on what the member sends in voice, or allow it again.
    VoiceMute {
        user: String,
        on: bool,
    },
    VoiceKick {
        user: String,
    },
    InviteRevoke {
        code: String,
    },
    InviteCreate {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_uses: Option<u32>,
        /// Seconds until expiry.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expires_in: Option<i64>,
    },
    /// `view`: who may see it, as in [`Action::AclSet`]; given here, the
    /// channel is never there for anyone else, not even for the moment
    /// between making it and closing it.
    /// `enc`: an encrypted one, with the `id` its maker chose and the hash
    /// of what its group begins with ([`schatter_mls::Founding::hash`]).
    ChannelCreate {
        name: String,
        kind: ChannelKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        view: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        enc: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<String>,
    },
    ChannelDelete {
        id: String,
    },
    /// Rename or move a file. `from` is where it was, folder and name as
    /// one string (`/maps/a.zip`), so the log reads without the file.
    FileMove {
        file: String,
        from: String,
        folder: String,
        name: String,
    },
    /// `name`: where the file was, as in `file_move`'s `from`.
    FileDelete {
        file: String,
        name: String,
    },
    ChannelUpdate {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        topic: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        position: Option<i64>,
    },
    /// Who may do `perm` in `channel` (`""`: the server's default):
    /// exactly these subjects (`u:{user}`, `g:{group}`, `r:{role}` and
    /// above), or `null` to inherit again.
    AclSet {
        channel: String,
        perm: String,
        subjects: Option<Vec<String>>,
    },
    GroupCreate {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<String>,
    },
    GroupUpdate {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<String>,
    },
    GroupDelete {
        id: String,
    },
    GroupMember {
        group: String,
        user: String,
        on: bool,
    },
    ServerUpdate {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Who may create invites: `mod` (and above) or `member`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        invites_by: Option<String>,
    },
    /// Switches tables (the relay of games) on or off. Owner and admins;
    /// refused while the operator keeps them off (`--no-tables`).
    Tables {
        on: bool,
    },
    /// Guest mode on or off. The owner's. Switching it on can make everyone
    /// who is here a regular (`promote`) and open a lobby, a voice channel
    /// of that name which guests see (`lobby`), all in one step.
    Guests {
        on: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        promote: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lobby: Option<String>,
    },
    /// Cases: switches them on or off (`on`), and names the group whose
    /// members earn them (`group`; `""` for none). The owner's.
    Cases {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
    },
    /// The owner gives `user` `n` cases.
    CaseGift {
        user: String,
        n: u32,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
// Built, written to the socket and dropped: boxing the large ones would buy nothing.
#[allow(clippy::large_enum_variant)]
pub enum ServerMsg {
    /// An ephemeral message, as the author signed it.
    Eph {
        e: Ephemeral,
    },
    /// To the connection that sent the ephemeral message `id`: it went to
    /// `to` other people. With `relay`, its files are awaited in pieces.
    EphSent {
        id: String,
        to: usize,
        relay: bool,
    },
    /// A piece of a file of an ephemeral message, as the sender sent it.
    EphPiece {
        id: String,
        file: u32,
        at: u64,
        data: String,
    },
    /// To the sender: the last piece was passed on, send the next.
    EphAck {
        id: String,
    },
    /// The files of `id` will not arrive (to this connection): the sender
    /// went away or gave up (`gone`), nothing moved for too long
    /// (`stalled`), this connection fell behind (`behind`), the channel is
    /// no longer to be seen or written in (`access`), the bytes were not
    /// what was signed (`damaged`), or nobody is left to receive them
    /// (`nobody`, to the sender).
    EphEnd {
        id: String,
        reason: &'static str,
    },
    /// Where to PUT the pieces of the file `id` asked for.
    FileTicket {
        id: String,
        url: String,
    },
    Challenge {
        v: u32,
        server: ServerInfo,
        nonce: String,
        /// Server signature, see [`crate::auth::server_proof_payload`].
        sig: String,
    },
    Ready {
        me: Member,
        server: ServerInfo,
        channels: Vec<Channel>,
        /// `Vec<Member>`, the same for everyone, so written out once
        /// however many are told.
        members: Box<serde_json::value::RawValue>,
        voice: Vec<VoiceState>,
        /// The user's notification settings by scope.
        prefs: std::collections::BTreeMap<String, String>,
        groups: Vec<Group>,
        /// The user's conversations that have messages.
        dms: Vec<Dm>,
        /// Who the user has blocked.
        blocked: Vec<String>,
        /// Whether anyone may start a conversation with the user.
        dm_open: bool,
        soundboard: Soundboard,
        /// Goes into the address of every file the member fetches (`GET /f/...?k=`).
        file_key: String,
        /// Admins only.
        #[serde(skip_serializing_if = "Option::is_none")]
        storage: Option<Storage>,
        /// The user's cases and items.
        cases: CaseState,
        /// The group whose members earn cases; absent while nobody does.
        #[serde(skip_serializing_if = "Option::is_none")]
        cases_group: Option<String>,
        /// What the call was called by whoever joined it that the user is
        /// in now, on whichever connection: it tells a client that comes
        /// back what is left of its own call from one on another device.
        #[serde(skip_serializing_if = "Option::is_none")]
        call: Option<String>,
    },
    Error {
        code: &'static str,
        message: String,
        /// Id of the request this error refers to (e.g. a message id).
        #[serde(skip_serializing_if = "Option::is_none")]
        r#ref: Option<String>,
        /// Of a `voice_join` that is refused: what it was called.
        #[serde(skip_serializing_if = "Option::is_none")]
        call: Option<String>,
    },
    Message {
        m: Message,
    },
    History {
        channel: String,
        messages: Vec<Message>,
        /// Whether older messages exist.
        more: bool,
        /// Whether newer messages exist beyond this page.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        more_after: bool,
    },
    /// Answer to `messages_get`; `gone` are ids that name nothing (anymore).
    Messages {
        channel: String,
        messages: Vec<Message>,
        gone: Vec<String>,
    },
    Edited {
        channel: String,
        id: String,
        content: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        meta: Option<String>,
        edit: Edit,
    },
    Files {
        /// `""`: of every channel; each entry then says which it is in.
        channel: String,
        entries: Vec<FileEntry>,
        /// The list of all channels has an end; there are older ones.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        more: bool,
    },
    /// A file of a message was dropped, moved or renamed: the ones it still has.
    FileChanged {
        channel: String,
        msg: String,
        files: Vec<FileRef>,
    },
    Reaction {
        channel: String,
        id: String,
        user: String,
        emoji: String,
        on: bool,
        ts: i64,
        sig: String,
    },
    Reactions {
        id: String,
        items: Vec<Reaction>,
        /// There are more than these: the list has an end, the reactions
        /// of a message with everyone's on it need not.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        more: bool,
    },
    /// A conversation exists: the answer to `dm_open`, and what the other
    /// side is told with the first message.
    Dm {
        dm: Dm,
    },
    /// Someone asks for the receiving user's attention. `sig` is by
    /// `from` over [`crate::auth::poke_payload`], naming the receiver.
    Poke {
        from: String,
        id: String,
        ts: i64,
        text: String,
        sig: String,
    },
    /// The poke with this id was passed on to every device of its receiver.
    Poked {
        id: String,
    },
    /// The user's own block list or conversation setting changed.
    DmSettings {
        blocked: Vec<String>,
        dm_open: bool,
    },
    /// Answer to `acl_get`: the lists that are set, by permission.
    Acl {
        channel: String,
        lists: std::collections::BTreeMap<String, Vec<String>>,
    },
    /// The user's read position, to all their devices.
    Read {
        channel: String,
        seq: i64,
    },
    /// One of the user's notification settings changed.
    Notify {
        scope: String,
        level: Option<String>,
    },
    /// A member joined, changed name/role or went on/offline.
    Member {
        member: Member,
    },
    Channel {
        channel: Channel,
    },
    ChannelDeleted {
        id: String,
    },
    Server {
        server: ServerInfo,
    },
    Invite {
        code: String,
    },
    /// The action with this id was applied (now or, if repeated, earlier).
    Acted {
        id: String,
    },
    Members {
        members: Vec<MemberName>,
    },
    /// A message is gone. `sig` is by `by` over
    /// [`crate::auth::delete_payload`].
    Deleted {
        channel: String,
        id: String,
        by: String,
        ts: i64,
        sig: String,
    },
    /// Everything `user` wrote after `since_seq` was deleted by a moderator.
    Purged {
        user: String,
        since_seq: i64,
    },
    Invites {
        invites: Vec<InviteInfo>,
    },
    Bans {
        bans: Vec<Ban>,
    },
    Audit {
        entries: Vec<AuditEntry>,
        more: bool,
        /// The `before` to ask for older entries with. Not the last entry's
        /// when the server stopped reading among entries it does not show.
        #[serde(skip_serializing_if = "Option::is_none")]
        next: Option<i64>,
    },
    MemberInfo {
        info: MemberInfo,
    },
    Presence {
        presence: Presence,
    },
    VoiceState {
        state: VoiceState,
    },
    /// Answer to the offer sent in `voice_join`. `call` here, in
    /// `voice_offer` and in `voice_closed` is what that join was called.
    VoiceAnswer {
        sdp: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        call: Option<String>,
    },
    /// Server-initiated renegotiation (participants or streams came or went).
    /// Remote tracks are grouped into streams whose id says what they are:
    /// `{user}` for a voice; `screen-` plus the user id as unpadded base64url
    /// for a screen (its video and audio); `cam-` and the same for a camera.
    VoiceOffer {
        sdp: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        screen: Option<ScreenSlots>,
        #[serde(skip_serializing_if = "Option::is_none")]
        camera: Option<CameraSlots>,
        #[serde(skip_serializing_if = "Option::is_none")]
        call: Option<String>,
    },
    /// Someone watching this session's screen cannot show the video codec
    /// it is sent in (feature `codecs`). `accepts` lists what that viewer
    /// could show instead: `VP8`, or `H264 {profile-level-id} {packetization
    /// mode}`. The client picks from it and starts the share again.
    ScreenCodecs {
        accepts: Vec<String>,
    },
    /// The same of this session's camera.
    CameraCodecs {
        accepts: Vec<String>,
    },
    /// Which sizes of this session's screen or camera anyone looks at
    /// (feature `simulcast`): the others need not be sent. Told to who
    /// sends several, as that begins and when it changes.
    LayersWanted {
        kind: Video,
        layers: Vec<Layer>,
    },
    /// This session is now sent `user`'s screen or camera in the size
    /// `layer`, of the sizes `layers` it comes in (feature `simulcast`).
    /// Not told of a video that comes in one, but of one that did come in
    /// several and is started again in one: then `h`, of `h` alone.
    LayerShown {
        user: String,
        kind: Video,
        layer: Layer,
        layers: Vec<Layer>,
    },
    /// Of a hundred packets the server sent this session in the last second,
    /// `lost` did not arrive (feature `simulcast`). Told to who watches
    /// something, when it changes: a client sees what is missing of a
    /// picture, but not whether it was lost on the way to it or on the way
    /// from who sends it.
    Line {
        lost: u8,
    },
    /// The latest still of `user`'s camera, to everyone else in their
    /// call, and to whoever joins it. It is over when their `voice_state`
    /// says that the camera is off, or that they left.
    CameraSnap {
        user: String,
        data: String,
    },
    /// The voice connection of this session ended.
    VoiceClosed {
        reason: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        call: Option<String>,
    },
    /// Who sits at table `id`, in the order they sat down: to everyone
    /// there when that changes. To a connection that is no longer there
    /// (it left, was taken off, sat down from another connection, or
    /// tables were switched off) `users` is empty: for it, the table is
    /// over.
    Table {
        id: String,
        channel: String,
        users: Vec<String>,
    },
    /// What `from` sent to table `id`. `from` is the server's, never the
    /// client's word; `data` is base64.
    TableData {
        id: String,
        from: String,
        data: String,
    },
    /// What the user has of cases changed, to all their devices and to
    /// nobody else. It says what changed, never the items they hold:
    /// `add` is an item that is new (out of a case, or fused), `drop` the id
    /// of one that is gone. `gained`: so many cases are new, `by` time in voice
    /// (`time`) or from the owner (`gift`).
    Cases {
        cases: CaseCounts,
        #[serde(skip_serializing_if = "Option::is_none")]
        add: Option<Item>,
        #[serde(skip_serializing_if = "Option::is_none")]
        drop: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        gained: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        by: Option<&'static str>,
    },
    /// To the connection that asked with `case_open`, and to no other:
    /// what was in the case. The `cases` frame that follows adds the item
    /// to what they hold, on this device as on their others.
    CaseOpened {
        item: Item,
    },
    /// To the connection that asked with `case_craft`, and to no other:
    /// what the items were fused into. The `cases` frames that follow take
    /// those away one by one, and the last of them adds this.
    CaseCrafted {
        item: Item,
    },
    /// The answer to `mls_hello`: the member's own devices, and where the
    /// group of each encrypted channel stands that they may read.
    MlsReady {
        devices: Vec<OwnDevice>,
        channels: Vec<schatter_mls::wire::Head>,
    },
    /// This member is no longer in that encrypted channel, or it was
    /// deleted, by the signed action `act`: as it happens, and again after
    /// each `mls_hello` for ninety days.
    MlsGone {
        channel: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        act: Option<schatter_mls::wire::Act>,
    },
    /// What else is about encrypted channels.
    #[serde(untagged)]
    Mls(schatter_mls::wire::Frame),
}

/// One of the member's own devices, and when it was last here.
#[derive(Debug, Clone, Serialize)]
pub struct OwnDevice {
    #[serde(flatten)]
    pub own: schatter_mls::wire::Own,
    pub seen: i64,
}
