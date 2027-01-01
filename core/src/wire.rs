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

use crate::dm::Seal;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    Text,
    Voice,
    Dm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Member,
    Regular,
    Mod,
    Admin,
    Owner,
    /// A role this program does not know. A server may come to have roles
    /// it was not written for, and a `ready` that names one must still be
    /// read: such a member ranks below everyone, so nothing is offered or
    /// shown on the strength of a word that is not understood.
    #[serde(other)]
    Unknown,
}

impl Role {
    /// Where a role stands: whoever acts on a person by their role acts
    /// only on someone below them.
    fn rank(self) -> u8 {
        match self {
            Role::Unknown => 0,
            Role::Member => 1,
            Role::Regular => 2,
            Role::Mod => 3,
            Role::Admin => 4,
            Role::Owner => 5,
        }
    }
}

impl Ord for Role {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.rank().cmp(&other.rank())
    }
}

impl PartialOrd for Role {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Characters of the line a poke may carry; the server holds senders to
/// the same.
pub const MAX_POKE_TEXT: usize = 100;

/// How large the parts of what a server says may be, in bytes, for it to
/// be kept: several times what an honest server sends (a name is 32
/// characters there, a text 4000, a topic 200, a member in 50 groups). A
/// frame may be 16 MB, and a member, a channel and a message are each kept
/// by the thousand: without these a server could have megabytes kept for
/// every one of them.
pub const MAX_ID_BYTES: usize = 64;
pub const MAX_NAME_BYTES: usize = 512;
pub const MAX_TOPIC_BYTES: usize = 4096;
pub const MAX_TEXT_BYTES: usize = 128 * 1024;
pub const MAX_META_BYTES: usize = 64 * 1024;
/// Entries of a list within one record: a member's groups, what may be
/// done in a channel, who watches a screen, the files and the kinds of
/// reaction of a message.
pub const MAX_LISTED: usize = 256;

/// Whether these are ids as far as their length goes.
fn ids<'a>(ids: impl IntoIterator<Item = &'a String>) -> bool {
    ids.into_iter().all(|id| id.len() <= MAX_ID_BYTES)
}

// ------------------------------------------------------------------ sent

/// A frame from the client. The signed ones are easier made with the
/// methods of [`crate::Handle`], which sign.
#[derive(Debug, Clone, Serialize, Deserialize)]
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
    /// The unsigned frames of servers from before `act` (no feature `act`
    /// in the server's list), as the web client sends them to such a
    /// server: [`crate::Handle::act_unsigned`]. A server that has `act`
    /// refuses them.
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
        #[serde(skip_serializing_if = "Option::is_none")]
        max_uses: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        expires_in: Option<i64>,
    },
    SetRole {
        user: String,
        role: Role,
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
    /// States that this identity has a client that opens sealed messages
    /// (feature `dm_enc`). A session does so by itself.
    DmKey(DmKey),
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
    /// Puts one of my conversations away, or takes it out again (feature
    /// `archive`). `seq`: the newest message I have of it, so that one on
    /// its way brings it back at once.
    DmArchive {
        channel: String,
        on: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        seq: Option<i64>,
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
    /// `""`: of every channel, for admins (feature `files_all`).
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
    /// `call`: this client's own name for the join (feature `call`), which
    /// comes back with all that is said of it.
    VoiceJoin {
        channel: String,
        sdp: String,
        call: String,
    },
    VoiceSdp {
        sdp: String,
    },
    VoiceLeave,
    VoiceState {
        muted: bool,
        deafened: bool,
    },
    /// `title`: what the share shows, on a server that lists
    /// `screen_title` ([`schatter_proto::screen_title_ok`]). `layers`: the
    /// sizes this client can send it in, the high one among them, on a
    /// server that lists `simulcast`.
    ScreenStart {
        audio: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        layers: Vec<Layer>,
    },
    ScreenStop,
    /// What the running share shows (feature `screen_title`); empty for
    /// nothing any more.
    ScreenTitle {
        title: String,
    },
    ScreenWatch {
        user: String,
        watch: bool,
    },
    /// Watches a camera, or a screen, of someone in the same voice channel
    /// (feature `camera`). A screen is asked for with
    /// [`Request::ScreenWatch`], which every server takes, but where a
    /// `layer` goes with it: the largest size there is use for, on a server
    /// that lists `simulcast`.
    Watch {
        user: String,
        kind: Video,
        on: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        layer: Option<Layer>,
    },
    /// Turns the camera on (feature `camera`): a `camera` slot follows in a
    /// `voice_offer`. `layers` as for a screen.
    CameraStart {
        #[serde(skip_serializing_if = "Vec::is_empty")]
        layers: Vec<Layer>,
    },
    CameraStop,
    /// A still of the camera that is on, for everyone in the call: base64
    /// of a JPEG ([`schatter_proto::still_ok`]).
    CameraSnap {
        data: String,
    },
    /// Sets (base64 of a PNG, JPEG or GIF, a wide band within
    /// `limits.card*`) or removes the picture behind the own card
    /// (feature `card`).
    SetCard {
        #[serde(skip_serializing_if = "Option::is_none")]
        data: Option<String>,
    },
    /// Opens one of one's cases (feature `cases`). Answered with
    /// `case_opened` and a `cases` that adds the item; what is in it is
    /// the server's to roll.
    CaseOpen,
    /// Wear the own item `id`, or none.
    CaseWear {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// Throw the own item `id` away.
    CaseDrop {
        id: String,
    },
    /// Fuse `limits.case_craft` own items of one tier, none of them worn,
    /// into one of the next (feature `case_craft`). Answered with
    /// `case_crafted` and as many `cases`, each of which takes one of them
    /// away and the last of which adds the new one.
    CaseCraft {
        ids: Vec<String>,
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
/// The rarest tier of an item; a tier is its rank, from 0.
pub const MAX_TIER: u32 = 4;
/// The highest heat of an item, in per mille.
pub const MAX_HEAT: u32 = 1000;
/// Items of one member that a session holds and passes on, whatever a
/// server lists, announces as its limit or adds one by one. This side's
/// own bound: a server holds a member to 640.
pub const MAX_ITEMS: usize = 1024;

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
    /// Says that a member is a program, or takes it back (feature `bot`):
    /// admins, about someone below them.
    Bot {
        user: String,
        on: bool,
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
    /// Switches cases on or off, and names the group whose members earn
    /// them (`""`: none). Feature `cases_switch`; the owner's.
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
    /// Switches guest mode on or off (feature `guests`; the owner's).
    /// With `on`: `promote` makes every member there is a regular, and
    /// `lobby` names a voice channel to make that guests can see.
    Guests {
        on: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        promote: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lobby: Option<String>,
    },
}

// -------------------------------------------------------------- received

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// Whether guest mode is on: whoever is only a [`Role::Member`] sees
    /// the channels opened to guests, from when they joined, and little
    /// else. Feature `guests`; a server without it has no guests.
    #[serde(default)]
    pub guests: bool,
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

    /// Whether someone of `role` is a guest here: who only joined, while
    /// guest mode is on. A role this client does not know is none: what
    /// one may do is the server's to say.
    pub fn is_guest(&self, role: Role) -> bool {
        self.guests && self.has("guests") && role == Role::Member
    }
}

/// The server's limits. A server that names none has those of the first
/// version of the protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Limits {
    pub content: usize,
    pub meta: usize,
    pub name: usize,
    pub channel_name: usize,
    /// The server's own name, in characters.
    pub server_name: usize,
    /// The reason given to a time-out, kick or ban, in characters.
    pub reason: usize,
    pub avatar: usize,
    pub avatar_side: u32,
    pub upload: u64,
    pub upload_chunk: usize,
    pub files_per_msg: usize,
    pub screen_mbit: u32,
    /// What the server passes on of one camera, in kbit/s, and how many
    /// screens and cameras one can watch at once; 0 where it does not say.
    pub camera_kbit: u32,
    pub watched: usize,
    /// Bytes all files of one ephemeral message may have together; 0 where
    /// the server takes ephemeral messages without files, or none.
    pub eph_files: u64,
    /// Bytes of one piece of such a file.
    pub eph_piece: usize,
    /// Bytes of the picture behind a card, and the most pixels it is wide
    /// and high; 0 where the server has no cards.
    pub card: usize,
    pub card_width: u32,
    pub card_height: u32,
    /// Unopened cases and items a member holds at most, the minutes in
    /// voice that give a case, the cases a day gives and the owner gives
    /// at once; 0 where the server has no cases.
    pub cases: u32,
    pub items: usize,
    pub case_minutes: u32,
    pub cases_daily: u32,
    pub case_gift: u32,
    /// Items of one tier that are fused into one of the next; 0 where the
    /// server fuses none.
    pub case_craft: usize,
    /// Commands a bot's message offers at most, and the characters of one;
    /// 0 where the server knows no bots.
    pub commands: usize,
    pub command: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            content: 4000,
            meta: 4096,
            name: 32,
            channel_name: 48,
            server_name: 48,
            reason: 200,
            avatar: 256 * 1024,
            avatar_side: 1024,
            upload: 0,
            upload_chunk: 512 * 1024,
            files_per_msg: 10,
            screen_mbit: 1,
            camera_kbit: 0,
            watched: 0,
            eph_files: 0,
            eph_piece: 192 * 1024,
            card: 0,
            card_width: 0,
            card_height: 0,
            cases: 0,
            items: 0,
            case_minutes: 0,
            cases_daily: 0,
            case_gift: 0,
            case_craft: 0,
            commands: 0,
            command: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Member {
    pub id: String,
    pub name: String,
    pub role: Role,
    #[serde(default)]
    pub online: bool,
    #[serde(default)]
    pub gone: bool,
    /// A program, not a person: an admin of the server said so (feature
    /// `bot`). The server's word, as a role is.
    #[serde(default)]
    pub bot: bool,
    #[serde(default)]
    pub muted_until: Option<i64>,
    #[serde(default)]
    pub groups: Vec<String>,
    #[serde(default)]
    pub avatar: Option<String>,
    /// The picture they uploaded for the top of their card:
    /// `/api/avatar/{card}`. Only ever a hash: anything else a server
    /// puts here is taken out before it is passed on.
    #[serde(default)]
    pub card: Option<String>,
    /// The item they wear. Only ever within its ranges; see [`Skin`].
    #[serde(default)]
    pub skin: Option<Skin>,
    /// Their statement that they have a client that opens sealed messages
    /// (feature `dm_enc`). A session reads it: [`crate::dm`].
    #[serde(default)]
    pub dm_key: Option<DmKey>,
}

/// Who signed it has a client that opens sealed messages up to the form
/// `enc`, as of `ts`, on one server ([`schatter_proto::dm_key_payload`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DmKey {
    pub enc: u32,
    pub ts: i64,
    pub sig: String,
}

impl DmKey {
    /// Whether it is what such a statement can be.
    pub fn sound(&self) -> bool {
        self.enc >= 1
            && (0..=schatter_proto::MAX_TIME_MS).contains(&self.ts)
            && schatter_proto::is_hex(&self.sig, 128)
    }
}

/// What an item looks like follows from these three; how is the
/// program's business. `tier` is a rank from 0, the commonest, to
/// [`MAX_TIER`]; `heat` is 0 to [`MAX_HEAT`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skin {
    pub tier: u32,
    pub seed: u32,
    pub heat: u32,
}

impl Member {
    /// Whether this is no larger than a member can be.
    pub fn sound(&self) -> bool {
        ids([&self.id])
            && self.name.len() <= MAX_NAME_BYTES
            && self.groups.len() <= MAX_LISTED
            && ids(&self.groups)
            && ids(&self.avatar)
    }
}

impl MemberName {
    pub fn sound(&self) -> bool {
        ids([&self.id]) && self.name.len() <= MAX_NAME_BYTES
    }
}

impl Skin {
    /// Whether it is what an item can be.
    pub fn sound(&self) -> bool {
        self.tier <= MAX_TIER && self.heat <= MAX_HEAT
    }
}

/// An item out of a case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub tier: u32,
    pub seed: u32,
    pub heat: u32,
}

impl Item {
    /// Whether it is what an item can be: an id of a few letters and
    /// digits, a tier and a heat within their ranges.
    pub fn sound(&self) -> bool {
        Item::id_sound(&self.id) && self.tier <= MAX_TIER && self.heat <= MAX_HEAT
    }
}

impl Item {
    /// Whether `id` is what an item's id can be: a few letters and digits.
    pub fn id_sound(id: &str) -> bool {
        (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
    }
}

/// What this member has of cases apart from the items: what a `cases`
/// frame says each time something changes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaseCounts {
    /// Unopened cases.
    #[serde(default)]
    pub n: u32,
    /// Cases earned on this UTC day.
    #[serde(default)]
    pub today: u32,
    /// Milliseconds counted towards the next case.
    #[serde(default)]
    pub ms: u32,
    /// The id of the item worn; always one of those held.
    #[serde(default)]
    pub worn: Option<String>,
}

/// What this member has of cases, whole; told to them alone, in `ready`
/// and nowhere else.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaseState {
    /// Unopened cases.
    #[serde(default)]
    pub n: u32,
    /// Cases earned on this UTC day.
    #[serde(default)]
    pub today: u32,
    /// Milliseconds counted towards the next case.
    #[serde(default)]
    pub ms: u32,
    /// The id of the item worn; always one of `items`.
    #[serde(default)]
    pub worn: Option<String>,
    /// At most [`MAX_ITEMS`], each [`Item::sound`], no id twice.
    #[serde(default)]
    pub items: Vec<Item>,
}

impl CaseState {
    /// Whether a server may have meant this: no more items than there can
    /// be, each one an item, none twice, and what is worn among them.
    pub fn sound(&self) -> bool {
        let mut seen = std::collections::HashSet::new();
        self.items.len() <= MAX_ITEMS
            && self
                .items
                .iter()
                .all(|i| i.sound() && seen.insert(i.id.as_str()))
            && self.worn.as_deref().is_none_or(|worn| seen.contains(worn))
    }
}

impl Member {
    /// Takes out what a server said of a member's card that cannot be: a
    /// picture that is no hash, an item outside its ranges. The member is
    /// then shown as one who has neither.
    pub fn mend(&mut self) {
        if self
            .card
            .as_deref()
            .is_some_and(|hash| !schatter_proto::is_hex(hash, 64))
        {
            self.card = None;
        }
        if self.skin.is_some_and(|skin| !skin.sound()) {
            self.skin = None;
        }
        if self.dm_key.as_ref().is_some_and(|key| !key.sound()) {
            self.dm_key = None;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sound {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
    pub role: Role,
    pub file: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundSlots {
    pub member: u32,
    #[serde(rename = "mod")]
    pub moderator: u32,
    pub admin: u32,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Soundboard {
    pub slots: SoundSlots,
    pub sounds: Vec<Sound>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dm {
    pub channel: String,
    pub peer: String,
    #[serde(default)]
    pub last_seq: i64,
    #[serde(default)]
    pub read_seq: Option<i64>,
    /// Set while this person has put the conversation away (feature
    /// `archive`): the newest message they had of it then. It counts as
    /// archived for as long as `last_seq` is no later ([`Dm::archived`]).
    #[serde(default)]
    pub archived: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntry {
    pub seq: i64,
    pub id: String,
    pub actor: String,
    pub ts: i64,
    pub at: i64,
    pub act: String,
    #[serde(default)]
    pub sig: Option<String>,
    /// Whether `actor` signed this entry (see [`crate::verify::audit`]):
    /// `None` where nothing is signed, so that only the server says the
    /// actor did it. Not from the server: filled in here.
    #[serde(skip_deserializing)]
    pub verified: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberName {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub gone: bool,
    #[serde(default)]
    pub bot: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Whether it is opened to guests by a list of its own.
    #[serde(default)]
    pub guests: bool,
}

impl Channel {
    /// Whether this is no larger than a channel can be.
    pub fn sound(&self) -> bool {
        ids([&self.id])
            && self.name.len() <= MAX_NAME_BYTES
            && self.topic.len() <= MAX_TOPIC_BYTES
            && self.can.len() <= MAX_LISTED
            && ids(&self.can)
    }

    pub fn can(&self, perm: &str) -> bool {
        self.can.iter().any(|p| p == perm)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRef {
    pub id: String,
    pub h: String,
    pub n: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub id: String,
    /// Which channel it is in: always there in the list of all channels,
    /// and never in that of one.
    #[serde(default)]
    pub channel: Option<String>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Storage {
    pub used: i64,
    pub quota: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    #[serde(skip_deserializing)]
    pub verified: bool,
    /// How it came: in the clear, or sealed ([`crate::dm`]). `content` and
    /// `meta` are what was inside where it was opened. Filled in here.
    #[serde(skip_deserializing, skip_serializing_if = "Seal::is_plain")]
    pub seal: Seal,
    /// Of one in an encrypted channel that is [`Seal::Shut`]: why. Filled in
    /// here.
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub shut: Option<Shut>,
    /// Of one that was opened there: the stretch of the channel's life it was
    /// written in, which rises with the order of the messages. Of one without
    /// a key ([`Shut::NoKey`]) what its author says it was.
    #[serde(skip)]
    pub epoch: Option<schatter_mls::At>,
}

/// The `meta` of a message that offers `commands` as buttons, for a bot to
/// send with [`crate::Session::say`]. `None` where a server would refuse
/// it: none or too many, one twice, or one that is no command
/// ([`schatter_proto::command_ok`]).
pub fn commands_meta(commands: &[&str]) -> Option<String> {
    let meta = serde_json::json!({ "cmds": commands }).to_string();
    (!commands.is_empty() && commands_in(Some(&meta)).len() == commands.len()).then_some(meta)
}

/// The commands a message's `meta` offers. A list with something wrong in
/// it is none at all: no honest server passed it on. Whether they are to
/// be offered is another question: [`crate::State::commands_of`].
pub fn commands_in(meta: Option<&str>) -> Vec<String> {
    #[derive(Deserialize)]
    struct Offer {
        #[serde(default)]
        cmds: Vec<String>,
    }
    let Some(Offer { cmds }) = meta.and_then(|m| serde_json::from_str(m).ok()) else {
        return Vec::new();
    };
    let sound = cmds.len() <= schatter_proto::MAX_COMMANDS
        && cmds
            .iter()
            .enumerate()
            .all(|(n, c)| schatter_proto::command_ok(c) && !cmds.iter().take(n).any(|o| o == c));
    if sound { cmds } else { Vec::new() }
}

impl Message {
    /// Whether this is no larger than a message can be.
    pub fn sound(&self) -> bool {
        ids([&self.id, &self.channel, &self.author])
            && self.content.len() <= MAX_TEXT_BYTES
            && self.meta.as_ref().is_none_or(|m| m.len() <= MAX_META_BYTES)
            && self.sig.len() <= 128
            && self.edit.as_ref().is_none_or(|e| e.sig.len() <= 128)
            && self.reactions.len() <= MAX_LISTED
            && self.reactions.iter().all(|r| r.e.len() <= MAX_ID_BYTES)
            && self.files.len() <= MAX_LISTED
            && self
                .files
                .iter()
                .all(|f| ids([&f.id, &f.h]) && f.n.len() <= MAX_NAME_BYTES)
    }
}

/// An ephemeral message: passed on to whoever was connected, kept by
/// nobody. A [`crate::Session`] passes on only those its author signed and
/// that are of now; see [`crate::ephemeral`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    /// As of a [`Message`].
    #[serde(skip_deserializing, skip_serializing_if = "Seal::is_plain")]
    pub seal: Seal,
    /// What opens its files, where they come sealed: for
    /// [`crate::ephemeral::Incoming::of`].
    #[serde(skip)]
    pub parts: Option<crate::dm::Parts>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    pub ts: i64,
    pub sig: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionCount {
    pub e: String,
    pub n: u32,
    #[serde(default)]
    pub me: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reaction {
    pub user: String,
    pub emoji: String,
    pub ts: i64,
    pub sig: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    /// What they say their screen shows. Only ever
    /// [`schatter_proto::screen_title_ok`] and only while `screen` in a
    /// channel:
    /// anything else a server puts here is taken out before it is passed
    /// on ([`VoiceState::mend`]). The sharer's word, and the server's that
    /// it is theirs: nobody signs it.
    #[serde(default)]
    pub title: Option<String>,
    /// Their camera is on in this channel, and who chose to watch it.
    #[serde(default)]
    pub camera: bool,
    #[serde(default)]
    pub camera_viewers: Vec<String>,
}

/// A picture that moves, of someone in a voice channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Video {
    Screen,
    Camera,
}

/// A size a picture is sent in (feature `simulcast`), from the smallest to
/// the largest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Layer {
    #[serde(rename = "l")]
    Low,
    #[serde(rename = "m")]
    Mid,
    #[serde(rename = "h")]
    High,
}

impl Layer {
    /// What it is called in a session description.
    pub fn name(self) -> &'static str {
        match self {
            Layer::Low => "l",
            Layer::Mid => "m",
            Layer::High => "h",
        }
    }
}

/// There are three, and a list of them names each once.
fn layers_fit(layers: &[Layer]) -> bool {
    layers.len() <= 3 && !layers.is_empty()
}

/// The bytes of a camera's still, if what a server passed on is one: a
/// small JPEG that does not unpack into a large picture
/// ([`schatter_proto::still_ok`]).
pub fn read_still(data: &str) -> Option<Vec<u8>> {
    use base64::Engine as _;
    if data.len() > schatter_proto::MAX_STILL_LEN.div_ceil(3) * 4 {
        return None;
    }
    base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()
        .filter(|jpeg| schatter_proto::still_ok(jpeg))
}

/// A still as it goes to the server; `None` for what it would refuse.
pub fn write_still(jpeg: &[u8]) -> Option<String> {
    use base64::Engine as _;
    schatter_proto::still_ok(jpeg).then(|| base64::engine::general_purpose::STANDARD.encode(jpeg))
}

impl VoiceState {
    pub fn sound(&self) -> bool {
        ids([&self.user])
            && ids(&self.channel)
            && self.viewers.len() <= MAX_LISTED
            && ids(&self.viewers)
            && self.camera_viewers.len() <= MAX_LISTED
            && ids(&self.camera_viewers)
    }

    /// Takes out a title that cannot be: longer than a title is, not one
    /// line, with what turns a line around, or of nobody's share (they
    /// share nothing, or are in no channel). They are then shown as
    /// sharing without one. A program shows a title beside a name, so it
    /// is held to what a server holds the sharer to.
    ///
    /// Nor has someone in no channel a camera on, or one that is off a
    /// viewer.
    pub fn mend(&mut self) {
        self.camera &= self.channel.is_some();
        if !self.camera {
            self.camera_viewers = Vec::new();
        }
        let shares = self.screen && self.channel.is_some();
        if self
            .title
            .as_deref()
            .is_some_and(|title| !shares || !schatter_proto::screen_title_ok(title))
        {
            self.title = None;
        }
    }
}

impl Group {
    pub fn sound(&self) -> bool {
        ids([&self.id]) && self.name.len() <= MAX_NAME_BYTES && ids(&self.color)
    }
}

/// The m-lines of a `voice_offer` that wait for this client's screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenSlots {
    pub video: String,
    #[serde(default)]
    pub audio: Option<String>,
}

/// The m-line of a `voice_offer` that waits for this client's camera.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CameraSlots {
    pub video: String,
}

/// Everything a member is told on arrival, and again whenever what they may
/// see changes: the client rebuilds from it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// What this member has of cases; absent on a server without them.
    /// Only ever [`CaseState::sound`].
    #[serde(default)]
    pub cases: Option<CaseState>,
    /// The group whose members earn cases.
    #[serde(default)]
    pub cases_group: Option<String>,
    /// What the call was called that this member is in, on whichever
    /// connection: see [`crate::lifeline::OwnCalls`].
    #[serde(default)]
    pub call: Option<String>,
    /// Which conversations are sealed. Not from the server: filled in by
    /// the session this came through.
    #[serde(skip)]
    pub seals: Option<crate::dm::Seals>,
}

impl Ready {
    /// Takes out what cannot be, of every member, of one's own cases
    /// (see [`Member::mend`]), of what a share is called
    /// ([`VoiceState::mend`]) and of one's conversations; what is left is
    /// as a server without it would have said it.
    pub fn mend(&mut self) {
        self.me.mend();
        // A name no client can have given is still a call of someone else.
        if self
            .call
            .as_deref()
            .is_some_and(|id| !schatter_proto::valid_id(id))
        {
            self.call = Some(String::new());
        }
        for member in &mut self.members {
            member.mend();
        }
        // A conversation has the id its two people give it and no other:
        // under another id a server could show what someone signed in a
        // channel as said to one alone.
        let (server, me) = (&self.server.id, &self.me.id);
        self.dms.retain(|dm| {
            dm.sound() && dm.channel == schatter_proto::dm_channel_id(server, me, &dm.peer)
        });
        for dm in &mut self.dms {
            dm.mend();
        }
        // Nothing larger than it can be: see [`MAX_NAME_BYTES`].
        self.members.retain(Member::sound);
        self.channels.retain(Channel::sound);
        self.voice.retain(VoiceState::sound);
        self.voice.iter_mut().for_each(VoiceState::mend);
        self.groups.retain(Group::sound);
        self.blocked.retain(|id| id.len() <= MAX_ID_BYTES);
        if self.cases.as_ref().is_some_and(|cases| !cases.sound()) {
            self.cases = None;
        }
        if self
            .cases_group
            .as_deref()
            .is_some_and(|group| group.is_empty() || group.len() > 64)
        {
            self.cases_group = None;
        }
    }
}

// ---------------------------------------------------- encrypted channels
//
// What a session says of them ([`crate::enc`]), and all a program needs to
// show them. A program in another language gets the same as JSON.

/// Why a message in an encrypted channel does not open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Shut {
    /// Its key is on the way: it comes again once that is here
    /// ([`News::Opened`]).
    Wait,
    /// Written while this device was not in the channel.
    NoKey,
    /// Written in another group: the server has split the channel.
    Split,
    /// Whoever it is said to be from was not in the channel then.
    Author,
    /// It was put there later, under a key that is over.
    Old,
    /// It was not encrypted.
    Form,
    Damaged,
}

/// How an encrypted channel stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Access {
    Open,
    /// It is being caught up with; or, with `keeper`, it waits for a keeper
    /// to let this person in again. What is written is kept and goes out
    /// once it is open.
    Waiting {
        keeper: bool,
    },
    /// The server no longer has what happened while this device was away, and
    /// these people are new since. It can be read; nothing is written until
    /// the person says that this is right ([`crate::Handle::accept`], with
    /// the names they were shown).
    Unproven {
        strangers: Vec<String>,
    },
    /// This person is not in it any more, and why. `None`: nothing is known
    /// of them having been in.
    Closed {
        why: Option<Ended>,
    },
    /// Nothing is written until a keeper repairs it
    /// ([`crate::Handle::restart`]).
    Broken {
        why: Broken,
    },
}

/// How a channel ended for this person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "how", rename_all = "snake_case")]
pub enum Ended {
    /// `by` signed it, if that came along.
    TakenOut {
        by: Option<String>,
    },
    Deleted {
        by: String,
    },
    /// By their own press, here or on another device.
    Left,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Broken {
    /// The server was set back to an earlier state.
    SetBack,
    /// The server passed on a change that nobody may make.
    Rules,
    /// What the server shows does not fit what happened.
    Split,
    /// Too many keys for this device. No repair helps, only a new channel.
    Full,
    /// This device cannot write down its keys: see [`News::Trouble`].
    Storage,
}

/// An encrypted channel as it is now.
///
/// **Nothing takes the place of one that vanished by itself.** Where the one
/// that is open goes away, a program shows that and why, and has no field to
/// write in until the person picks a channel. Otherwise a server could choose
/// the moment in which the next line goes into another one, in the clear. Its
/// row may be gone from [`crate::State::channels`]: what counts is
/// [`crate::State::encrypted`], which has it for as long as the program runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Encrypted {
    pub channel: String,
    /// What it was called last, for one the server no longer lists.
    pub name: String,
    pub access: Access,
    /// The server no longer lists it, and nobody is seen to have deleted it
    /// or taken this person out. To be said at the top of the list until the
    /// person lets go of it ([`crate::Handle::forget_channel`]).
    pub missing: bool,
    /// Who can read it: out of the channel itself, not the server's word.
    /// Empty where this device is not in.
    pub readers: Vec<Reader>,
    /// 30 digits in six groups. Two who see the same at the same time are in the same
    /// channel.
    pub code: String,
    /// Whether this person is a keeper: lets in, takes out, names keepers
    /// and repairs.
    pub keeper: bool,
    /// On the server's list and not in the channel: to be let in again. Known
    /// once the list was asked for ([`Request::AclGet`]).
    pub waiting: Vec<String>,
    /// For a keeper: whom a repair lets in again, oneself included.
    pub repair: Vec<String>,
    /// From where on this device can read: for [`crate::State::older`].
    #[serde(skip)]
    pub reads_from: Option<schatter_mls::At>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reader {
    pub user: String,
    pub keeper: bool,
    pub devices: Vec<Gadget>,
}

/// A device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Gadget {
    /// What it is known by.
    pub key: String,
    /// One of [`schatter_proto::DEVICE_KINDS`]: its own word, no more.
    pub kind: String,
    /// When it was made, by its own clock.
    pub ts: i64,
    /// It is this one.
    pub here: bool,
    /// Of one's own: when the server last saw it, if it says so (unix ms).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seen: Option<i64>,
}

/// A line in the channel between the messages, made by this device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Line {
    /// When this device learned of it (unix ms).
    pub at: i64,
    /// It stands after the message with this `seq`, or before all where that
    /// is 0. Filled in by [`crate::State::lines`].
    pub after: i64,
    /// The stretch of the channel's life it began: it stands before the
    /// messages of that one.
    #[serde(skip)]
    pub epoch: Option<schatter_mls::At>,
    #[serde(flatten)]
    pub what: What,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum What {
    LetIn {
        by: String,
        who: Vec<String>,
    },
    /// "is no longer in this channel", and by whom is not said: the device that
    /// did it may have been asked to by the server, and nobody can tell.
    TakenOut {
        who: Vec<String>,
    },
    Device {
        user: String,
        kind: String,
    },
    DeviceGone {
        user: String,
        kind: String,
    },
    Keeper {
        by: String,
        who: String,
    },
    KeeperGone {
        who: String,
    },
    Restarted {
        by: String,
    },
    /// This device could not follow for a while: what was written meanwhile
    /// stays closed here.
    Missed,
    /// To keepers: a device of `user` could not take a change, by whom if
    /// that is known.
    Bad {
        user: String,
        by: Option<String>,
    },
}

/// Why there are no encrypted channels here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Trouble {
    /// What is kept is sealed with a key that was not given.
    Locked,
    /// Another program uses the same folder.
    InUse,
    /// The disk is full, or does not let itself be written.
    Storage,
}

/// What a session has to say of encrypted channels. [`crate::State`] takes in
/// all but the last two kinds.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "e", rename_all = "snake_case")]
pub enum News {
    /// Whenever anything of it changed.
    Channel(Encrypted),
    /// Each as it happens, and those that are kept once more with every
    /// connection: [`crate::State`] has each once.
    Line {
        channel: String,
        line: Line,
    },
    /// Messages that were [`Shut::Wait`], as they are now: in place of those
    /// that were passed on.
    Opened {
        channel: String,
        messages: Vec<Message>,
    },
    /// So many unread messages from before this connection call this person;
    /// `more`: at least, for there are more than were looked at. What comes
    /// from here on says so itself ([`Message::ping`]).
    Unread {
        channel: String,
        mentions: u32,
        more: bool,
    },
    /// One's own devices on this server. `new`: those the person is to be
    /// told of.
    Devices {
        devices: Vec<Gadget>,
        new: Vec<String>,
    },
    /// These people have no device that can be let in.
    NoDevice {
        channel: String,
        users: Vec<String>,
    },
    Trouble {
        why: Trouble,
    },
}

/// A frame from the server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
        /// Of a refused join: what that was called.
        #[serde(default)]
        call: Option<String>,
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
    /// [`crate::verify::edited`]. In a sealed conversation `content` and
    /// `meta` are what was signed, not what is to be read: that is in
    /// `opened`, if it opens as sealed by one of the two.
    Edited {
        channel: String,
        id: String,
        content: String,
        #[serde(default)]
        meta: Option<String>,
        edit: Edit,
        #[serde(skip)]
        opened: Option<crate::dm::Opened>,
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
        /// `""`: the list of all channels.
        channel: String,
        entries: Vec<FileEntry>,
        /// That list was cut at its newest.
        #[serde(default)]
        more: bool,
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
        #[serde(skip_deserializing)]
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
        /// Where to ask on from for older entries (`audit_get`'s
        /// `before`): the last entry the server read, which the reader
        /// may not have been shown. Servers from before it say nothing,
        /// and a client goes on from the last entry it has. The server's
        /// word, and only a place a log can have: the session leaves out
        /// one that is not above zero.
        #[serde(default)]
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
    /// `call` here, in the offer and at the end is what the join was called
    /// that this is about; absent on a server without the feature.
    VoiceAnswer {
        sdp: String,
        #[serde(default)]
        call: Option<String>,
    },
    VoiceOffer {
        sdp: String,
        #[serde(default)]
        screen: Option<ScreenSlots>,
        #[serde(default)]
        camera: Option<CameraSlots>,
        #[serde(default)]
        call: Option<String>,
    },
    ScreenCodecs {
        accepts: Vec<String>,
    },
    /// Someone watching this client's camera cannot show its codec.
    CameraCodecs {
        accepts: Vec<String>,
    },
    /// Which sizes of this client's screen or camera anyone looks at: the
    /// others need not be made.
    LayersWanted {
        kind: Video,
        layers: Vec<Layer>,
    },
    /// This client is now sent this size of `user`'s screen or camera, of
    /// the sizes it comes in.
    LayerShown {
        user: String,
        kind: Video,
        layer: Layer,
        layers: Vec<Layer>,
    },
    /// Of a hundred packets of media the server sent this client in the last
    /// second, how many were lost on the way. For clients that cannot tell
    /// that themselves; a call of this library can ([`crate::voice::Link`]).
    Line {
        lost: u8,
    },
    /// The latest still of someone's camera, in the call this client is
    /// in: always one [`read_still`] reads.
    CameraSnap {
        user: String,
        data: String,
    },
    VoiceClosed {
        #[serde(default)]
        reason: String,
        #[serde(default)]
        call: Option<String>,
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
    /// What this member has of cases changed: the counts and what is
    /// worn as they are now, and at most one item that is new (`add`, out
    /// of a case or fused) and the id of one that is gone (`drop`). The items held
    /// are those of the last `ready` with every such change since. Only
    /// passed on when that can be: `add` is [`Item::sound`] and not held,
    /// `drop` is held, no more than [`MAX_ITEMS`] are held after it, and
    /// what is worn is among them. `gained`: so many cases are new, `by`
    /// `time` in voice or as a `gift`.
    Cases {
        cases: CaseCounts,
        #[serde(default)]
        add: Option<Item>,
        #[serde(default)]
        drop: Option<String>,
        #[serde(default)]
        gained: Option<u32>,
        #[serde(default)]
        by: Option<String>,
    },
    /// What was in the case this session asked to open. Only passed on
    /// when it is [`Item::sound`]. It changes nothing held: the `cases`
    /// frame with the same item as `add` does.
    CaseOpened {
        item: Item,
    },
    /// What the items this session asked to fuse were made into. Only
    /// passed on when it is [`Item::sound`]. As with [`Frame::CaseOpened`],
    /// what is held changes with the `cases` frames, not with this.
    CaseCrafted {
        item: Item,
    },
    /// Of encrypted channels. Not from the server, though it stands among
    /// its frames: a session makes it ([`crate::enc`]).
    #[serde(skip_deserializing)]
    Encrypted(Box<News>),
    /// A frame that keeps the groups of encrypted channels going. A session
    /// takes it and never passes it on.
    #[serde(skip)]
    Mls {
        frame: Box<schatter_mls::wire::Frame>,
        /// When the server last saw each of the devices it lists, by key.
        seen: Vec<(String, i64)>,
    },
    /// This person is no longer in an encrypted channel, or it was deleted,
    /// with the signed action behind it. Taken by the session as well.
    #[serde(skip_serializing)]
    MlsGone {
        channel: String,
        #[serde(default)]
        act: Option<schatter_mls::wire::Act>,
    },
    /// A frame of a type this version does not know. Skipped, not an
    /// error: the protocol grows.
    #[serde(other)]
    Unknown,
}

/// What a server's `mls_…` frames may hold, where the machine that takes them
/// does not say so itself.
const MAX_GROUP_ACT: usize = 64 * 1024;
/// Commits taken out of one page of a log: the rest is asked for again.
const MAX_COMMITS: usize = 64;

/// What an `mls_ready` says of its devices beside what the groups need.
fn last_seen(text: &str) -> Vec<(String, i64)> {
    #[derive(Deserialize)]
    struct Device {
        key: String,
        #[serde(default)]
        seen: Option<i64>,
    }
    #[derive(Deserialize)]
    struct Devices {
        devices: Vec<Device>,
    }
    let all = serde_json::from_str::<Devices>(text).map_or(Vec::new(), |all| all.devices);
    let all = all.into_iter().take(MAX_LISTED);
    all.filter_map(|d| Some((d.key, d.seen?))).collect()
}

fn mls_fits(frame: &schatter_mls::wire::Frame) -> bool {
    use schatter_mls::rules::{MAX_DEVICES, MAX_PEOPLE};
    use schatter_mls::wire::Frame as Mls;
    match frame {
        // Ten of a person, and a few that a later server might allow.
        Mls::MlsReady { devices, channels } => {
            devices.len() <= 64
                && channels.len() <= MAX_LISTING
                && channels.iter().all(|c| id_fits(&c.channel))
        }
        Mls::MlsDue {
            users,
            devices,
            act,
            ..
        } => {
            list_fits(users, MAX_PEOPLE, MAX_ID)
                && list_fits(devices, MAX_DEVICES, MAX_ID)
                && act.as_ref().is_none_or(act_fits)
        }
        Mls::MlsPackages { packages, .. } => packages.len() <= MAX_DEVICES,
        Mls::MlsBad { hash, user, .. } => id_fits(hash) && id_fits(user),
        _ => true,
    }
}

fn act_fits(act: &schatter_mls::wire::Act) -> bool {
    id_fits(&act.id)
        && id_fits(&act.sig)
        && act.user.as_deref().is_none_or(id_fits)
        && act.act.len() <= MAX_GROUP_ACT
}

impl Frame {
    /// Reads one text frame. `Err` says why not, in a few words. A server
    /// that describes itself with more than any server sends is refused;
    /// the reactions a message brings are held to what live ones are
    /// ([`Message::mend`]).
    pub fn parse(text: &str) -> std::result::Result<Frame, String> {
        let mut frame: Frame =
            serde_json::from_str(text).map_err(|e| crate::error::brief(&e.to_string(), 200))?;
        // The server's own description is kept for good (a client saves
        // its name with its key), so one larger than any server sends is
        // refused whole. Members, channels and messages larger than they
        // can be are left out one by one (`sound`, and `State`).
        let server_fits = match &frame {
            Frame::Challenge { server, .. } | Frame::Server { server } => server.fits(),
            Frame::Ready(ready) => ready.server.fits(),
            _ => true,
        };
        if !server_fits {
            return Err("larger than any server sends".into());
        }
        match &mut frame {
            Frame::Unknown => {
                if let Ok(mut mls) = serde_json::from_str(text) {
                    let mut seen = Vec::new();
                    match &mut mls {
                        schatter_mls::wire::Frame::MlsLog { commits, .. } => {
                            commits.truncate(MAX_COMMITS);
                        }
                        schatter_mls::wire::Frame::MlsReady { .. } => seen = last_seen(text),
                        _ => {}
                    }
                    let mls = Box::new(mls);
                    frame = Frame::Mls { frame: mls, seen };
                }
            }
            Frame::Message { m } => m.mend(),
            Frame::History { messages, .. } | Frame::Messages { messages, .. } => {
                messages.iter_mut().for_each(Message::mend)
            }
            // Only the list of all channels says of a file which it is in,
            // and there one that does not say is left out. What is larger
            // than any server sends is refused whole ([`Frame::bounded`]).
            Frame::Files {
                channel, entries, ..
            } => {
                if channel.is_empty() {
                    entries.retain(|e| e.channel.as_deref().is_some_and(|c| !c.is_empty()));
                } else {
                    entries.iter_mut().for_each(|e| e.channel = None);
                }
            }
            _ => {}
        }
        Ok(frame)
    }

    /// Whether a frame that is only passed on, and holds nothing in the
    /// state, is within the bounds of what a server sends: every id and
    /// text, and every list of it. The other kinds are held to theirs by
    /// [`Frame::fits`], one by one. A server lists no more than a thousand
    /// invites or bans, two thousand files, a thousand blocked or a
    /// hundred entries of its log, so what has more than [`MAX_LISTING`]
    /// is not what any sends.
    pub fn bounded(&self) -> bool {
        match self {
            Frame::FileTicket { id, url } => id_fits(id) && url.len() <= MAX_URL,
            Frame::EphSent { id, .. } | Frame::EphAck { id } | Frame::Poked { id } => id_fits(id),
            Frame::EphPiece { id, data, .. } => {
                id_fits(id) && data.len() <= crate::ephemeral::MAX_PIECE.div_ceil(3) * 4
            }
            Frame::EphEnd { id, reason } => id_fits(id) && id_fits(reason),
            Frame::Files {
                channel, entries, ..
            } => {
                id_fits(channel)
                    && entries.len() <= MAX_LISTING
                    && entries.iter().all(FileEntry::fits)
            }
            Frame::FileChanged { .. } => self.fits(),
            Frame::DmSettings { blocked, .. } => list_fits(blocked, MAX_LISTING, MAX_ID),
            Frame::Acl { channel, lists } => {
                id_fits(channel)
                    && lists.len() <= MAX_LIST
                    && lists
                        .iter()
                        .all(|(k, v)| id_fits(k) && list_fits(v, MAX_LISTING, MAX_ID))
            }
            Frame::Read { channel, .. } | Frame::ChannelDeleted { id: channel } => id_fits(channel),
            Frame::Mls { frame, .. } => mls_fits(frame),
            Frame::MlsGone { channel, act } => {
                id_fits(channel) && act.as_ref().is_none_or(act_fits)
            }
            Frame::Notify { scope, level } => {
                id_fits(scope) && level.as_deref().is_none_or(id_fits)
            }
            Frame::Invites { invites } => {
                invites.len() <= MAX_LISTING
                    && invites
                        .iter()
                        .all(|i| id_fits(&i.code) && id_fits(&i.created_by))
            }
            Frame::Bans { bans } => {
                bans.len() <= MAX_LISTING
                    && bans.iter().all(|b| {
                        id_fits(&b.user)
                            && id_fits(&b.by)
                            && b.name.as_ref().is_none_or(|n| n.len() <= MAX_NAME)
                            && b.reason.as_ref().is_none_or(|r| r.len() <= MAX_TOPIC)
                    })
            }
            Frame::MemberInfo { info } => {
                id_fits(&info.user)
                    && info.name.len() <= MAX_NAME
                    && id_fits(&info.status)
                    && info.invite.as_deref().is_none_or(id_fits)
                    && info.invited_by.as_deref().is_none_or(id_fits)
            }
            Frame::Presence { presence } => id_fits(&presence.user),
            Frame::CameraSnap { user, .. } => id_fits(user),
            Frame::LayersWanted { layers, .. } => layers_fit(layers),
            Frame::Line { lost } => *lost <= 100,
            Frame::LayerShown {
                user,
                layer,
                layers,
                ..
            } => id_fits(user) && layers_fit(layers) && layers.contains(layer),
            Frame::ScreenCodecs { accepts } | Frame::CameraCodecs { accepts } => {
                list_fits(accepts, MAX_LIST, MAX_NAME)
            }
            Frame::Invite { code } => id_fits(code),
            Frame::Acted { id } => id_fits(id),
            // A page of the audit log is a hundred entries at most, and
            // what each says was held to 4 kB when it was done.
            Frame::Audit { entries, .. } => {
                entries.len() <= MAX_LISTING
                    && entries.iter().all(|e| {
                        id_fits(&e.id)
                            && id_fits(&e.actor)
                            && e.sig.as_deref().is_none_or(id_fits)
                            && e.act.len() <= MAX_META
                    })
            }
            _ => true,
        }
    }

    /// Whether what this frame carries for a client to keep is within the
    /// bounds below: every text, list and message of it.
    pub fn fits(&self) -> bool {
        match self {
            Frame::Challenge { server, .. } | Frame::Server { server } => server.fits(),
            Frame::Ready(ready) => ready.fits(),
            Frame::Message { m } => m.fits(),
            Frame::History {
                channel, messages, ..
            }
            | Frame::Messages {
                channel, messages, ..
            } => id_fits(channel) && messages.iter().all(Message::fits),
            Frame::Edited {
                channel,
                id,
                content,
                meta,
                edit,
                ..
            } => {
                id_fits(channel)
                    && id_fits(id)
                    && content.len() <= MAX_CONTENT
                    && meta.as_ref().is_none_or(|m| m.len() <= MAX_META)
                    && id_fits(&edit.sig)
            }
            Frame::FileChanged {
                channel,
                msg,
                files,
            } => id_fits(channel) && id_fits(msg) && files_fit(files),
            Frame::Member { member } => member.fits(),
            Frame::Members { members } => members
                .iter()
                .all(|m| id_fits(&m.id) && m.name.len() <= MAX_NAME),
            Frame::Channel { channel } => channel.fits(),
            Frame::Dm { dm } => dm.fits(),
            Frame::VoiceState { state } => state.fits(),
            Frame::Deleted {
                channel,
                id,
                by,
                sig,
                ..
            } => id_fits(channel) && id_fits(id) && id_fits(by) && id_fits(sig),
            _ => true,
        }
    }
}

// ---------------------------------------------------------------- bounds
//
// fix-07: what a client keeps of a server is bounded in count by
// `crate::state`; these bound each thing in size. They are far above what a
// server sends (`server/src/proto.rs`: names of 32 characters, 4000
// characters of text, 4 kB of meta, 50 groups a member, 20 kinds of
// reaction), so that a server of a later version still fits, and far below
// the 16 MB a frame may be.

/// Bytes of an id, a key, a hash or a signature.
pub const MAX_ID: usize = 256;
/// Bytes of a name: of a member, a channel, a group, a server.
pub const MAX_NAME: usize = MAX_NAME_BYTES;
/// Bytes of a channel's topic.
pub const MAX_TOPIC: usize = 1024;
/// Bytes of a message's text, and of its meta.
pub const MAX_CONTENT: usize = 64 * 1024;
pub const MAX_META: usize = 64 * 1024;
/// Files one message names, and bytes of the name of one.
pub const MAX_MSG_FILES: usize = 64;
pub const MAX_FILE_NAME: usize = 1024;
/// Entries of a short list: the groups of a member, what may be done in a
/// channel, the features of a server.
pub const MAX_LIST: usize = 256;
/// Who may watch one screen: everyone in a voice channel.
pub const MAX_VIEWERS: usize = 1024;
/// Entries of a listing a server sends whole: files, invites, bans, blocks.
pub const MAX_LISTING: usize = 4096;
/// Bytes of an address a server gives for an upload.
pub const MAX_URL: usize = 2048;
/// Groups of a server.
pub const MAX_GROUPS: usize = 1024;
/// Bytes of how a server describes the packages of its apps.
pub const MAX_PACKAGES: usize = 64 * 1024;
/// Different reactions kept on one message, and the longest, in bytes: an
/// emoji is a few. One that brings more has the rest left off.
pub const MAX_REACTIONS: usize = 64;
pub const MAX_EMOJI: usize = 64;

pub(crate) fn id_fits(id: &str) -> bool {
    id.len() <= MAX_ID
}

fn list_fits(list: &[String], most: usize, longest: usize) -> bool {
    list.len() <= most && list.iter().all(|s| s.len() <= longest)
}

fn files_fit(files: &[FileRef]) -> bool {
    files.len() <= MAX_MSG_FILES
        && files
            .iter()
            .all(|f| id_fits(&f.id) && id_fits(&f.h) && f.n.len() <= MAX_FILE_NAME)
}

fn package_fits(value: &Option<serde_json::Value>) -> bool {
    value
        .as_ref()
        .is_none_or(|v| serde_json::to_vec(v).is_ok_and(|b| b.len() <= MAX_PACKAGES))
}

impl Message {
    /// Whether it is within the bounds of a message: ids, text, meta and
    /// files. Its reactions are [`Message::mend`]ed rather than refused.
    pub fn fits(&self) -> bool {
        id_fits(&self.id)
            && id_fits(&self.channel)
            && id_fits(&self.author)
            && id_fits(&self.sig)
            && self.content.len() <= MAX_CONTENT
            && self.meta.as_ref().is_none_or(|m| m.len() <= MAX_META)
            && self.edit.as_ref().is_none_or(|e| id_fits(&e.sig))
            && files_fit(&self.files)
    }

    /// Holds the reactions it brings to what live ones are held to: none
    /// that is empty, longer than [`MAX_EMOJI`] or counted as nobody's, each
    /// once, at most [`MAX_REACTIONS`]. `me` stays the server's word: no
    /// signature says whether this user reacted.
    pub fn mend(&mut self) {
        let mut kept: Vec<ReactionCount> = Vec::new();
        for r in std::mem::take(&mut self.reactions) {
            if kept.len() == MAX_REACTIONS {
                break;
            }
            let ok = !r.e.is_empty() && r.e.len() <= MAX_EMOJI && r.n > 0;
            if ok && !kept.iter().any(|k| k.e == r.e) {
                kept.push(r);
            }
        }
        self.reactions = kept;
    }
}

impl FileEntry {
    pub fn fits(&self) -> bool {
        id_fits(&self.id)
            && self.channel.as_deref().is_none_or(id_fits)
            && self.folder.len() <= MAX_FILE_NAME
            && self.name.len() <= MAX_FILE_NAME
            && id_fits(&self.hash)
            && self.thumb.as_deref().is_none_or(id_fits)
            && self.mime.len() <= MAX_ID
            && id_fits(&self.uploader)
            && id_fits(&self.msg)
    }
}

impl Member {
    pub fn fits(&self) -> bool {
        id_fits(&self.id)
            && self.name.len() <= MAX_NAME
            && list_fits(&self.groups, MAX_LIST, MAX_ID)
            && self.avatar.as_deref().is_none_or(id_fits)
            && self.card.as_deref().is_none_or(id_fits)
    }
}

impl Channel {
    pub fn fits(&self) -> bool {
        id_fits(&self.id)
            && self.name.len() <= MAX_NAME
            && self.topic.len() <= MAX_TOPIC
            && list_fits(&self.can, MAX_LIST, MAX_NAME)
    }
}

impl Dm {
    /// Whether this is no larger than a conversation can be: its id and
    /// the other person's are ids. Its id is a hash of theirs, so a server
    /// that makes it so can name anything as the other person.
    pub fn sound(&self) -> bool {
        ids([&self.channel, &self.peer])
    }

    pub fn fits(&self) -> bool {
        id_fits(&self.channel) && id_fits(&self.peer)
    }

    /// Whether it is put away: nothing came into it since it was.
    pub fn archived(&self) -> bool {
        self.archived.is_some_and(|mark| self.last_seq <= mark)
    }

    /// A mark of the archive no later than the newest message: a server
    /// keeps it so, and one later than that would keep the conversation
    /// away whatever came into it after.
    pub fn mend(&mut self) {
        if let Some(mark) = &mut self.archived {
            *mark = (*mark).min(self.last_seq);
        }
    }
}

impl Group {
    pub fn fits(&self) -> bool {
        id_fits(&self.id)
            && self.name.len() <= MAX_NAME
            && self.color.as_ref().is_none_or(|c| c.len() <= MAX_NAME)
    }
}

impl VoiceState {
    /// Its title is [`VoiceState::mend`]ed rather than refused.
    pub fn fits(&self) -> bool {
        id_fits(&self.user)
            && self.channel.as_deref().is_none_or(id_fits)
            && list_fits(&self.viewers, MAX_VIEWERS, MAX_ID)
            && list_fits(&self.camera_viewers, MAX_VIEWERS, MAX_ID)
    }
}

impl ServerInfo {
    pub fn fits(&self) -> bool {
        id_fits(&self.id)
            && self.name.len() <= MAX_NAME
            && self.version.len() <= MAX_NAME
            && self.build.as_ref().is_none_or(|b| b.len() <= MAX_NAME)
            && list_fits(&self.features, MAX_LIST, MAX_NAME)
            && self.icon.as_deref().is_none_or(id_fits)
            && package_fits(&self.desktop)
            && package_fits(&self.native)
    }
}

impl Ready {
    /// Whether everything a client keeps of it is within the bounds: each
    /// member, channel, conversation, group and voice. How many there are
    /// is the state's to bound.
    pub fn fits(&self) -> bool {
        self.me.fits()
            && self.server.fits()
            && self.channels.iter().all(Channel::fits)
            && self.members.iter().all(Member::fits)
            && self.voice.iter().all(VoiceState::fits)
            && self.groups.len() <= MAX_GROUPS
            && self.groups.iter().all(Group::fits)
            && self.dms.iter().all(Dm::fits)
            && id_fits(&self.file_key)
    }
}

#[cfg(test)]
mod limits_tests {
    use super::*;

    #[test]
    fn a_servers_own_name_has_the_limit_the_server_says_or_the_one_it_had() {
        let told: Limits = serde_json::from_str(r#"{"server_name":20,"name":16}"#).unwrap();
        assert_eq!((told.server_name, told.name), (20, 16));
        // A server from before it said so: what servers allowed.
        let silent: Limits = serde_json::from_str(r#"{"name":16}"#).unwrap();
        assert_eq!(silent.server_name, 48);
        assert_eq!(Limits::default().server_name, 48);
        // Not a number: no limits at all, as with every other field.
        assert!(serde_json::from_str::<Limits>(r#"{"server_name":"x"}"#).is_err());
    }

    /// The reason of a moderation has the limit the server says, or the one
    /// it had.
    #[test]
    fn a_reason_has_the_limit_the_server_says_or_the_one_it_had() {
        let told: Limits = serde_json::from_str(r#"{"reason":120}"#).unwrap();
        assert_eq!(told.reason, 120);
        let silent: Limits = serde_json::from_str(r#"{"name":16}"#).unwrap();
        assert_eq!(silent.reason, 200);
        assert_eq!(Limits::default().reason, 200);
        assert!(serde_json::from_str::<Limits>(r#"{"reason":-1}"#).is_err());
    }
}

#[cfg(test)]
mod passed_on {
    use super::*;

    /// A frame is written out again for a program in another language (the
    /// Android app), with what this side found out about its signature; a
    /// server that writes that itself is not believed.
    #[test]
    fn what_was_checked_is_said_on_and_never_read() {
        let text = r#"{"t":"message","m":{"seq":1,"id":"a","channel":"c","author":"b",
            "content":"x","ts":1,"at":1,"sig":"","verified":true}}"#;
        let mut frame = Frame::parse(text).unwrap();
        let Frame::Message { m } = &mut frame else {
            panic!("not a message")
        };
        assert!(!m.verified);
        m.verified = true;
        let out = serde_json::to_value(&frame).unwrap();
        assert_eq!(out["t"], "message");
        assert_eq!(out["m"]["verified"], true);

        let audit = r#"{"t":"audit","entries":[{"seq":1,"id":"a","actor":"b","ts":1,"at":1,
            "act":"{}","verified":true}]}"#;
        let Frame::Audit { entries, .. } = Frame::parse(audit).unwrap() else {
            panic!("not an audit")
        };
        assert_eq!(entries[0].verified, None);

        let gone = r#"{"t":"deleted","channel":"c","id":"a","by":"b","ts":1,"sig":"",
            "verified":true}"#;
        let Frame::Deleted { verified, .. } = Frame::parse(gone).unwrap() else {
            panic!("not a deletion")
        };
        assert!(!verified);
    }

    /// What a program in another language gets of encrypted channels.
    #[test]
    fn news_of_encrypted_channels_as_json() {
        let json = |news| serde_json::to_value(Frame::Encrypted(Box::new(news))).unwrap();
        let (channel, user) = ("ab".repeat(16), "cd".repeat(32));
        let now = json(News::Channel(Encrypted {
            channel: channel.clone(),
            name: "plans".into(),
            access: Access::Broken {
                why: Broken::SetBack,
            },
            missing: false,
            readers: vec![Reader {
                user: user.clone(),
                keeper: true,
                devices: vec![Gadget {
                    key: "k".into(),
                    kind: "web".into(),
                    ts: 1,
                    here: true,
                    seen: None,
                }],
            }],
            code: "1".into(),
            keeper: true,
            waiting: Vec::new(),
            repair: vec![user.clone()],
            reads_from: None,
        }));
        let expected = serde_json::json!({"t": "encrypted", "e": "channel", "channel": channel,
            "name": "plans", "access": {"is": "broken", "why": "set_back"}, "missing": false,
            "readers": [{"user": user, "keeper": true,
                "devices": [{"key": "k", "kind": "web", "ts": 1, "here": true}]}],
            "code": "1", "keeper": true, "waiting": [], "repair": [user]});
        assert_eq!(now, expected);
        let line = json(News::Line {
            channel: channel.clone(),
            line: Line {
                at: 5,
                after: 7,
                epoch: None,
                what: What::LetIn {
                    by: user.clone(),
                    who: vec!["x".into()],
                },
            },
        });
        let expected = serde_json::json!({"t": "encrypted", "e": "line", "channel": channel,
            "line": {"at": 5, "after": 7, "is": "let_in", "by": user, "who": ["x"]}});
        assert_eq!(line, expected);
    }
}
