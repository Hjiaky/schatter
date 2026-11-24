//! The frames of protocol v1 as a client sees them: what it sends
//! ([`Request`]) and what it is sent ([`Frame`]). The server's side of the
//! same frames is `server/src/proto.rs`; the tests of this crate hold the
//! two against each other with a real server.
//!
//! Reading is forgiving where the protocol grows (fields and frame types
//! this version does not know are skipped) and strict where it does not: a
//! frame that lacks what it must carry is not half-used.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    Text,
    Voice,
    Dm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Member,
    Mod,
    Admin,
    Owner,
}

/// Characters of the line a poke may carry; the server holds senders to
/// the same.
pub const MAX_POKE_TEXT: usize = 100;

// ------------------------------------------------------------------ sent

/// A frame from the client. The signed ones are easier made with the
/// methods of [`crate::Handle`], which sign.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Request {
    Hello {
        nonce: String,
    },
    Auth {
        user: String,
        sig: String,
        name: String,
        host: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        invite: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        claim: Option<String>,
    },
    Send {
        channel: String,
        id: String,
        ts: i64,
        content: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        meta: Option<String>,
        sig: String,
    },
    Act {
        id: String,
        ts: i64,
        act: String,
        sig: String,
    },
    Delete {
        channel: String,
        id: String,
        ts: i64,
        sig: String,
    },
    Edit {
        channel: String,
        id: String,
        ts: i64,
        content: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        meta: Option<String>,
        sig: String,
    },
    React {
        channel: String,
        id: String,
        emoji: String,
        on: bool,
        ts: i64,
        sig: String,
    },
    History {
        channel: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        before: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        after: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        around: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
    },
    MessagesGet {
        channel: String,
        ids: Vec<String>,
    },
    ReactionsGet {
        id: String,
    },
    Read {
        channel: String,
        seq: i64,
    },
    NotifySet {
        scope: String,
        level: Option<String>,
    },
    DmOpen {
        user: String,
    },
    Block {
        user: String,
        on: bool,
    },
    DmPolicy {
        allow: String,
    },
    /// Asks `to` for their attention; made with [`crate::Handle::poke`].
    Poke {
        to: String,
        id: String,
        ts: i64,
        text: String,
        sig: String,
    },
    SetName {
        name: String,
    },
    /// Base64 of a PNG, JPEG or GIF file, or `None` to remove the picture.
    SetAvatar {
        data: Option<String>,
    },
    SetIcon {
        data: Option<String>,
    },
    Active,
    MembersGet {
        ids: Vec<String>,
    },
    PresenceGet {
        user: String,
    },
    MemberInfo {
        user: String,
    },
    InviteList,
    BansGet,
    AuditGet {
        #[serde(skip_serializing_if = "Option::is_none")]
        before: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
    },
    AclGet {
        channel: String,
    },
    FileBegin {
        id: String,
        channel: String,
        size: u64,
        sha256: String,
    },
    FileCancel {
        id: String,
    },
    /// An ephemeral message; made and signed by [`crate::Handle::ephemeral`].
    Eph {
        channel: String,
        id: String,
        ts: i64,
        ttl: u32,
        content: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        meta: Option<String>,
        sig: String,
    },
    /// A piece of file `file` of the ephemeral message `id`, from byte `at`;
    /// `data` is base64. The next waits for [`Frame::EphAck`].
    EphPiece {
        id: String,
        file: u32,
        at: u64,
        data: String,
    },
    EphCancel {
        id: String,
    },
    FilesList {
        channel: String,
    },
    SoundAdd {
        name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        role: Role,
        data: String,
    },
    SoundUpdate {
        id: String,
        name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        role: Role,
    },
    SoundDelete {
        id: String,
    },
    SoundSlots {
        member: u32,
        #[serde(rename = "mod")]
        moderator: u32,
        admin: u32,
    },
    VoiceJoin {
        channel: String,
        sdp: String,
    },
    VoiceSdp {
        sdp: String,
    },
    VoiceLeave,
    VoiceState {
        muted: bool,
        deafened: bool,
    },
    ScreenStart {
        audio: bool,
    },
    ScreenStop,
    ScreenWatch {
        user: String,
        watch: bool,
    },
    /// Sit down at a table (feature `table`); easier made with
    /// [`crate::Handle::table_join`], which the session then keeps track of.
    TableJoin {
        id: String,
        channel: String,
    },
    TableLeave {
        id: String,
    },
    /// `data` is base64 of at most [`MAX_TABLE_DATA`] bytes.
    TableSend {
        id: String,
        data: String,
    },
}

/// Bytes of what is sent to a table at once, and of what is taken from one.
pub const MAX_TABLE_DATA: usize = 4096;
/// People at a table, as many as a server may seat.
pub const MAX_TABLE_USERS: usize = 16;

/// What an `act` frame can state. Signed by whoever takes the action; see
/// [`crate::Handle::act`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "snake_case")]
pub enum Action {
    Leave,
    Role {
        user: String,
        role: Role,
    },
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        purge: Option<i64>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        block_addr: bool,
    },
    Unban {
        user: String,
    },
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expires_in: Option<i64>,
    },
    ChannelCreate {
        name: String,
        kind: ChannelKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        view: Option<Vec<String>>,
    },
    ChannelDelete {
        id: String,
    },
    FileMove {
        file: String,
        from: String,
        folder: String,
        name: String,
    },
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        invites_by: Option<String>,
    },
    /// Switches tables on or off (feature `table_switch`; owner and admins).
    Tables {
        on: bool,
    },
}

// -------------------------------------------------------------- received

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ServerInfo {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub open: bool,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub build: Option<String>,
    /// What the server can do beyond protocol version 1. Offer a feature
    /// only if it is listed here.
    #[serde(default)]
    pub features: Vec<String>,
    #[serde(default)]
    pub limits: Limits,
    #[serde(default)]
    pub member_invites: bool,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub desktop: Option<serde_json::Value>,
    /// The native client's packages, as `desktop` lists the desktop app's.
    #[serde(default)]
    pub native: Option<serde_json::Value>,
}

impl ServerInfo {
    pub fn has(&self, feature: &str) -> bool {
        self.features.iter().any(|f| f == feature)
    }
}

/// The server's limits. A server that names none has those of the first
/// version of the protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Limits {
    pub content: usize,
    pub meta: usize,
    pub name: usize,
    pub channel_name: usize,
    pub avatar: usize,
    pub avatar_side: u32,
    pub upload: u64,
    pub upload_chunk: usize,
    pub files_per_msg: usize,
    pub screen_mbit: u32,
    /// Bytes all files of one ephemeral message may have together; 0 where
    /// the server takes ephemeral messages without files, or none.
    pub eph_files: u64,
    /// Bytes of one piece of such a file.
    pub eph_piece: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            content: 4000,
            meta: 4096,
            name: 32,
            channel_name: 48,
            avatar: 256 * 1024,
            avatar_side: 1024,
            upload: 0,
            upload_chunk: 512 * 1024,
            files_per_msg: 10,
            screen_mbit: 1,
            eph_files: 0,
            eph_piece: 192 * 1024,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Member {
    pub id: String,
    pub name: String,
    pub role: Role,
    #[serde(default)]
    pub online: bool,
    #[serde(default)]
    pub gone: bool,
    #[serde(default)]
    pub muted_until: Option<i64>,
    #[serde(default)]
    pub groups: Vec<String>,
    #[serde(default)]
    pub avatar: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Sound {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
    pub role: Role,
    pub file: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct SoundSlots {
    pub member: u32,
    #[serde(rename = "mod")]
    pub moderator: u32,
    pub admin: u32,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Soundboard {
    pub slots: SoundSlots,
    pub sounds: Vec<Sound>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Presence {
    pub user: String,
    pub joined_at: i64,
    #[serde(default)]
    pub online_since: Option<i64>,
    #[serde(default)]
    pub active_at: Option<i64>,
    #[serde(default)]
    pub devices: u64,
    #[serde(default)]
    pub voice: Option<VoiceLink>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct VoiceLink {
    pub since: i64,
    pub rtt: Option<f32>,
    pub loss_up: Option<f32>,
    pub loss_down: Option<f32>,
    pub bytes_up: u64,
    pub bytes_down: u64,
    pub rate_up: u64,
    pub rate_down: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Dm {
    pub channel: String,
    pub peer: String,
    #[serde(default)]
    pub last_seq: i64,
    #[serde(default)]
    pub read_seq: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Group {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Ban {
    pub user: String,
    #[serde(default)]
    pub name: Option<String>,
    pub by: String,
    pub at: i64,
    #[serde(default)]
    pub until: Option<i64>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct InviteInfo {
    pub code: String,
    pub created_by: String,
    pub created_at: i64,
    #[serde(default)]
    pub max_uses: Option<u32>,
    #[serde(default)]
    pub uses: u32,
    #[serde(default)]
    pub expires_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MemberInfo {
    pub user: String,
    pub name: String,
    pub status: String,
    pub joined_at: i64,
    #[serde(default)]
    pub invite: Option<String>,
    #[serde(default)]
    pub invited_by: Option<String>,
}

/// An entry of the audit log.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AuditEntry {
    pub seq: i64,
    pub id: String,
    pub actor: String,
    pub ts: i64,
    pub at: i64,
    pub act: String,
    #[serde(default)]
    pub sig: Option<String>,
    /// Whether `actor` signed this entry: `None` where it carries no
    /// signature. Not from the server: filled in here.
    #[serde(skip)]
    pub verified: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MemberName {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub gone: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Channel {
    pub id: String,
    pub name: String,
    pub kind: ChannelKind,
    #[serde(default)]
    pub position: i64,
    #[serde(default)]
    pub last_seq: i64,
    #[serde(default)]
    pub read_seq: Option<i64>,
    #[serde(default)]
    pub mentions: u32,
    #[serde(default)]
    pub topic: String,
    /// What the receiving user may do here: `view`, `send`, `react`, …
    #[serde(default)]
    pub can: Vec<String>,
    #[serde(default)]
    pub restricted: bool,
}

impl Channel {
    pub fn can(&self, perm: &str) -> bool {
        self.can.iter().any(|p| p == perm)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FileRef {
    pub id: String,
    pub h: String,
    pub n: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FileEntry {
    pub id: String,
    pub folder: String,
    pub name: String,
    pub hash: String,
    #[serde(default)]
    pub thumb: Option<String>,
    pub size: i64,
    pub mime: String,
    pub uploader: String,
    pub ts: i64,
    pub msg: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Storage {
    pub used: i64,
    pub quota: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Message {
    pub seq: i64,
    pub id: String,
    pub channel: String,
    pub author: String,
    pub content: String,
    #[serde(default)]
    pub meta: Option<String>,
    pub ts: i64,
    pub at: i64,
    pub sig: String,
    #[serde(default)]
    pub edit: Option<Edit>,
    #[serde(default)]
    pub reactions: Vec<ReactionCount>,
    #[serde(default)]
    pub ping: bool,
    #[serde(default)]
    pub files: Vec<FileRef>,
    /// Whether `author` signed exactly this text. Not from the server:
    /// filled in here, for every message that passes through a
    /// [`crate::Session`]. A server can withhold or reorder messages; one
    /// that puts words in someone's mouth is shown up by this.
    #[serde(skip)]
    pub verified: bool,
}

/// An ephemeral message: passed on to whoever was connected, kept by
/// nobody. A [`crate::Session`] passes on only those its author signed and
/// that are of now; see [`crate::ephemeral`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Ephemeral {
    pub id: String,
    pub channel: String,
    pub author: String,
    /// The author's clock (unix ms), and how many seconds they want it
    /// shown. Both signed.
    pub ts: i64,
    pub ttl: u32,
    pub content: String,
    /// `{"files":[…]}`, signed; read it with [`crate::ephemeral::files`].
    #[serde(default)]
    pub meta: Option<String>,
    pub sig: String,
    /// When the server passed it on (unix ms). Not signed.
    #[serde(default)]
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Edit {
    pub ts: i64,
    pub sig: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ReactionCount {
    pub e: String,
    pub n: u32,
    #[serde(default)]
    pub me: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Reaction {
    pub user: String,
    pub emoji: String,
    pub ts: i64,
    pub sig: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct VoiceState {
    pub user: String,
    /// `None`: the user left voice.
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub deafened: bool,
    #[serde(default)]
    pub screen: bool,
    /// Muted by a moderator: nothing they send is passed on.
    #[serde(default)]
    pub gagged: bool,
    /// In a channel where they may not speak: nothing they send is passed
    /// on either. (Servers from before this field said so with `gagged`.)
    #[serde(default)]
    pub listen_only: bool,
    #[serde(default)]
    pub viewers: Vec<String>,
}

/// The m-lines of a `voice_offer` that wait for this client's screen.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ScreenSlots {
    pub video: String,
    #[serde(default)]
    pub audio: Option<String>,
}

/// Everything a member is told on arrival, and again whenever what they may
/// see changes: the client rebuilds from it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Ready {
    pub me: Member,
    pub server: ServerInfo,
    #[serde(default)]
    pub channels: Vec<Channel>,
    #[serde(default)]
    pub members: Vec<Member>,
    #[serde(default)]
    pub voice: Vec<VoiceState>,
    #[serde(default)]
    pub prefs: BTreeMap<String, String>,
    #[serde(default)]
    pub groups: Vec<Group>,
    #[serde(default)]
    pub dms: Vec<Dm>,
    #[serde(default)]
    pub blocked: Vec<String>,
    #[serde(default)]
    pub dm_open: bool,
    #[serde(default)]
    pub soundboard: Soundboard,
    #[serde(default)]
    pub file_key: String,
    #[serde(default)]
    pub storage: Option<Storage>,
}

/// A frame from the server.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Frame {
    Challenge {
        v: u32,
        server: ServerInfo,
        nonce: String,
        sig: String,
    },
    Ready(Box<Ready>),
    Error {
        code: String,
        #[serde(default)]
        message: String,
        /// Id of the request this error refers to.
        #[serde(default, rename = "ref")]
        reference: Option<String>,
    },
    Message {
        m: Message,
    },
    History {
        channel: String,
        messages: Vec<Message>,
        #[serde(default)]
        more: bool,
        #[serde(default)]
        more_after: bool,
    },
    Messages {
        channel: String,
        messages: Vec<Message>,
        #[serde(default)]
        gone: Vec<String>,
    },
    /// The text of a message was replaced. The frame does not name the
    /// author, so whoever keeps the message checks the new signature with
    /// [`crate::verify::edited`].
    Edited {
        channel: String,
        id: String,
        content: String,
        #[serde(default)]
        meta: Option<String>,
        edit: Edit,
    },
    FileTicket {
        id: String,
        url: String,
    },
    /// An ephemeral message. Only ever passed on when its author signed it
    /// and it is of now.
    Eph {
        e: Ephemeral,
    },
    /// The ephemeral message `id` went to `to` other people; with `relay`,
    /// its files are awaited.
    EphSent {
        id: String,
        to: u64,
        relay: bool,
    },
    /// A piece of a file of an ephemeral message. Put together and checked
    /// with [`crate::ephemeral::Incoming`].
    EphPiece {
        id: String,
        file: u32,
        at: u64,
        data: String,
    },
    /// To the sender: the last piece was passed on.
    EphAck {
        id: String,
    },
    /// The files of `id` will not (all) arrive, or go out; `reason` in a word.
    EphEnd {
        id: String,
        #[serde(default)]
        reason: String,
    },
    Files {
        channel: String,
        entries: Vec<FileEntry>,
    },
    FileChanged {
        channel: String,
        msg: String,
        files: Vec<FileRef>,
    },
    /// Someone reacted or took a reaction back. Only ever passed on with a
    /// signature that holds.
    Reaction {
        channel: String,
        id: String,
        user: String,
        emoji: String,
        on: bool,
        ts: i64,
        sig: String,
    },
    /// Who reacted to a message. The frame does not name the channel, so
    /// whoever asked checks each with [`crate::verify::reaction_item`].
    Reactions {
        id: String,
        items: Vec<Reaction>,
    },
    Dm {
        dm: Dm,
    },
    DmSettings {
        blocked: Vec<String>,
        dm_open: bool,
    },
    /// Someone asks for this user's attention. Only ever passed on with a
    /// signature by `from` that names this user, and with a text of one
    /// line and at most [`MAX_POKE_TEXT`] characters.
    Poke {
        from: String,
        id: String,
        ts: i64,
        #[serde(default)]
        text: String,
        sig: String,
    },
    /// The poke with this id reached its receiver's devices.
    Poked {
        id: String,
    },
    Acl {
        channel: String,
        lists: BTreeMap<String, Vec<String>>,
    },
    Read {
        channel: String,
        seq: i64,
    },
    Notify {
        scope: String,
        #[serde(default)]
        level: Option<String>,
    },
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
    Acted {
        id: String,
    },
    Members {
        members: Vec<MemberName>,
    },
    /// A message is gone. `verified`: whether `by` signed the deletion
    /// (filled in here). The server can make a message disappear either
    /// way; what it cannot do is say who did it.
    Deleted {
        channel: String,
        id: String,
        by: String,
        ts: i64,
        sig: String,
        #[serde(skip)]
        verified: bool,
    },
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
        #[serde(default)]
        more: bool,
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
    VoiceAnswer {
        sdp: String,
    },
    VoiceOffer {
        sdp: String,
        #[serde(default)]
        screen: Option<ScreenSlots>,
    },
    ScreenCodecs {
        accepts: Vec<String>,
    },
    VoiceClosed {
        #[serde(default)]
        reason: String,
    },
    /// Who sits at a table this session joined, in the order they sat
    /// down. Empty: the table is over for this connection (it left, was
    /// taken off, or tables were switched off). Frames about tables this
    /// session never asked to join are not passed on.
    Table {
        id: String,
        channel: String,
        users: Vec<String>,
    },
    /// What someone at the table sent. Only passed on for a table this
    /// session sits at, from someone the last `table` named, with `data`
    /// decoded into `bytes` (at most [`MAX_TABLE_DATA`]).
    TableData {
        id: String,
        from: String,
        /// Base64 as the server sent it; emptied once it is decoded.
        data: String,
        /// `data`, decoded. Not from the server: filled in here.
        #[serde(skip)]
        bytes: Vec<u8>,
    },
    /// A frame of a type this version does not know. Skipped, not an
    /// error: the protocol grows.
    #[serde(other)]
    Unknown,
}

impl Frame {
    /// Reads one text frame. `Err` says why not, in a few words.
    pub fn parse(text: &str) -> std::result::Result<Frame, String> {
        serde_json::from_str(text).map_err(|e| crate::error::brief(&e.to_string(), 200))
    }
}
