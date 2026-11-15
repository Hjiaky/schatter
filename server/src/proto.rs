//! Wire protocol (v1): JSON text frames over a WebSocket at `/ws`.
//!
//! Every frame is an object tagged by `t`. See `docs/ARCHITECTURE.md` for the
//! handshake and the exact byte strings that are signed.

use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u32 = 1;

pub const MAX_NAME_LEN: usize = 32;
pub const MAX_CHANNEL_NAME_LEN: usize = 48;
pub const MAX_CONTENT_LEN: usize = 4000;
pub const HISTORY_PAGE: u32 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    Text,
    Voice,
}

impl ChannelKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ChannelKind::Text => "text",
            ChannelKind::Voice => "voice",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "text" => Some(ChannelKind::Text),
            "voice" => Some(ChannelKind::Voice),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Member,
    Admin,
    Owner,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Member => "member",
            Role::Admin => "admin",
            Role::Owner => "owner",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "member" => Some(Role::Member),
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
}

#[derive(Debug, Clone, Serialize)]
pub struct Member {
    /// Hex Ed25519 public key of the user.
    pub id: String,
    pub name: String,
    pub role: Role,
    pub online: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Channel {
    pub id: String,
    pub name: String,
    pub kind: ChannelKind,
    pub position: i64,
    /// `seq` of the newest message (text channels), 0 if empty.
    pub last_seq: i64,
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
    /// Author's clock (unix ms). Part of the signature.
    pub ts: i64,
    /// Server receive time (unix ms).
    pub at: i64,
    /// Hex Ed25519 signature by `author`, see [`crate::auth::message_payload`].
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
        sig: String,
    },
    History {
        channel: String,
        #[serde(default)]
        before: Option<i64>,
        #[serde(default)]
        limit: Option<u32>,
    },
    SetName {
        name: String,
    },
    ChannelCreate {
        name: String,
        kind: ChannelKind,
    },
    ChannelDelete {
        id: String,
    },
    ServerRename {
        name: String,
    },
    InviteCreate {
        #[serde(default)]
        max_uses: Option<u32>,
        /// Seconds until expiry.
        #[serde(default)]
        expires_in: Option<i64>,
    },
    SetRole {
        user: String,
        role: Role,
    },
    /// Join a voice channel. `sdp` is the client's WebRTC offer carrying its
    /// microphone track.
    VoiceJoin {
        channel: String,
        sdp: String,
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
    /// whether the capture has an audio track.
    ScreenStart {
        #[serde(default)]
        audio: bool,
    },
    ScreenStop,
    /// Start or stop receiving `user`'s screen. Nobody is sent video they
    /// did not ask for.
    ScreenWatch {
        user: String,
        watch: bool,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ServerMsg {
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
        members: Vec<Member>,
        voice: Vec<VoiceState>,
    },
    Error {
        code: &'static str,
        message: String,
        /// Id of the request this error refers to (e.g. a message id).
        #[serde(skip_serializing_if = "Option::is_none")]
        r#ref: Option<String>,
    },
    Message {
        m: Message,
    },
    History {
        channel: String,
        messages: Vec<Message>,
        /// Whether older messages exist.
        more: bool,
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
    VoiceState {
        state: VoiceState,
    },
    /// Answer to the offer sent in `voice_join`.
    VoiceAnswer {
        sdp: String,
    },
    /// Server-initiated renegotiation (participants or streams came or went).
    /// Remote tracks are grouped into streams whose id says what they are:
    /// `{user}` for a voice; `screen-` plus the user id as unpadded base64url
    /// for a screen (its video and audio).
    VoiceOffer {
        sdp: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        screen: Option<ScreenSlots>,
    },
    /// The voice connection of this session ended.
    VoiceClosed {
        reason: String,
    },
}
