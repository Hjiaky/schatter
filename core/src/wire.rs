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
    /// The panels kept at the top of a channel (feature `kept`); answered
    /// with [`Frame::Kept`]. See [`crate::Handle::ask_kept`].
    KeptGet {
        channel: String,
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
    /// Presses a button (or an option of a choice) of a bot's panel; made
    /// with [`crate::Handle::press`].
    Press {
        channel: String,
        msg: String,
        button: String,
        id: String,
        ts: i64,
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
    /// The channels the bot `user` may view, of those this member may
    /// (feature `bot_invite`). Answered with [`Frame::BotReads`].
    BotReads {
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
    /// A bot's list of commands (feature `commands`); made and signed by
    /// [`crate::Handle::set_commands`].
    CommandsSet {
        ts: i64,
        commands: String,
        sig: String,
    },
    /// The lists of the bots that may see `channel`; made by
    /// [`crate::Handle::bot_commands`].
    BotCommands {
        channel: String,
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
    /// States that the member `user` is a program, or no longer one
    /// (feature `bot`; owner and admins, about a member who holds no role).
    Bot {
        user: String,
        on: bool,
    },
    /// Makes an invite for a bot: one use, for `expires_in` seconds (a day
    /// if not said, a week at most); whoever comes in by it is marked a
    /// bot (feature `bot_invite`; owner and admins). Answered with
    /// [`Frame::Invite`].
    BotInvite {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expires_in: Option<i64>,
    },
    /// The owner gives `user` `n` cases.
    CaseGift {
        user: String,
        n: u32,
    },
    /// Keeps the panel of a bot's message `msg` at the top of `channel`
    /// (`on`), in the place of that bot's kept one, or lets it go (feature
    /// `kept`; whoever may manage messages there and is no bot; channels
    /// only). See [`crate::Handle::keep`].
    Keep {
        channel: String,
        msg: String,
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
            card: 0,
            card_width: 0,
            card_height: 0,
            cases: 0,
            items: 0,
            case_minutes: 0,
            cases_daily: 0,
            case_gift: 0,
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
    /// The picture they uploaded for the top of their card:
    /// `/api/avatar/{card}`. Only ever a hash: anything else a server
    /// puts here is taken out before it is passed on.
    #[serde(default)]
    pub card: Option<String>,
    /// The item they wear. Only ever within its ranges; see [`Skin`].
    #[serde(default)]
    pub skin: Option<Skin>,
    /// A program, as an admin of the server stated. It is the server's
    /// word, like a role. Only a plain `true` says so: anything else in
    /// its place marks nobody.
    #[serde(default, deserialize_with = "plainly_true")]
    pub bot: bool,
    /// Of a bot: who stated that it is one (feature `bot_invite`). Only a
    /// key, and only of a bot ([`Member::mend`]); what else a server
    /// writes here is no one.
    #[serde(default, deserialize_with = "some_text")]
    pub bot_by: Option<String>,
    /// Of a bot: since when (unix ms), within the times a message may
    /// name; else none.
    #[serde(default, deserialize_with = "some_whole")]
    pub bot_at: Option<i64>,
}

/// A text, or none for whatever else stands there.
fn some_text<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    from.deserialize_any(Only(|said| match said {
        Said::Text(text) => Some(text),
        Said::Whole(_) => None,
    }))
}

/// A whole number, or none for whatever else stands there.
fn some_whole<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<i64>, D::Error> {
    from.deserialize_any(Only(|said| match said {
        Said::Whole(n) => Some(n),
        Said::Text(_) => None,
    }))
}

/// A text or a whole number a server wrote; whatever else is read past,
/// piece by piece, and kept nowhere.
enum Said {
    Text(String),
    Whole(i64),
}

struct Only<F>(F);

impl<'de, T, F: FnOnce(Said) -> Option<T>> serde::de::Visitor<'de> for Only<F> {
    type Value = Option<T>;
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("anything")
    }
    fn visit_bool<E>(self, _: bool) -> Result<Option<T>, E> {
        Ok(None)
    }
    fn visit_i64<E>(self, n: i64) -> Result<Option<T>, E> {
        Ok((self.0)(Said::Whole(n)))
    }
    fn visit_u64<E>(self, n: u64) -> Result<Option<T>, E> {
        Ok(i64::try_from(n).ok().and_then(|n| (self.0)(Said::Whole(n))))
    }
    fn visit_f64<E>(self, _: f64) -> Result<Option<T>, E> {
        Ok(None)
    }
    fn visit_str<E>(self, text: &str) -> Result<Option<T>, E> {
        Ok((self.0)(Said::Text(text.to_owned())))
    }
    fn visit_unit<E>(self) -> Result<Option<T>, E> {
        Ok(None)
    }
    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Option<T>, A::Error> {
        while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
        Ok(None)
    }
    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Option<T>, A::Error> {
        while map
            .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
            .is_some()
        {}
        Ok(None)
    }
}

/// `true` and nothing else. A server that writes a word or a number where
/// yes or no belongs has not said yes, and the rest of what it sent is
/// still read.
fn plainly_true<'de, D: serde::Deserializer<'de>>(from: D) -> Result<bool, D::Error> {
    use serde::de::{IgnoredAny, MapAccess, SeqAccess, Visitor};
    struct Said;
    impl<'de> Visitor<'de> for Said {
        type Value = bool;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("anything")
        }
        fn visit_bool<E>(self, said: bool) -> Result<bool, E> {
            Ok(said)
        }
        fn visit_i64<E>(self, _: i64) -> Result<bool, E> {
            Ok(false)
        }
        fn visit_u64<E>(self, _: u64) -> Result<bool, E> {
            Ok(false)
        }
        fn visit_f64<E>(self, _: f64) -> Result<bool, E> {
            Ok(false)
        }
        fn visit_str<E>(self, _: &str) -> Result<bool, E> {
            Ok(false)
        }
        fn visit_unit<E>(self) -> Result<bool, E> {
            Ok(false)
        }
        // What is listed or nested is read past, piece by piece, and kept
        // nowhere.
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<bool, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(false)
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<bool, A::Error> {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok(false)
        }
    }
    from.deserialize_any(Said)
}

/// What an item looks like follows from these three; how is the
/// program's business. `tier` is a rank from 0, the commonest, to
/// [`MAX_TIER`]; `heat` is 0 to [`MAX_HEAT`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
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
            && ids(&self.bot_by)
    }
}

/// Whether an answer to [`Request::BotReads`] is one: about a key, naming
/// no more channels than a client keeps, each an id.
pub fn bot_reads_sound(user: &str, channels: &[String]) -> bool {
    schatter_proto::is_hex(user, 64)
        && channels.len() <= crate::state::MAX_CHANNELS
        && ids(channels)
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
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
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
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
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
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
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
        // Who added a bot is said of a bot only, by a key, at a time.
        if !self.bot
            || self
                .bot_by
                .as_deref()
                .is_some_and(|by| !schatter_proto::is_hex(by, 64))
        {
            self.bot_by = None;
        }
        if !self.bot
            || self
                .bot_at
                .is_some_and(|at| !(0..=schatter_proto::MAX_TIME_MS).contains(&at))
        {
            self.bot_at = None;
        }
    }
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
    /// Whoever comes in by it is marked a bot. Only a plain `true`.
    #[serde(default, deserialize_with = "plainly_true")]
    pub bot: bool,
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
    /// Whether `actor` signed this entry (see [`crate::verify::audit`]):
    /// `None` where nothing is signed, so that only the server says the
    /// actor did it. Not from the server: filled in here.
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

impl VoiceState {
    pub fn sound(&self) -> bool {
        ids([&self.user])
            && ids(&self.channel)
            && self.viewers.len() <= MAX_LISTED
            && ids(&self.viewers)
    }
}

impl Group {
    pub fn sound(&self) -> bool {
        ids([&self.id]) && self.name.len() <= MAX_NAME_BYTES && ids(&self.color)
    }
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
    /// What this member has of cases; absent on a server without them.
    /// Only ever [`CaseState::sound`].
    #[serde(default)]
    pub cases: Option<CaseState>,
    /// The group whose members earn cases.
    #[serde(default)]
    pub cases_group: Option<String>,
}

impl Ready {
    /// Takes out what cannot be, of every member, of one's own cases
    /// (see [`Member::mend`]) and of one's conversations; what is left is
    /// as a server without it would have said it.
    pub fn mend(&mut self) {
        self.me.mend();
        for member in &mut self.members {
            member.mend();
        }
        // A conversation has the id its two people give it and no other:
        // under another id a server could show what someone signed in a
        // channel as said to one alone.
        let (server, me) = (&self.server.id, &self.me.id);
        self.dms
            .retain(|dm| dm.channel == schatter_proto::dm_channel_id(server, me, &dm.peer));
        // Nothing larger than it can be: see [`MAX_NAME_BYTES`].
        self.members.retain(Member::sound);
        self.channels.retain(Channel::sound);
        self.voice.retain(VoiceState::sound);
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
    /// The messages whose panels are kept at the top of `channel`, the one
    /// kept first first (feature `kept`). A [`crate::Session`] passes on
    /// none with more than [`schatter_proto::panel::MAX_KEPT`]; what
    /// [`crate::State`] keeps of it, and draws, is [`crate::State::kept`].
    Kept {
        channel: String,
        messages: Vec<Message>,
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
    /// Someone pressed `button` of the panel of this bot's message `msg`.
    /// Only ever passed on with a signature by `from` over exactly these
    /// fields, of now (within [`schatter_proto::PRESS_SLACK_MS`]), every
    /// field in the form a server holds a presser to, and once a session
    /// (by `from` and `id`). Whether `msg` is this bot's own and holds
    /// `button` is the program's to ask: [`crate::State::press`].
    Press {
        channel: String,
        msg: String,
        button: String,
        id: String,
        ts: i64,
        from: String,
        sig: String,
    },
    /// The press `id` was handed to `to` connections of the bot; 0: the
    /// bot is not connected and the press went nowhere.
    PressSent {
        id: String,
        to: u64,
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
    /// What the bot `user` reads: ids of channels this member may view
    /// too. Passed on only when [`bot_reads_sound`].
    BotReads {
        user: String,
        channels: Vec<String>,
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
    /// What this member has of cases changed: the counts and what is
    /// worn as they are now, and at most one item that is new (`add`, out
    /// of a case) and the id of one that is gone (`drop`). The items held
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
    /// The list of commands this bot sent at `ts` is its list now.
    CommandsOk {
        ts: i64,
    },
    /// The lists of commands of the bots that may see `channel`. Only
    /// those whose bot signed them and that are lists as §15 has it are
    /// passed on ([`crate::command::Declared::list`] filled in), each bot
    /// once; `more`: the server had more than it lists.
    BotCommands {
        channel: String,
        bots: Vec<crate::command::Declared>,
        #[serde(default)]
        more: bool,
    },
    /// A frame of a type this version does not know. Skipped, not an
    /// error: the protocol grows.
    #[serde(other)]
    Unknown,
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
            Frame::Message { m } => m.mend(),
            Frame::History { messages, .. }
            | Frame::Messages { messages, .. }
            | Frame::Kept { messages, .. } => messages.iter_mut().for_each(Message::mend),
            _ => {}
        }
        Ok(frame)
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
            }
            | Frame::Kept { channel, messages } => {
                id_fits(channel) && messages.iter().all(Message::fits)
            }
            Frame::Edited {
                channel,
                id,
                content,
                meta,
                edit,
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
            Frame::BotReads { user, channels } => bot_reads_sound(user, channels),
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
/// Groups of a server.
pub const MAX_GROUPS: usize = 1024;
/// Bytes of how a server describes the packages of its apps.
pub const MAX_PACKAGES: usize = 64 * 1024;
/// Different reactions kept on one message, and the longest, in bytes: an
/// emoji is a few. One that brings more has the rest left off.
pub const MAX_REACTIONS: usize = 64;
pub const MAX_EMOJI: usize = 64;

fn id_fits(id: &str) -> bool {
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

impl Member {
    pub fn fits(&self) -> bool {
        id_fits(&self.id)
            && self.name.len() <= MAX_NAME
            && list_fits(&self.groups, MAX_LIST, MAX_ID)
            && self.avatar.as_deref().is_none_or(id_fits)
            && self.card.as_deref().is_none_or(id_fits)
            && self.bot_by.as_deref().is_none_or(id_fits)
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
    pub fn fits(&self) -> bool {
        id_fits(&self.channel) && id_fits(&self.peer)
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
    pub fn fits(&self) -> bool {
        id_fits(&self.user)
            && self.channel.as_deref().is_none_or(id_fits)
            && list_fits(&self.viewers, MAX_VIEWERS, MAX_ID)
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
