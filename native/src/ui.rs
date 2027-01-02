//! The window, laid out as the web client is: the rail of servers, the
//! channels of the server looked at, its messages with a line to write
//! in, and who is there; the screens being watched over the messages;
//! dialogs over everything.
//!
//! It keeps a [`State`] per server, built from what the network thread
//! passes on, and draws from those. What a server sends is shown, never
//! obeyed, and cut to lengths a window can show.

pub mod apart;
mod cameras;
pub mod card;
pub mod cases;
pub mod chat;
pub mod colour;
pub mod commands;
pub mod copy;
pub mod dialogs;
pub mod emoji;
mod encrypted;
pub mod film;
mod fuse;
pub mod game;
pub mod i18n;
pub mod icons;
pub mod identity;
pub mod inbox;
pub mod markup;
pub mod material;
pub mod members;
pub mod parts;
pub mod rail;
pub mod reacted;
pub mod rich;
pub mod screens;
pub mod settings;
pub mod sheen;
pub mod sidebar;
mod sizes;
pub mod soundboard;
pub mod theme;
pub mod time;
mod unsent;
pub mod viewer;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use std::cell::RefCell;

use rune::{
    AppHandle, CloseResponse, Cx, El, Key as Pressed, KeyEvent, Pixels, TextEdit, Tx, col, row,
    text, text_input,
};
use schatter_core::State;
use schatter_core::wire::{
    ChannelKind, Frame, Message, Presence, Request, Role, Soundboard, Storage,
};
use tokio::sync::mpsc;

use crate::attention::Trigger;
use crate::elsewhere::{Standing, Told, Watch, Way};
use crate::fetch::{self, Progress, Wanted};
use crate::net::{CameraCmd, Cmd, ConnStatus, Key, Update, VoiceStatus};
use crate::stage::Stage;
use crate::store::{Prefs, Store};
use i18n::{t, tn, tp};
use theme::{Look, Theme};

/// The program's mark, as it stands over what is asked before there is a
/// window to work in.
fn mark_view() -> Option<El> {
    thread_local! {
        static MARK: Option<Pixels> = crate::icon::mark(96);
    }
    let mark = MARK.with(|m| m.clone())?;
    Some(
        rune::el()
            .size(48.0, 48.0)
            .pixels_fit(&mark, rune::SurfaceFit::Fit),
    )
}

/// What the window starts with.
#[derive(Debug, Clone, Default)]
pub struct Start {
    pub name: String,
    /// A server to go to now, with an invite or a claim.
    pub address: String,
    pub invite: String,
    /// The voice gate as it was left.
    pub gate: schatter_gate::Settings,
    /// What this first start took over from the desktop app.
    pub moved: Option<crate::migrate::Report>,
    /// An identity file that could not be read, and where it went.
    pub set_aside: Option<crate::store::SetAside>,
}

/// This program's update, being loaded or loaded (`update.rs`): the web
/// client's `appUpdate`.
pub struct AppUpdate {
    pub package: crate::update::Package,
    pub place: crate::update::Place,
    pub state: UpdateState,
    /// Its notice was closed; Settings → About still shows it.
    pub put_off: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateState {
    /// Whole per cent.
    Loading(u8),
    Ready,
    /// Being put in place.
    Installing,
    Failed,
}

/// A message written here that the server has not confirmed yet.
#[derive(Debug, Clone)]
pub struct Pending {
    pub id: String,
    pub channel: String,
    pub text: String,
    pub meta: Option<String>,
    pub at: Instant,
    pub failed: Option<String>,
}

/// How long the server has to confirm a message before it is shown as not
/// sent.
const SEND_WITHIN: Duration = Duration::from_secs(15);

/// An ephemeral message: held in memory only, and gone at the time its
/// author chose, when dismissed, or when the program ends. Nothing of it is
/// written anywhere unless a file of it is saved by hand.
pub struct EphItem {
    pub id: String,
    pub channel: String,
    pub author: String,
    pub content: String,
    /// When the server passed it on, for its place among messages (ours:
    /// when we sent it, by this clock).
    pub at: i64,
    pub until: Instant,
    pub files: Vec<EphFile>,
    /// This program sent it.
    pub mine: bool,
    /// Ours: how many other people the server handed it to.
    pub to: Option<u64>,
    /// Ours: its files are still going out.
    pub sending: bool,
    /// Ours: why it was not (wholly) sent.
    pub failed: Option<String>,
    /// How it came, or went.
    pub seal: schatter_core::Seal,
}

pub struct EphFile {
    pub name: String,
    pub size: u64,
    /// The type its sender gave: a picture is shown as one only where it
    /// says so and its bytes agree.
    pub mime: String,
    pub spoiler: bool,
    /// Bytes that arrived (ours: went out).
    pub got: u64,
    /// The file, whole and as signed. Ours are not kept: they are on disk.
    pub data: Option<Arc<Vec<u8>>>,
    pub error: Option<String>,
}

/// Ephemeral messages one server's are held to, and bytes of their files
/// the window holds over all servers.
const EPH_ITEMS: usize = 200;
const EPH_BYTES: usize = 128 * 1024 * 1024;

/// What an ephemeral transfer ended with, in words.
fn eph_reason(reason: &str, mine: bool) -> String {
    t(match reason {
        "gone" if mine => "chat.eph.stopped",
        "gone" => "chat.eph.senderGone",
        "behind" => "chat.eph.behind",
        "access" if mine => "chat.eph.nobody",
        "access" => "chat.eph.access",
        "damaged" => "chat.eph.damaged",
        "nobody" => "chat.eph.nobody",
        _ => "chat.eph.stalled",
    })
}

/// A line said for a while (six seconds) under the chat: what went wrong,
/// or what was done (a poke sent, a file saved), which is no error.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub text: String,
    pub at: Instant,
    pub error: bool,
}

impl Notice {
    pub(crate) fn new(text: &str, error: bool) -> Self {
        Self {
            text: cut(text, 300),
            at: Instant::now(),
            error,
        }
    }

    fn over(&self) -> bool {
        self.at.elapsed() > Duration::from_secs(6)
    }
}

/// The notice shown: the open server's, or the program's own (which no
/// server is to blame for), whichever came last. What was said on another
/// server is not shown here: a poke sent there is no news on this one.
pub(crate) fn notice_shown<'a>(
    servers: &'a [Server],
    active: Option<&str>,
    program: Option<&'a Notice>,
) -> Option<&'a Notice> {
    let own = active
        .and_then(|a| servers.iter().find(|s| s.key == a))
        .and_then(|s| s.notice.as_ref());
    match (own, program) {
        (Some(a), Some(b)) => Some(if b.at > a.at { b } else { a }),
        (a, b) => a.or(b),
    }
}

/// What is known of one server.
pub struct Server {
    pub key: Key,
    /// The name it had when it was last reached.
    pub saved_name: String,
    pub status: ConnStatus,
    pub state: Option<State>,
    pub prefs: std::collections::BTreeMap<String, String>,
    pub blocked: Vec<String>,
    pub dm_open: bool,
    pub soundboard: Soundboard,
    pub storage: Option<Storage>,
    /// The channel looked at.
    pub selected: Option<String>,
    pub drafts: HashMap<String, String>,
    /// Who was picked to mention in what is written here, by the name that
    /// was put in the line: a name alone may be anyone's (`chat::mentioned`).
    pub mention_picks: Vec<(String, String)>,
    pub pending: Vec<Pending>,
    /// Messages replied to that are not in a log, by id: `None` while
    /// asked for, `Some(None)` when gone.
    pub previews: HashMap<String, Option<Message>>,
    pub asked_previews: HashSet<String>,
    /// The page of history asked for and not yet come, and since when: it
    /// is not asked for again meanwhile.
    pub paging: Option<(String, Instant)>,
    pub presence: HashMap<String, Presence>,
    /// Authors whose names were asked for.
    pub asked_names: HashSet<String>,
    /// Actions sent and not yet answered, by id: what they were.
    pub acting: HashMap<String, Acting>,
    /// A message to mark when it comes into view, and until when.
    pub marked: Option<(String, Instant)>,
    /// A jump to this message of this channel is waited for: its page, or
    /// the refusal that names the message (`jumpTarget`).
    pub jumping: Option<(String, String)>,
    /// Ephemeral messages, in the order they came.
    pub ephemeral: Vec<EphItem>,
    /// Those that came, while a server could still hand them out again:
    /// one that ran out or was put away is not shown a second time.
    pub eph_seen: schatter_core::ephemeral::Seen,
    /// Ephemeral messages that came while another channel was looked at.
    pub eph_unseen: HashMap<String, u32>,
    /// Pokes that came and are not dismissed, newest last, at most
    /// [`MAX_POKES_SHOWN`]; the ids of those that came, so that one passed
    /// on again rings once, at most [`MAX_POKES_SEEN`]; and those on their
    /// way (id, for whom), at most [`MAX_POKES_SENT`].
    pub pokes: Vec<Poke>,
    pub pokes_seen: HashSet<String>,
    pub pokes_sent: std::collections::VecDeque<(String, String)>,
    /// Who reacted to the messages on screen, as far as it was asked for
    /// and came signed (`reacted`).
    pub reacted: reacted::Reacted,
    /// Messages to us in each conversation since it was last read: the
    /// server keeps no count of them (`dm` carries none), so they are
    /// counted as they come. Only conversations the state knows.
    pub dm_mentions: HashMap<String, u32>,
    /// The channel of the server's own last looked at, to come back to
    /// from the direct messages.
    pub last_text: Option<String>,
    /// Invite links made here that never run out of uses, by how long
    /// they were made to last (seconds, 0 for ever): the link and until
    /// when it lasts (ms). One still good for more than half its life is
    /// handed out again rather than a new one made (`madeInvite`).
    pub invites: HashMap<i64, (String, i64)>,
    /// The link asked for: how long it is to last, and until when.
    pub invite_asked: Option<(i64, i64)>,
    /// What was last said of this server, shown while it is open.
    pub(crate) notice: Option<Notice>,
    /// Encrypted channels: what its connection said of them.
    pub(crate) enc: encrypted::Enc,
}

/// A poke that reached this client: who wants attention, and their line.
pub struct Poke {
    pub id: String,
    pub from: String,
    pub text: String,
}

const MAX_POKES_SHOWN: usize = 4;
const MAX_POKES_SEEN: usize = 200;
const MAX_POKES_SENT: usize = 16;
/// The least time between two pokes that ring and notify: the rest are
/// only shown.
const POKE_RING_EVERY: Duration = Duration::from_secs(2);

/// The line a poke may carry, as the web client sends it and the server
/// holds everyone to it: trimmed, at most `MAX_POKE_TEXT` characters, and
/// `None` if something in it would break the line or turn the text around.
pub fn poke_line(text: &str) -> Option<String> {
    let line: String = text
        .trim()
        .chars()
        .take(schatter_core::wire::MAX_POKE_TEXT)
        .collect();
    let bad = |c: char| c.is_control() || crate::fetch::turns(c);
    (!line.chars().any(bad)).then_some(line)
}

/// Why the system's file window did not open, in words.
pub(crate) fn no_file_window(e: &rune::FileDialogError) -> String {
    tp(
        "native.file.noWindow",
        &[("why", &cut(&e.to_string(), 160))],
    )
}

/// What an action was for, to know what to do with its answer.
#[derive(Debug, Clone, PartialEq)]
pub enum Acting {
    Leave,
    Invite,
    Other,
}

impl Server {
    /// Whether the log of `channel` stops short of the newest messages:
    /// after a jump, or after scrolling far back (the core's log says).
    pub fn newer_missing(&self, channel: &str) -> bool {
        self.state
            .as_ref()
            .and_then(|s| s.log(channel))
            .is_some_and(|l| l.more_after)
    }

    fn new(key: Key, saved_name: String) -> Self {
        Self {
            key,
            saved_name,
            status: ConnStatus::Connecting,
            state: None,
            prefs: Default::default(),
            blocked: Vec::new(),
            dm_open: true,
            soundboard: Soundboard::default(),
            storage: None,
            selected: None,
            drafts: HashMap::new(),
            mention_picks: Vec::new(),
            pending: Vec::new(),
            previews: HashMap::new(),
            asked_previews: HashSet::new(),
            paging: None,
            presence: HashMap::new(),
            asked_names: HashSet::new(),
            acting: HashMap::new(),
            marked: None,
            jumping: None,
            ephemeral: Vec::new(),
            eph_seen: schatter_core::ephemeral::Seen::new(),
            eph_unseen: HashMap::new(),
            pokes: Vec::new(),
            pokes_seen: HashSet::new(),
            pokes_sent: std::collections::VecDeque::new(),
            reacted: reacted::Reacted::default(),
            dm_mentions: HashMap::new(),
            last_text: None,
            invites: HashMap::new(),
            invite_asked: None,
            notice: None,
            enc: Default::default(),
        }
    }

    /// The channel looked at, after the server said which there are: the one
    /// there was, or, where that is gone or there was none, the first.
    fn settle_selected(&mut self) {
        let Some(state) = &self.state else { return };
        // An encrypted one that is gone stays the one that is open, and is said
        // to be gone: nothing takes its place by itself (`encrypted.rs`).
        let stays = self.selected.as_ref().is_some_and(|id| {
            schatter_proto::is_enc_channel(id)
                // A voice channel only where the server writes in it.
                || state.channel(id).is_some_and(|c| has_chat(state, c))
                || state.dms.iter().any(|d| d.channel == *id)
        });
        if !stays {
            // Without a text channel, what is written in a voice channel:
            // a guest's lobby. Its voice is joined by who presses for it.
            let chats = state.server.has("voice_text");
            self.selected = state
                .channels_of(ChannelKind::Text)
                .chain(state.channels_of(ChannelKind::Voice).filter(|_| chats))
                .next()
                .map(|c| c.id.clone());
        }
    }

    /// The server is gone to as `me` from now on. Where that is someone
    /// else than before (another identity was chosen for it), nothing of
    /// the one before is kept: not who they were and might do, not their
    /// conversations, nor what waited to be sent as them. Only the channel
    /// looked at stays, if whoever comes may see it. Says whether it was
    /// someone else.
    fn gone_to_as(&mut self, me: &str) -> bool {
        if self.state.as_ref().is_none_or(|st| st.me.id == me) {
            return false;
        }
        let new = Self::new(self.key.clone(), std::mem::take(&mut self.saved_name));
        let old = std::mem::replace(self, new);
        self.status = old.status;
        self.selected = old.selected;
        self.last_text = old.last_text;
        true
    }

    pub fn name(&self) -> String {
        match &self.state {
            Some(state) => cut(&state.server.name, 64),
            None if !self.saved_name.is_empty() => cut(&self.saved_name, 64),
            None => self.key.clone(),
        }
    }

    pub fn has(&self, feature: &str) -> bool {
        self.state
            .as_ref()
            .is_some_and(|s| has_feature(&s.server, feature))
    }

    /// Takes a poke that came, and gives its line if it is to be shown:
    /// not from someone blocked, not one that was here before, not a line
    /// no honest client sends. What is kept of it is cut, and the oldest
    /// gives way.
    fn take_poke(&mut self, from: &str, id: &str, text: &str) -> Option<String> {
        let id = cut(id, 64);
        if self.blocked.iter().any(|b| b == from) || self.pokes_seen.contains(&id) {
            return None;
        }
        if text.chars().count() > schatter_core::wire::MAX_POKE_TEXT {
            return None;
        }
        let line = poke_line(text)?;
        if self.pokes_seen.len() >= MAX_POKES_SEEN {
            self.pokes_seen.clear();
        }
        self.pokes_seen.insert(id.clone());
        if self.pokes.len() >= MAX_POKES_SHOWN {
            self.pokes.remove(0);
        }
        self.pokes.push(Poke {
            id,
            from: cut(from, 128),
            text: line.clone(),
        });
        Some(line)
    }

    pub fn role(&self) -> Role {
        self.state.as_ref().map_or(Role::Member, |s| s.me.role)
    }

    /// Whether the files of every channel can be listed at once: by
    /// admins, where the server does it.
    pub fn all_files(&self) -> bool {
        self.can_manage() && self.has("files") && self.has("files_all")
    }

    /// Admins and the owner manage channels and groups.
    pub fn can_manage(&self) -> bool {
        self.role() >= Role::Admin
    }

    pub fn can_moderate(&self) -> bool {
        self.role() >= Role::Mod && self.has("mod")
    }

    /// Characters a message may have here, as the server says.
    pub fn content_limit(&self) -> usize {
        content_limit(self.state.as_ref().map_or(0, |s| s.server.limits.content))
    }

    pub fn timed_out(&self) -> bool {
        self.state
            .as_ref()
            .and_then(|s| s.me.muted_until)
            .is_some_and(|until| until > time::now_ms())
    }

    pub fn can_invite(&self) -> bool {
        let Some(state) = &self.state else {
            return false;
        };
        // A server from before moderators: whoever manages it invites.
        if !self.has("mod") {
            return self.can_manage();
        }
        state.me.role >= Role::Mod
            || (state.server.member_invites && !self.timed_out() && !self.is_guest())
    }

    /// Whether this person is a guest here: the server lets them do little
    /// and shows them less, so what it would refuse is not offered.
    pub fn is_guest(&self) -> bool {
        self.state.as_ref().is_some_and(State::is_guest)
    }

    /// Whether channels are marked that guests are let into: for those who
    /// are none, while there can be guests.
    pub fn marks_guests(&self) -> bool {
        let mode = |s: &State| s.server.guests && s.server.has("guests");
        self.state.as_ref().is_some_and(mode) && !self.is_guest()
    }

    /// Whether `user` can be written to directly: a guest only answers
    /// where a conversation is already.
    pub fn may_reach(&self, user: &str) -> bool {
        let talking = |s: &State| s.dms.iter().any(|d| d.peer == user);
        !self.is_guest() || self.state.as_ref().is_some_and(talking)
    }

    /// Whether the server tells this person about `user`'s connection.
    pub fn may_ask_presence(&self, user: &str) -> bool {
        let me = |s: &State| s.me.id == user;
        self.has("presence") && (!self.is_guest() || self.state.as_ref().is_some_and(me))
    }

    /// How a channel notifies: `all`, `mentions` or `none`.
    pub fn level(&self, channel: &str) -> String {
        let dm = self
            .state
            .as_ref()
            .is_some_and(|s| s.dms.iter().any(|d| d.channel == channel));
        if let Some(level) = self.prefs.get(channel) {
            return level.clone();
        }
        if dm {
            return "all".into();
        }
        self.prefs
            .get("server")
            .cloned()
            .unwrap_or_else(|| "mentions".into())
    }

    /// Mentions waiting, over every channel and conversation.
    pub fn mentions(&self) -> u32 {
        total([self.channel_mentions(), self.dm_mentions()].into_iter())
    }

    /// Mentions waiting in the server's own channels; direct messages
    /// have their own place in the rail. Only where there is a place to
    /// read them.
    pub fn channel_mentions(&self) -> u32 {
        let Some(state) = &self.state else { return 0 };
        total(
            state
                .channels
                .iter()
                .filter(|c| has_chat(state, c))
                .map(|c| c.mentions),
        )
    }

    /// Messages to us waiting in conversations, put away or not.
    pub fn dm_mentions(&self) -> u32 {
        total(self.dm_mentions.values().copied())
    }

    /// Whether something in a conversation was not read yet.
    pub fn dm_unread(&self, d: &schatter_core::wire::Dm) -> bool {
        dm_unread_of(d, &self.eph_unseen)
    }

    /// The conversations in the list, or those put away, the most
    /// recently active first; at most 200 of each.
    pub fn dms(&self, archived: bool) -> Vec<schatter_core::wire::Dm> {
        let Some(state) = &self.state else {
            return Vec::new();
        };
        let mut dms: Vec<_> = state
            .dms
            .iter()
            .filter(|d| d.archived() == archived)
            .take(200)
            .cloned()
            .collect();
        dms.sort_by_key(|d| std::cmp::Reverse(d.last_seq));
        dms
    }

    /// Stands for what a message changes of the window while its channel
    /// is not on screen: which channels and conversations are unread, how
    /// many mentions wait in each, and the order of the conversations.
    fn marks(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.pending.len().hash(&mut h);
        self.eph_unseen.len().hash(&mut h);
        if let Some(state) = &self.state {
            for c in &state.channels {
                let unread = c.read_seq.is_none_or(|r| r < c.last_seq) && c.last_seq > 0;
                (c.mentions, unread).hash(&mut h);
            }
            for d in &state.dms {
                (d.last_seq, d.read_seq).hash(&mut h);
            }
            (state.channels.len(), state.dms.len(), state.members.len()).hash(&mut h);
        }
        h.finish()
    }

    pub fn unread(&self) -> bool {
        let Some(state) = &self.state else {
            return false;
        };
        !self.eph_unseen.is_empty()
            || state.channels.iter().any(|c| {
                has_chat(state, c) && c.read_seq.is_none_or(|r| r < c.last_seq) && c.last_seq > 0
            })
    }

    pub fn eph_mut(&mut self, id: &str) -> Option<&mut EphItem> {
        self.ephemeral.iter_mut().find(|e| e.id == id)
    }

    /// The file `file` of the message `id` by `author`: its bytes are only
    /// ever its author's, whoever reuses the id later.
    pub fn eph_file(&mut self, id: &str, author: &str, file: usize) -> Option<&mut EphFile> {
        self.ephemeral
            .iter_mut()
            .find(|e| e.id == id && e.author == author)?
            .files
            .get_mut(file)
    }

    /// The peer of a conversation between two, if `channel` is one.
    pub fn dm_peer(&self, channel: &str) -> Option<String> {
        self.state
            .as_ref()?
            .dms
            .iter()
            .find(|d| d.channel == channel)
            .map(|d| d.peer.clone())
    }

    /// Why what is written in a conversation is not sealed, as far as
    /// anyone can say.
    pub fn clear_why(&self, channel: &str) -> String {
        let peer = self.dm_peer(channel).unwrap_or_default();
        match &self.state {
            Some(state) if self.has("dm_enc") => {
                let name = cut(&state.name_of(&peer), 64);
                tp("chat.sealed.offWhy", &[("name", &name)])
            }
            _ => t("chat.sealed.offServer"),
        }
    }
}

/// A connection's state in a word, for the trace the tests read.
fn status_word(status: &ConnStatus) -> String {
    match status {
        ConnStatus::Connecting => "connecting".into(),
        ConnStatus::Online => "online".into(),
        ConnStatus::Reconnecting => "reconnecting".into(),
        ConnStatus::Offline { tries } => format!("offline {tries}"),
        ConnStatus::Unreachable => "unreachable".into(),
        ConnStatus::NeedsInvite { invalid: true } => "invite invalid".into(),
        ConnStatus::NeedsInvite { invalid: false } => "invite needed".into(),
        ConnStatus::Failed { changed: true, .. } => "changed".into(),
        ConnStatus::Failed { why, .. } => format!("refused {why}"),
    }
}

/// How far each channel of `state` was read, for what comes back after a
/// gap.
fn reads_of(state: Option<&State>) -> std::collections::HashMap<String, i64> {
    state
        .map(|st| {
            st.channels
                .iter()
                .filter_map(|c| c.read_seq.map(|r| (c.id.clone(), r)))
                .collect()
        })
        .unwrap_or_default()
}

/// What the server has no read position for is read as far as it was, or as
/// far as it goes (`readmarks.rs`), and kept here where the server keeps
/// none. The positions to tell the server, as requests.
fn settle_reads(
    store: &Store,
    state: &mut State,
    before: &std::collections::HashMap<String, i64>,
) -> Vec<Request> {
    let has_read = state.server.has("read");
    let voice_text = state.server.has("voice_text");
    let id = state.server.id.clone();
    let kept = if has_read {
        Default::default()
    } else {
        store.read_marks(&id)
    };
    let settled = crate::readmarks::settle(&mut state.channels, before, &kept, has_read, |c| {
        c.kind == ChannelKind::Text || (c.kind == ChannelKind::Voice && voice_text)
    });
    if let Some(marks) = settled.keep {
        let _ = store.save_read_marks(&id, &marks);
    }
    let may = |id: &str| {
        // One that is not ours to read has nothing that could be read.
        !schatter_proto::is_enc_channel(id) || state.channel(id).is_some_and(|c| c.can("view"))
    };
    settled
        .tell
        .into_iter()
        .filter(|(channel, _)| may(channel))
        .map(|(channel, seq)| Request::Read { channel, seq })
        .collect()
}

/// Conversations put away in a browser before the server kept the archive
/// are put away on the server once, on a `ready` of a server that has it,
/// as `moveArchive` of the web client does: those that are not put away
/// already and not unread (the lists come from `migrate.rs`, and are
/// forgotten as they are read). The requests to make.
fn move_archive(
    store: &Store,
    state: &State,
    address: &str,
    unseen: &std::collections::HashMap<String, u32>,
) -> Vec<Request> {
    if !state.server.has("archive") {
        return Vec::new();
    }
    store
        .take_old_archive(&state.server.id, address)
        .into_iter()
        .filter_map(|id| {
            let d = state.dms.iter().find(|d| d.channel == id)?;
            if d.archived.is_some() || dm_unread_of(d, unseen) {
                return None;
            }
            Some(Request::DmArchive {
                channel: id,
                on: true,
                seq: Some(d.last_seq),
            })
        })
        .collect()
}

/// Whether a conversation has something unread, or an ephemeral message
/// not yet seen.
fn dm_unread_of(
    d: &schatter_core::wire::Dm,
    unseen: &std::collections::HashMap<String, u32>,
) -> bool {
    d.read_seq.is_none_or(|r| r < d.last_seq) && d.last_seq > 0 || unseen.contains_key(&d.channel)
}

/// A channel that appears after `ready` (made, or opened to this person) is
/// read as far as it goes, voice channels with chat included, so that its
/// whole past is not unread (`channel` in `server.svelte.ts`). Nothing is
/// told the server, as there; a server that keeps no positions has it
/// kept here. Does nothing for a channel that was known, or one that has a
/// position already.
fn settle_new_channel(store: &Store, state: &mut State, id: &str) {
    let Some(c) = state.channels.iter_mut().find(|c| c.id == id) else {
        return;
    };
    if c.read_seq.is_some() || c.kind == ChannelKind::Dm {
        return;
    }
    c.read_seq = Some(c.last_seq);
    if !state.server.has("read") {
        let _ = store.save_read_marks(
            &state.server.id,
            &crate::readmarks::positions(&state.channels),
        );
    }
}

/// Whether the server offers a capability beyond protocol v1. Replies,
/// mentions and files travel in a message's signed `meta`, which is what
/// `msg2` stands for: a server that lists one of them without it could not
/// take what they send, so there they are not offered (as the web client's
/// `has` does).
pub fn has_feature(server: &schatter_core::wire::ServerInfo, feature: &str) -> bool {
    server.has(feature) && (server.has("msg2") || !matches!(feature, "reply" | "mention" | "files"))
}

/// Whether a channel is written in (`hasChat`): a text channel, and a
/// voice channel where the server lists `voice_text`, which makes it a
/// text channel that can also be joined.
pub fn has_chat(state: &State, c: &schatter_core::wire::Channel) -> bool {
    match c.kind {
        ChannelKind::Text => true,
        ChannelKind::Voice => state.server.has("voice_text"),
        ChannelKind::Dm => false,
    }
}

/// The channels written in, as the web lists them: the text channels,
/// then the voice channels that have a chat.
pub fn chat_channels(state: &State) -> impl Iterator<Item = &schatter_core::wire::Channel> {
    state
        .channels_of(ChannelKind::Text)
        .chain(state.channels_of(ChannelKind::Voice))
        .filter(|c| has_chat(state, c))
}

/// Counts a server gave, added up: they are whatever it says, so the sum
/// stops at the most there is rather than overflow.
fn total(counts: impl Iterator<Item = u32>) -> u32 {
    counts.fold(0, u32::saturating_add)
}

/// A picture that was asked for.
enum Pic {
    Loading,
    Ready(fetch::Picture),
    /// None came, since then: asked for again after [`MISSING_FOR`]
    /// (R15-9), not given up on for good.
    Missing(Instant),
    /// A thumbnail that had to go because the pictures together were too
    /// large. It is not fetched again while the pictures kept are more
    /// than half of what may be kept: a log with more thumbnails than fit
    /// would otherwise fetch them in a circle, each making the next go.
    /// Once that much room is free again (the log changed, others were
    /// let go by their number) it is fetched like one never seen.
    NoRoom,
}

/// The pictures the window has, and the order they were last drawn in.
#[derive(Default)]
struct Pictures {
    known: HashMap<Wanted, Pic>,
    used: VecDeque<Wanted>,
    /// When each of `used` was last drawn.
    drawn: HashMap<Wanted, Instant>,
    /// While the rows are made, newest first ([`Client::newest_first`]):
    /// where in `used` the pictures they asked for begin. Each one asked
    /// for after is put before them, as drawn longer ago, so that where
    /// there is no room for all, the oldest rows' go first and those on
    /// screen stay.
    pass: Option<usize>,
    /// While rows are made again that stand before rows kept as they are
    /// ([`NewestFirst::as_they_are`]): their pictures are given as they
    /// are, nothing is asked for and the order stays.
    as_they_are: bool,
}

/// The rows are made, newest first, until this goes.
pub(crate) struct NewestFirst<'a>(&'a RefCell<Pictures>);

impl NewestFirst<'_> {
    /// The rows made from here on are older than rows that were kept, not
    /// made again (`kept_rows`): of the oldest message, made again only for
    /// what stands before it. Asking for their pictures now would take
    /// them for the newest and push out those of the rows kept; they are
    /// asked for when all the rows are made.
    pub(crate) fn as_they_are(&self) {
        self.0.borrow_mut().as_they_are = true;
    }
}

impl Drop for NewestFirst<'_> {
    fn drop(&mut self) {
        let mut pictures = self.0.borrow_mut();
        pictures.pass = None;
        pictures.as_they_are = false;
    }
}

/// What a picture takes while it is kept: four bytes a pixel.
fn picture_bytes(p: &fetch::Picture) -> u64 {
    u64::from(p.width) * u64::from(p.height) * 4 + p.frames.as_ref().map_or(0, |f| f.bytes())
}

impl Pictures {
    /// The picture `wanted`, if it is here, and whether it has to be
    /// fetched. It is the one drawn last from now on.
    fn want(&mut self, wanted: &Wanted) -> (Option<Pixels>, bool) {
        self.want_at(wanted, Instant::now())
    }

    /// [`Pictures::want`] at `now`. Beside the rows (which keep an order of
    /// their own, `pass`), nothing drawn within [`PICTURE_KEPT`] is let go
    /// of to make room: one drawing with more pictures than may be kept (a
    /// member list of 401 faces) would otherwise push its own pictures out
    /// and fetch every one of them again at each drawing, without end
    /// (R2-19-1). The picture there is no room for shows its placeholder
    /// and is not asked for; a later drawing asks again.
    fn want_at(&mut self, wanted: &Wanted, now: Instant) -> (Option<Pixels>, bool) {
        if self.as_they_are {
            return match self.known.get(wanted) {
                Some(Pic::Ready(p)) => (Some(p.pixels.clone()), false),
                _ => (None, false),
            };
        }
        if self.pass.is_none()
            && !self.known.contains_key(wanted)
            && self.known.len() >= MAX_PICTURES
        {
            let fresh = |at: &Instant| now.saturating_duration_since(*at) < PICTURE_KEPT;
            if self
                .used
                .front()
                .and_then(|oldest| self.drawn.get(oldest))
                .is_some_and(fresh)
            {
                return (None, false);
            }
        }
        // Those that went are let go of here, whichever way they went.
        if self.drawn.len() >= 2 * MAX_PICTURES {
            let known = &self.known;
            self.drawn.retain(|w, _| known.contains_key(w));
        }
        self.drawn.insert(wanted.clone(), now);
        if let Some(at) = self.used.iter().position(|w| w == wanted) {
            self.used.remove(at);
            if let Some(pass) = &mut self.pass
                && at < *pass
            {
                *pass -= 1;
            }
        }
        match self.pass {
            Some(pass) => self.used.insert(pass.min(self.used.len()), wanted.clone()),
            None => self.used.push_back(wanted.clone()),
        }
        match self.known.get(wanted) {
            Some(Pic::Ready(p)) => (Some(p.pixels.clone()), false),
            Some(Pic::NoRoom) if self.bytes() <= MAX_PICTURE_BYTES / 2 && self.may_ask(wanted) => {
                self.known.insert(wanted.clone(), Pic::Loading);
                (None, true)
            }
            Some(Pic::Missing(at)) if at.elapsed() >= MISSING_FOR && self.may_ask(wanted) => {
                self.known.insert(wanted.clone(), Pic::Loading);
                (None, true)
            }
            Some(Pic::Loading | Pic::Missing(_) | Pic::NoRoom) => (None, false),
            // Not asked for while its server's queue is full: it would only
            // come back unfetched. Asked for at a later drawing.
            None if !self.may_ask(wanted) => {
                self.forget_order(wanted);
                (None, false)
            }
            None => {
                while self.known.len() >= MAX_PICTURES {
                    // While the rows are made, room is made of what they
                    // did not ask for, and not of faces, which are drawn
                    // beside them (the members, the rail) and would push
                    // out the rows' pictures when they are drawn next.
                    // Where there is none, the newer rows' stay and this
                    // older one is not asked for: making room for it would
                    // make the next rows ask again for what went, in a
                    // circle.
                    let at = match self.pass {
                        Some(pass) => self.used.iter().take(pass).position(|w| {
                            !matches!(w, Wanted::Avatar { .. } | Wanted::Card { .. })
                        }),
                        None => (!self.used.is_empty()).then_some(0),
                    };
                    let Some(at) = at else {
                        if self.pass.is_some() {
                            self.forget_order(wanted);
                            return (None, false);
                        }
                        break;
                    };
                    let Some(oldest) = self.used.remove(at) else {
                        break;
                    };
                    if let Some(pass) = &mut self.pass {
                        *pass = pass.saturating_sub(1);
                    }
                    self.known.remove(&oldest);
                }
                self.known.insert(wanted.clone(), Pic::Loading);
                (None, true)
            }
        }
    }

    /// `wanted` was not asked for: it has no place in the order the
    /// pictures were drawn in, which is that of those kept.
    fn forget_order(&mut self, wanted: &Wanted) {
        if let Some(at) = self.used.iter().position(|w| w == wanted) {
            self.used.remove(at);
            if let Some(pass) = &mut self.pass
                && at < *pass
            {
                *pass -= 1;
            }
        }
    }

    /// Whether `wanted` may be asked for now: no more of a server's
    /// pictures are on their way than the fetcher's queue for it takes
    /// ([`fetch::SERVER_QUEUED`]). Those of an ephemeral message are not
    /// fetched, only decoded.
    fn may_ask(&self, wanted: &Wanted) -> bool {
        if matches!(wanted, Wanted::Eph { .. }) {
            return true;
        }
        let server = wanted.server();
        self.known
            .iter()
            .filter(|(w, pic)| {
                matches!(pic, Pic::Loading)
                    && !matches!(w, Wanted::Eph { .. })
                    && w.server() == server
            })
            .count()
            < fetch::SERVER_QUEUED
    }

    /// The window draws at a greater density than the thumbnails were made
    /// for: those it has go, and are asked for again when they are drawn.
    fn sharper(&mut self) {
        self.known
            .retain(|w, pic| !(w.follows_density() && matches!(pic, Pic::Ready(_))));
        let known = &self.known;
        self.used.retain(|w| known.contains_key(w));
    }

    /// How large the pictures kept are together.
    fn bytes(&self) -> u64 {
        self.known
            .values()
            .map(|pic| match pic {
                Pic::Ready(p) => picture_bytes(p),
                _ => 0,
            })
            .sum()
    }

    /// A picture that was asked for came, or did not. A count alone is no
    /// end to what they take: a server's thumbnails may be 960 pixels a
    /// side, and 400 of them 1.5 GB. So when the pictures together are
    /// more than [`MAX_PICTURE_BYTES`], others go, the one drawn longest
    /// ago first: first the whole pictures someone looked at, which are
    /// fetched anew when they are opened again (a person's doing, one at a
    /// time); then thumbnails, which are remembered as gone
    /// ([`Pic::NoRoom`]), the one that came among them in its turn. Faces stay: they are small (160 pixels a side)
    /// and the count ends them.
    fn arrived(&mut self, wanted: &Wanted, picture: Option<fetch::Picture>) {
        // Only one still wanted: what made room meanwhile is in no order
        // to go by, and would stay for good.
        let Some(slot) = self.known.get_mut(wanted) else {
            return;
        };
        *slot = match picture {
            Some(p) => Pic::Ready(p),
            None => Pic::Missing(Instant::now()),
        };
        let mut over = self.bytes().saturating_sub(MAX_PICTURE_BYTES);
        if over == 0 {
            return;
        }
        let oldest_first: Vec<Wanted> = self.used.iter().cloned().collect();
        for whole in [true, false] {
            for other in &oldest_first {
                if over == 0 {
                    return;
                }
                let kind = match other {
                    Wanted::Avatar { .. } => false,
                    // A card's picture is not whole: it goes with the
                    // thumbnails.
                    other => other.whole() == whole,
                };
                let Some(Pic::Ready(p)) = self.known.get(other) else {
                    continue;
                };
                // A whole picture that came was just opened. A thumbnail
                // that came goes in its turn like the others: one of an
                // older row does not push out those of the newer rows.
                if !kind || (other == wanted && wanted.whole()) {
                    continue;
                }
                over = over.saturating_sub(picture_bytes(p));
                if whole {
                    self.known.remove(other);
                    self.used.retain(|w| w != other);
                } else {
                    self.known.insert(other.clone(), Pic::NoRoom);
                }
            }
        }
        // Nothing else could go, so this one does.
        if over > 0 {
            self.known.insert(wanted.clone(), Pic::NoRoom);
        }
    }
}

/// Screens and cameras watched at once: as many as there are decoders, and
/// as a server passes on to one person.
pub const MAX_WATCHED: usize = 9;

/// Pictures kept at once. Beyond that the one not drawn longest goes.
const MAX_PICTURES: usize = 400;

/// A picture drawn within this long is not let go of for another
/// ([`Pictures::want_at`]).
const PICTURE_KEPT: Duration = Duration::from_secs(5);

/// How large the pictures kept may be together, decoded (see
/// [`Pictures::arrived`]).
const MAX_PICTURE_BYTES: u64 = 256 << 20;

/// Updates of the network thread handed to the window in one go.
const HANDED_OVER: usize = 64;
/// A picture that did not come is asked for again after this long: a
/// server that was busy, or a file still going up, does not leave a hole
/// for as long as the program runs.
const MISSING_FOR: Duration = Duration::from_secs(60);

/// Quoted messages kept for a server that are in no log. Beyond that a
/// quote is shown without its message.
const MAX_PREVIEWS: usize = 2000;

/// What is open over the window.
// One at a time: what the largest takes is not worth a box around it.
#[allow(clippy::large_enum_variant)]
pub enum Dialog {
    AddServer(dialogs::AddServer),
    Confirm(dialogs::Confirm),
    Invite(dialogs::InviteDialog),
    CreateChannel(dialogs::CreateChannel),
    /// Who can read an encrypted channel.
    Readers(encrypted::Readers),
    Notifications(dialogs::Notify),
    Moderate(dialogs::Moderate),
    Moderation(dialogs::Moderation),
    Groups(dialogs::Groups),
    ChannelSettings(dialogs::ChannelSettings),
    ServerSettings(dialogs::ServerSettings),
    GuestMode(dialogs::GuestMode),
    Files(dialogs::FileBrowser),
    Picture(viewer::Viewer),
    /// A film of a message, large.
    Film(film::FilmView),
    Settings(settings::SettingsDialog),
    Emoji(emoji::Picker),
    /// A new conversation: the search for whom with.
    NewDm(TextEdit),
    Collection(cases::Collection),
    GiftCases(cases::GiftCases),
    /// The camera, before anyone else sees it.
    Camera(cameras::CameraAsk),
    /// An identity goes out as a file; the password of one that comes in.
    IdentityExport(identity::Export),
    IdentityUnlock(identity::Unlock),
}

/// A dialog that waits under another, with what gets the keys when it
/// closes, and the one that waits under it.
pub struct Under {
    dialog: Box<Dialog>,
    opener: Option<String>,
    below: Option<Box<Under>>,
}

impl Dialog {
    /// What it is, for the trace.
    fn name(&self) -> &'static str {
        match self {
            Dialog::AddServer(_) => "add-server",
            Dialog::Confirm(_) => "confirm",
            Dialog::Invite(_) => "invite",
            Dialog::CreateChannel(_) => "create-channel",
            Dialog::Readers(_) => "readers",
            Dialog::Notifications(_) => "notifications",
            Dialog::Moderate(_) => "moderate",
            Dialog::Moderation(_) => "moderation",
            Dialog::Groups(_) => "groups",
            Dialog::ChannelSettings(_) => "channel-settings",
            Dialog::ServerSettings(_) => "server-settings",
            Dialog::GuestMode(_) => "guest-mode",
            Dialog::Files(_) => "files",
            Dialog::Picture(_) => "picture",
            Dialog::Film(_) => "film",
            Dialog::Settings(_) => "settings",
            Dialog::Emoji(_) => "emoji",
            Dialog::NewDm(_) => "new-dm",
            Dialog::Collection(_) => "collection",
            Dialog::GiftCases(_) => "gift-cases",
            Dialog::Camera(_) => "camera",
            Dialog::IdentityExport(_) => "identity-export",
            Dialog::IdentityUnlock(_) => "identity-unlock",
        }
    }
}

/// A small menu at a place.
pub struct Menu {
    /// Where it opens, in the window; `None` for one drawn in place, under what opened it,
    /// as the web client's are (the server's menu under its name, a
    /// member's card under their row).
    pub at: Option<(f32, f32)>,
    pub kind: MenuKind,
}

#[derive(Clone)]
pub enum MenuKind {
    Server(Key),
    /// The games, under the button in the channel's header.
    Games(Key),
    Member {
        server: Key,
        user: String,
        /// The key of the element the menu was opened on, which its card
        /// stands beside (`menu.anchor` on the web); `None` where there is
        /// none, as on a mention inside a message's text.
        anchor: Option<String>,
    },
    /// Sharing: what is shared, on a click of the button that starts
    /// one (`at: None`, above the voice panel), and what is shown, its
    /// pointer and its sound, also on a right click (at the pointer).
    Share,
    /// The notifications, under the bell in the channel's header.
    Inbox,
    /// A text field's own menu (Cut, Copy, Paste, Select all), where the
    /// desktop has none to show (Linux): drawn as the others are, at the
    /// pointer or under the field, as a browser draws its own.
    Field(Box<rune::FieldMenuRequest>),
    /// A message's menu, on a right click of it (or the Menu key): what
    /// its toolbar does, its text to copy, and what was selected, the
    /// link or the picture it was opened on.
    Message(Box<chat::MessageMenu>),
    /// A channel's menu, on a right click of its row in the sidebar.
    Channel {
        server: Key,
        channel: String,
    },
    /// In which size a watched picture comes, under the button on it; what
    /// the stage calls the picture.
    Size(String),
    /// Selected text outside the messages (a topic, a name): Copy, and
    /// Select all of `all`.
    Selection {
        text: String,
        all: String,
    },
}

/// A file chosen to go with the next message.
pub struct Attachment {
    pub local: u64,
    pub server: Key,
    pub channel: String,
    pub name: String,
    pub progress: Progress,
    pub spoiler: bool,
    /// Put into this folder from the file browser, with a message of its
    /// own, rather than waiting in the composer.
    pub dir: Option<String>,
}

pub struct Client {
    net: mpsc::UnboundedSender<Cmd>,
    stage: Stage,
    store: Arc<Store>,
    trace: bool,
    /// The window, from any thread: to bring it to the front, and to be
    /// told what the network says.
    app: AppHandle<Client>,
    prefs: Prefs,
    look: Look,
    /// The colours in use, and whether the system is dark (as the window
    /// last drew).
    pub th: Theme,
    system_dark: std::cell::Cell<bool>,
    /// Whether one surface may show another through it: not where the
    /// system asks for less transparency (Glass is plain there).
    system_clear: std::cell::Cell<bool>,
    /// Whether the desktop shows what is behind the window (Clear glass).
    /// `Some(blurred)` where it does.
    window_through: std::cell::Cell<Option<bool>>,
    /// Whether the window's own surface lets through what is behind it
    /// (it was made so, and the desktop took it so): `crate::effects`
    /// reads it from Rune at every frame.
    surface_clear: std::cell::Cell<bool>,
    /// Whether the desktop says it can blur what is behind the window.
    blur_ok: std::cell::Cell<bool>,
    /// Whether the system asks for less motion: liquid metal stands still.
    system_calm: std::cell::Cell<bool>,
    /// The key of the identity kept first: it goes to every server no
    /// other was chosen for (`me_on` says who goes to one).
    me: String,
    /// The first identity's name: until it has one, the welcome asks.
    my_name: String,
    /// One's identities, the first first, and the servers each goes to.
    selves: Vec<crate::net::SelfView>,

    servers: Vec<Server>,
    active: Option<Key>,

    rows: std::rc::Rc<Vec<chat::Row>>,
    rows_for: Option<(Key, String)>,
    /// A picture came that the rows do not show yet: they are made anew
    /// once the updates at hand are taken in.
    rows_stale: bool,
    composer: TextEdit,
    /// It had the keys when it went, by what a server said
    /// ([`Self::line_went`]).
    line_had_keys: bool,
    /// What a field that is gone is given to write to (`Client::edit`).
    spare: TextEdit,
    /// The rows of the channel that were last on screen.
    seen_rows: std::ops::Range<usize>,
    replying: Option<(String, bool)>,
    editing: Option<String>,
    attachments: Vec<Attachment>,
    next_local: u64,
    /// Writing an ephemeral message; how long it is to be shown; and the
    /// files picked for it (with their sizes), read only when it is sent.
    eph: bool,
    eph_ttl: u32,
    eph_picks: Vec<(crate::net::EphPick, u64)>,
    mention: Option<chat::Mention>,
    /// What the chat keeps besides its rows (`chat::More`).
    more: chat::More,
    revealed: HashSet<String>,
    expanded: HashSet<String>,
    /// The voice stage's room, as wide as it was last laid out; the
    /// frame its fire is at, and when the next is due (`tx.clock()`).
    stage_width: std::cell::Cell<f32>,
    fire_frame: usize,
    fire_due: f64,
    /// The menu of speeds of a file that plays, by its controls' key, and
    /// its player.
    film_speeds: Option<(String, crate::film::Player)>,
    /// The window was made full screen for the large view of a film, and
    /// is made a window again when that closes; and whether it is full
    /// screen now, as the last drawing saw.
    film_full: bool,
    window_full: std::cell::Cell<bool>,
    /// Pictures of the rows came since they were last made.
    pictures_came: bool,
    /// The messages of the rows as parsed, kept from one rebuild to the
    /// next (`chat::Parsed`).
    parsed: RefCell<chat::Parsed>,

    /// Asked for while drawing, which may not change the window's state:
    /// hence the cell.
    pictures: RefCell<Pictures>,

    voice: VoiceStatus,
    muted: bool,
    deafened: bool,
    /// Whether one was muted before one deafened: so again after.
    muted_before_deafen: bool,
    gate: schatter_gate::Settings,
    talk_held: bool,
    /// How the key to talk can be heard while another program is in front;
    /// `None` until that is known, which is asked once it matters.
    pub elsewhere_way: Option<Way>,
    elsewhere_asked: bool,
    /// What listens for it, while something does, and how that stands.
    /// Each has a number, by which what an ended one said is told apart.
    elsewhere: Option<Watch>,
    elsewhere_no: u64,
    pub elsewhere_stands: Option<Standing>,
    /// The key last asked about, and whether this keyboard has it: for the
    /// settings, which are looked at while nothing listens.
    pub elsewhere_known: (String, bool),
    want_share: bool,
    /// What the share sends right now, while there is one.
    share_stats: Option<crate::net::ShareStats>,
    /// The window chosen to share, for this run only: a window's id names
    /// another window once its program has started again.
    share_window: Option<String>,
    /// The desktop was told to ask for the screen again, and nothing was
    /// shared since: the share menu says so.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    share_asks: bool,
    /// The programs that play sound, by name, each with what it plays, as
    /// last known while the share menu was open; `None` where they cannot
    /// be told apart (`schatter_share::playing`).
    share_playing: Option<Vec<(String, String)>>,
    levels: HashMap<String, f32>,
    /// Who is in the voice channel this client is in, and whose screen is
    /// shared there, as last seen: to play a tone for what changes.
    heard: HashSet<String>,
    /// The screens being watched, at most [`MAX_WATCHED`], and the picture
    /// of each that is drawn.
    watching: Vec<String>,
    /// The cameras being watched live, of the same number.
    cameras: Vec<String>,
    /// In which size each of them comes, by what the stage calls it.
    sizes: HashMap<String, crate::net::SizeSeen>,
    /// The cameras this machine has, as far as it was asked, and why the
    /// one chosen shows nothing.
    camera_list: Vec<schatter_share::Found>,
    camera_trouble: Option<String>,
    /// The settings show its picture; and whether the net thread was told
    /// that it is looked at.
    camera_shown: bool,
    camera_looks: bool,
    /// Those of them that stand in windows of their own; how many such
    /// windows were opened, for their keys; and the stage's changes they
    /// were last told of.
    apart: Vec<apart::Window>,
    apart_opened: u64,
    apart_seen: u64,
    /// One screen large, the others left out of the stage.
    stage_focus: Option<String>,
    /// The watched screens fill the window, which fills the screen.
    pub(crate) stage_full: bool,
    /// What the stage counted when the window last looked (`Stage::changes`).
    stage_seen: u64,
    /// The sound or film of the chat that plays, and what it counted when
    /// the window last looked (`Player::changes`).
    /// The files of the chat that play, each on a player of its own.
    pub(crate) players: crate::film::Players,
    player_seen: u64,

    dialog: Option<Dialog>,
    menu: Option<Menu>,
    /// Whether the menu that is open was seen by `poll`: one that opens
    /// while the keys drive is given them.
    menu_seen: bool,
    /// The menu was closed by a press outside it: the keys stay where
    /// that press put them, and do not go back to what opened it.
    pub(super) menu_pressed_away: bool,
    /// Where the open menu stands, as `poll` saw it: another place is
    /// another menu, which took the place of the one before.
    menu_at_seen: Option<(f32, f32)>,
    /// What had the keys when the open menu opened, to have them back
    /// when it closes (a web menu's trigger).
    menu_opener: Option<String>,
    /// Which channel was in view then: an entry that leads to another one
    /// (the list behind the bell, someone's "Message") gives the keys to
    /// the line to write in there, not back.
    menu_over: Option<(Key, String)>,
    /// What had the keys when the open dialog opened (before a menu, the
    /// menu's opener), to have them back when it closes (`Modal.svelte`'s
    /// `previous?.focus()`).
    dialog_opener: Option<String>,
    /// The dialog the open one was opened over ([`Client::open_over`]),
    /// shown again when it closes, and that one's opener.
    dialog_under: Option<Under>,
    /// Whose kept card was given the keys, so that it is given them once.
    card_focused: Option<String>,
    /// The button that copied last, which says so (`copied` of the web's
    /// settings and person menu) until a dialog or a menu opens or closes.
    copied: Option<String>,
    /// Whose card is open (`PersonCard.svelte`), and what it stands by.
    card: Option<members::Card>,
    /// The pointer resting on people, and the card that passed by.
    rest: card::Rest,
    /// One's own pictures as they are kept, and what came of a picture
    /// chosen for the card.
    own: card::Own,
    /// The person menu shows the details of their connection.
    card_details: bool,
    /// The share menu shows what only this program asks (what is shown,
    /// the pointer, the sound).
    share_more: bool,
    /// The line of the poke being written in the card of this member.
    card_poke: Option<(String, TextEdit)>,
    /// When a poke last rang.
    poke_rang: Option<Instant>,
    /// The term whose explanation is open (`rich::term`).
    term_hover: Option<rich::TermHover>,
    /// What the program says of itself, not of a server ([`Server::notice`]).
    notice: Option<Notice>,
    /// Why a call is not, lasting until it is put away: the reason and
    /// whether the call could not be made at all ("Voice unavailable").
    /// The tray and the keys that work in other programs.
    desk: crate::desktop::Desk,
    /// Whether closing the window keeps the program in the tray.
    keep_in_tray: Arc<std::sync::atomic::AtomicBool>,
    /// Whether the window asks to be looked at just now.
    asking: std::cell::Cell<bool>,
    /// Whether it was said in this run that closing keeps the program in
    /// the tray.
    told_tray: bool,
    /// The mentions the window's title counts.
    title_count: u32,
    /// The table this client sits at while its game waits for players.
    waiting: Option<crate::net::Waiting>,
    /// Which sound of the soundboard plays now (`SoundFrom::key`).
    board_playing: Option<String>,
    /// Whether the soundboard is open, and in edit mode.
    board_open: bool,
    board_edit: bool,
    /// Why voice is not there, until it is dismissed: with whether the call
    /// failed (the panel says "Voice unavailable") or ended on purpose (a
    /// note).
    voice_failure: Option<(String, bool)>,
    /// Whether the net thread was told that nothing of this person is
    /// passed on in the call.
    told_silenced: bool,
    /// When the pointer last moved over the watched screens, and when the
    /// next look at whether it has rested is due (`screens.rs`).
    stage_wake: Option<Instant>,
    /// Watched screens whose tiles are too narrow for everything over them to
    /// stand side by side (`screens::NARROW`).
    stage_narrow: std::collections::HashSet<String>,
    stage_wake_due: f64,
    /// Whether one's own share is open large.
    own_large: bool,
    /// The colour typed for the sound being changed.
    board_hex: TextEdit,
    /// The sound being changed in the soundboard, and the field for its name.
    board_pad: Option<(soundboard::Pad, TextEdit)>,
    /// Whether the sound being changed asks to be deleted, under Delete.
    board_delete: bool,
    /// Whether the window is in front: only then is what it shows read.
    window_active: bool,
    /// Whether the line to write in was given the focus since a channel
    /// came into view.
    focused: bool,
    /// Where the last press of a mouse button was, in window points, and
    /// where the last one that landed on text to select was
    /// ([`parts::keeps_selection`]): a press there starts a selection,
    /// which the line to write in taking the keys back would clear.
    last_press: (f32, f32),
    text_press: Option<(f32, f32)>,
    welcome: TextEdit,
    /// The server asked for at the start, with its invite or claim, held
    /// until there is a name to go in with: a server refuses one without.
    welcome_to: Option<(String, String)>,
    /// What came of an identity's file at the welcome (`true`: why not).
    welcome_said: Option<(bool, String)>,
    /// The first identity is sealed and does not open: this is shown and
    /// nothing else.
    shutter: Option<identity::Shutter>,
    /// How the identities' keys lie on the disk, for the settings, how many
    /// beside the first do not open, and how many of those and of the ones
    /// put aside lie there as they are.
    keeping: Option<crate::store::Keeping>,
    unopened: usize,
    open_beside: usize,
    /// They are being sealed.
    sealing: bool,
    /// The invite typed where a server asks for one.
    join: TextEdit,
    /// When the clock of [`Client::second`] last struck, and when the wake
    /// asked for it is due.
    ticked: Instant,
    wake_due: f64,
    /// When a server was last told how far a channel is read, and the
    /// mark that waits to be told (`chat.rs`, `mark_read`).
    read_told: Option<Instant>,
    read_owed: Option<(Key, String, i64)>,
    /// Seconds until what was freed is handed back to the system
    /// ([`hand_back`]): after the start, a share, a call, a channel that
    /// was left. 0 while nothing waits.
    hand_back_in: u8,
    /// The microphone's level and whether the gate lets it through, while a
    /// call or a test takes it; whether a test runs; whether it is heard.
    mic: Option<(f32, bool)>,
    mic_testing: bool,
    /// The title of the dialog being built, which names its panel.
    dialog_label: std::cell::RefCell<String>,
    /// Why the microphone test did not start, under it in the settings.
    mic_test_error: Option<String>,
    /// The page of the settings left last: where they open again.
    pub last_settings_tab: settings::Tab,
    /// How many dialogs were opened: a dialog's scrolling part carries it
    /// in its key, so that each opens at its top as the web's, built
    /// anew, does, not where the one before was left.
    pub dialog_opened: u64,
    monitoring: bool,
    /// Notifications shown, by the number they were given, for when one
    /// is clicked: the newest few.
    notes: std::collections::VecDeque<(u32, Key, String)>,
    next_note: u32,
    /// The watched screens that come with sound, and those muted here (for
    /// now, as on the web: the volume is what is kept).
    screen_sound: std::collections::BTreeSet<String>,
    screen_muted: std::collections::BTreeSet<String>,
    /// The offer last traced, so that it is traced once.
    offer_traced: Option<String>,
    /// How this copy can replace itself; `None` where it cannot.
    update_place: Option<crate::update::Place>,
    pub app_update: Option<AppUpdate>,
    /// What the first start took over from the desktop app, until the
    /// person closes its notice.
    moved: Option<crate::migrate::Report>,
    /// The version this program was updated from, until the person
    /// closes its notice.
    updated_from: Option<String>,
    /// The release of the patch notes opened in Settings → About, if not
    /// the newest (`changelog::newest`); `usize::MAX`: none open.
    pub notes_open: Option<usize>,
    /// A game, and which one it is (a new game ends the look at the one
    /// before).
    play: Option<crate::play::Play>,
    /// Whose turn the window last said it was, for `--trace`.
    play_turn: Option<(Option<u32>, bool)>,
    /// Whether each server had tables when the window last looked.
    tables: HashMap<Key, bool>,
    /// Whether games are heard (for this run of the program).
    game_sound: bool,
    /// Whether the game's panel has the keys (it says so itself).
    pub game_keys: bool,
    /// The game picked in the Games menu (`play::GAMES`), how many each
    /// was last set to be played by, and the keys the game was told are down.
    game_pick: &'static str,
    game_seats: HashMap<&'static str, u32>,
    game_held: Vec<i32>,
    /// The notifications behind the bell, of every server.
    inbox: crate::inbox::Inbox,
    /// The direct messages are looked at, not a server's channels.
    dm_view: bool,
    /// The conversation last open in the direct messages, to come back to.
    last_dm: Option<(Key, String)>,
    /// When the servers were last told that the person here does
    /// something ([`Client::note_active`]).
    active_told: Option<Instant>,
    /// Cases, items and skins (`cases`).
    cases: cases::CasesUi,
}

/// What stands for one's identity before any is known (never, but for
/// a list that is somehow empty).
static NO_SELF: crate::net::SelfView = crate::net::SelfView {
    id: String::new(),
    name: String::new(),
    servers: Vec::new(),
};

impl Client {
    /// The window's state, made on the thread that draws it. What the
    /// start asks for beyond that ([`Start::address`]) is done once the
    /// window runs: [`Client::started`].
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        net: mpsc::UnboundedSender<Cmd>,
        stage: Stage,
        players: crate::film::Players,
        store: Arc<Store>,
        me: String,
        start: Start,
        trace: bool,
        app: AppHandle<Client>,
    ) -> Self {
        let mut prefs = store.prefs();
        i18n::use_language(&prefs.language);
        // Started after an update: what changed is offered once.
        let own = env!("CARGO_PKG_VERSION");
        let updated_from = (!prefs.version_seen.is_empty()
            && crate::offer::newer(own, &prefs.version_seen))
        .then(|| prefs.version_seen.clone());
        if prefs.version_seen != own {
            prefs.version_seen = own.to_owned();
            if let Err(e) = store.save_prefs(&prefs) {
                log::warn!("{e}");
            }
        }
        let update_place = crate::update::place(store.dir());
        if let Some(place) = &update_place {
            place.sweep();
        }
        let look = Look {
            theme: prefs.theme.clone(),
            accent: prefs.accent.map(|a| (a.hue, a.chroma)),
        };
        let mut th = Theme::new(&look, true);
        th.faces = prefs.faces;
        th.still = prefs.less_motion;

        // The tray, and what it and keys outside the window ask for: said
        // on a thread of its own, taken in on the window's.
        let (desk, mut asks) = crate::desktop::Desk::start(tray_words(false, false));
        {
            let app = app.clone();
            let listening = std::thread::Builder::new()
                .name("asks".into())
                .spawn(move || {
                    while let Some(ask) = asks.blocking_recv() {
                        app.update(move |this: &mut Client, tx| this.asked(ask, tx));
                    }
                });
            if let Err(e) = listening {
                log::warn!("the tray is not listened to: {e}");
            }
        }
        let keep_in_tray = Arc::new(std::sync::atomic::AtomicBool::new(
            prefs.tray && desk.has_tray(),
        ));
        // A screen that comes, goes or changes its size is laid out anew.
        {
            let app = app.clone();
            stage.on_change(move || app.wake());
        }
        {
            let app = app.clone();
            players.on_change(move || app.wake());
        }

        let servers: Vec<Server> = store
            .list()
            .into_iter()
            .map(|(key, name)| Server::new(key, name))
            .collect();
        let active = store
            .active()
            .filter(|a| servers.iter().any(|s| s.key == *a))
            .or_else(|| servers.first().map(|s| s.key.clone()));
        let inbox = store.inbox(&me);

        let mut this = Self {
            net,
            stage_seen: stage.changes(),
            player_seen: players.changes(),
            players,
            stage,
            store,
            trace,
            app,
            my_name: start.name.clone(),
            selves: vec![crate::net::SelfView {
                id: me.clone(),
                name: start.name.clone(),
                servers: Vec::new(),
            }],
            prefs,
            look,
            th,
            // Until the window has drawn once and said otherwise.
            system_dark: std::cell::Cell::new(true),
            system_clear: std::cell::Cell::new(true),
            window_through: std::cell::Cell::new(None),
            surface_clear: std::cell::Cell::new(false),
            blur_ok: std::cell::Cell::new(false),
            system_calm: std::cell::Cell::new(false),
            me,
            servers,
            active,
            rows: std::rc::Rc::new(Vec::new()),
            rows_for: None,
            rows_stale: false,
            composer: TextEdit::new(""),
            line_had_keys: false,
            spare: TextEdit::new(""),
            seen_rows: 0..0,
            replying: None,
            editing: None,
            attachments: Vec::new(),
            next_local: 1,
            eph: false,
            eph_ttl: 600,
            more: Default::default(),
            eph_picks: Vec::new(),
            mention: None,
            revealed: HashSet::new(),
            expanded: HashSet::new(),
            stage_width: std::cell::Cell::new(0.0),
            fire_frame: 0,
            fire_due: 0.0,
            film_speeds: None,
            film_full: false,
            window_full: std::cell::Cell::new(false),
            pictures_came: false,
            parsed: RefCell::default(),
            pictures: RefCell::default(),
            voice: VoiceStatus::default(),
            muted: false,
            deafened: false,
            muted_before_deafen: false,
            gate: start.gate,
            talk_held: false,
            elsewhere_way: None,
            elsewhere_asked: false,
            elsewhere: None,
            elsewhere_no: 0,
            elsewhere_stands: None,
            elsewhere_known: (String::new(), true),
            want_share: false,
            share_stats: None,
            share_window: None,
            share_asks: false,
            share_playing: None,
            levels: HashMap::new(),
            heard: HashSet::new(),
            watching: Vec::new(),
            cameras: Vec::new(),
            sizes: HashMap::new(),
            camera_list: Vec::new(),
            camera_trouble: None,
            camera_shown: false,
            camera_looks: false,
            apart: Vec::new(),
            apart_opened: 0,
            apart_seen: 0,
            stage_focus: None,
            stage_full: false,
            dialog: None,
            menu: None,
            menu_seen: false,
            menu_pressed_away: false,
            menu_at_seen: None,
            menu_opener: None,
            menu_over: None,
            dialog_opener: None,
            dialog_under: None,
            card_focused: None,
            copied: None,
            card: None,
            rest: card::Rest::default(),
            own: card::Own::default(),
            card_details: false,
            share_more: false,
            card_poke: None,
            poke_rang: None,
            term_hover: None,
            notice: None,
            active_told: None,
            focused: false,
            last_press: (f32::NAN, f32::NAN),
            text_press: None,
            window_active: true,
            waiting: None,
            board_playing: None,
            board_open: false,
            voice_failure: None,
            told_silenced: false,
            stage_wake: None,
            stage_narrow: Default::default(),
            stage_wake_due: 0.0,
            own_large: false,
            board_hex: TextEdit::new(String::new()),
            title_count: 0,
            screen_sound: Default::default(),
            offer_traced: None,
            update_place,
            app_update: None,
            moved: start.moved.clone(),
            updated_from,
            notes_open: None,
            play: None,
            play_turn: None,
            tables: HashMap::new(),
            game_sound: true,
            game_keys: false,
            game_pick: crate::play::GAMES[0].id,
            game_seats: HashMap::new(),
            game_held: Vec::new(),
            cases: cases::CasesUi::default(),
            screen_muted: Default::default(),
            notes: std::collections::VecDeque::new(),
            next_note: 0,
            mic: None,
            mic_testing: false,
            dialog_label: Default::default(),
            mic_test_error: None,
            last_settings_tab: settings::Tab::Profile,
            dialog_opened: 0,
            monitoring: false,
            desk,
            keep_in_tray,
            asking: std::cell::Cell::new(false),
            told_tray: false,
            board_edit: false,
            board_pad: None,
            board_delete: false,
            welcome: TextEdit::new(start.name.clone()),
            welcome_to: None,
            welcome_said: None,
            shutter: None,
            keeping: None,
            unopened: 0,
            open_beside: 0,
            sealing: false,
            join: TextEdit::new(""),
            ticked: Instant::now(),
            read_told: None,
            read_owed: None,
            // Once after the start, which frees much of what it took.
            hand_back_in: 5,
            wake_due: 0.0,
            inbox,
            dm_view: false,
            last_dm: None,
        };
        if this.prefs.push_to_talk {
            this.send(Cmd::PushToTalk {
                on: true,
                held: false,
            });
        }
        this.take_keys();
        this
    }

    /// What the network thread says is taken in on the window's thread,
    /// at most [`HANDED_OVER`] updates at a time, in the order it was said.
    pub fn listen(app: AppHandle<Client>, mut updates: mpsc::Receiver<Update>) {
        let listening = std::thread::Builder::new()
            .name("updates".into())
            .spawn(move || {
                while let Some(first) = updates.blocking_recv() {
                    // A few at a time, so that a burst is one turn of the
                    // window and drawn once. The next are taken off the
                    // queue only once the window took these, so what a
                    // server floods the connection with waits there, where
                    // the queue has an end, and not in the window's own
                    // list of things to do, which has none.
                    let mut batch = vec![first];
                    while batch.len() < HANDED_OVER
                        && let Ok(next) = updates.try_recv()
                    {
                        batch.push(next);
                    }
                    let (done, taken) = std::sync::mpsc::channel::<()>();
                    app.update_if(move |this: &mut Client, tx| {
                        let mut changed = false;
                        let line = this.line_shown();
                        for update in batch {
                            changed |= this.took(update, tx);
                        }
                        match (line, this.line_shown()) {
                            (true, false) => this.line_went(tx),
                            // Back, with what stood in it: the keys too.
                            (false, true) if std::mem::take(&mut this.line_had_keys) => {
                                this.composer.focused = true;
                            }
                            _ => {}
                        }
                        // Pictures that came are shown: once for all of them.
                        if this.rows_stale {
                            this.rebuild();
                        }
                        drop(done);
                        changed
                    });
                    // Ends when the window ran it, or let go of it unrun.
                    let _ = taken.recv();
                }
                app.update(|this: &mut Client, _| {
                    this.notice = Some(Notice::new(
                        "The program's connection ended unexpectedly. Start it again.",
                        true,
                    ));
                });
            });
        if let Err(e) = listening {
            eprintln!("no thread for what the network says: {e}");
            std::process::exit(1);
        }
    }

    /// Before anything else, where the first identity does not open: the
    /// window shows that, and starts once there is somebody to be.
    pub fn shut(&mut self, shut: crate::store::Shut, boot: identity::Boot, start: Start) {
        self.trace(|| format!("shut {}", shut.why.name()));
        self.shutter = Some(identity::Shutter::new(shut, boot, start));
    }

    /// The window runs.
    pub fn begin(&mut self, start: Start, tx: &mut Tx) {
        if self.shutter.is_none() {
            self.started(start, tx);
        }
    }

    /// Once the window runs: the server asked for at the start, and the
    /// keys to the field that asks for a name where there is none.
    pub fn started(&mut self, start: Start, tx: &mut Tx) {
        self.look_at_keys();
        if let Some(r) = &self.moved {
            self.trace(|| {
                format!(
                    "moved {:?} {:?} sounds left {} {:?}",
                    r.taken, r.failed, r.sounds_left, r.sounds_failed
                )
            });
            if let Some(sealed) = &r.sealed {
                self.trace(|| format!("moves as a file {}", sealed.id));
            }
        }
        if let Some(aside) = &start.set_aside {
            self.trace(|| format!("set aside {}", aside.file));
            let (title, body) = if aside.kept {
                (t("native.identity.keptTitle"), t("native.identity.kept"))
            } else {
                (
                    t("core.identity.setAsideTitle"),
                    tp("native.identity.setAside", &[("file", &aside.file)]),
                )
            };
            self.open(
                Dialog::Confirm(dialogs::Confirm {
                    title,
                    body,
                    action: t("common.close"),
                    danger: false,
                    then: dialogs::Then::Nothing,
                }),
                tx,
            );
        }
        // Nobody has to enter a password to be here: whoever had to is told
        // how to do without, once.
        if self.dialog.is_none() && self.store.offers_off() {
            self.ask_seal_off(true, tx);
        }
        if self.my_name.trim().is_empty() {
            self.welcome.focused = true;
            if !start.address.is_empty() {
                self.welcome_to = Some((start.address, start.invite));
            }
        } else if !start.address.is_empty() {
            self.go_in(&start.address, &start.invite, tx);
        }
        self.rebuild();
    }

    /// To the server asked for at the start.
    pub(super) fn go_in(&mut self, address: &str, code: &str, tx: &mut Tx) {
        let (invite, claim) = split_code(code);
        self.send(Cmd::Connect {
            address: address.to_owned(),
            invite,
            claim,
            who: None,
        });
        if let Ok(key) = crate::store::canonical(address) {
            self.add_server(key.clone(), String::new());
            self.go_to(key, tx);
        }
    }

    /// What the tray or a key outside the window asked for.
    fn asked(&mut self, ask: crate::desktop::Ask, tx: &mut Tx) {
        use crate::desktop::Ask;
        match ask {
            Ask::Show => self.app.open(),
            Ask::Toggle => {
                let shown = self.app.is_visible();
                if shown {
                    self.hide(tx);
                } else {
                    self.app.open();
                }
                self.trace(|| format!("tray {}", if shown { "hides" } else { "shows" }));
            }
            Ask::Open(tag) => {
                self.app.open();
                if let Some((_, server, channel)) =
                    self.notes.iter().find(|(t, ..)| *t == tag).cloned()
                    && self.server(&server).is_some()
                {
                    self.close(tx);
                    self.go_to(server, tx);
                    // A poke is about no channel.
                    if !channel.is_empty() {
                        self.open_channel(channel, tx);
                    }
                }
            }
            // From the tray or a key pressed in another program: only in
            // a call, as the desktop app's (`app.svelte.ts`).
            Ask::Mute if self.voice.channel.is_some() => self.toggle_mute(),
            Ask::Deafen if self.voice.channel.is_some() => self.toggle_deafen(),
            Ask::Mute | Ask::Deafen => {}
            Ask::Leave => self.send(Cmd::LeaveVoice),
            Ask::Quit => tx.quit(),
        }
    }

    /// Takes the keys of the settings; says which the desktop refused.
    fn take_keys(&mut self) -> Vec<String> {
        let refused = self.desk.keys(
            self.prefs.global_mute.as_deref(),
            self.prefs.global_deafen.as_deref(),
        );
        if let Some(Dialog::Settings(d)) = &mut self.dialog {
            d.refused.clone_from(&refused);
        }
        self.keep_in_tray.store(
            self.prefs.tray && self.desk.has_tray(),
            std::sync::atomic::Ordering::Relaxed,
        );
        refused
    }

    fn send(&self, cmd: Cmd) {
        let _ = self.net.send(cmd);
    }

    fn trace(&self, line: impl FnOnce() -> String) {
        if self.trace {
            println!("TRACE {}", line());
        }
    }

    /// The key of the identity that goes to the server `key`: the one it
    /// knows (which the core holds to the one that went), else the one
    /// chosen for it, else the first.
    pub fn me_on(&self, key: &str) -> String {
        if let Some(st) = self.server(key).and_then(|s| s.state.as_ref()) {
            return st.me.id.clone();
        }
        self.self_on(key).id.clone()
    }

    /// What `who`, one of one's identities, is called now: before the
    /// worker says so.
    pub fn named(&mut self, who: &str, name: &str) {
        if let Some(v) = self.selves.iter_mut().find(|v| v.id == who) {
            v.name = name.to_owned();
        }
        if who == self.me {
            self.my_name = name.to_owned();
        }
    }

    /// The identity chosen for the server `key`, else the first.
    pub fn self_on(&self, key: &str) -> &crate::net::SelfView {
        self.selves
            .iter()
            .find(|v| v.servers.iter().any(|s| s == key))
            .or_else(|| self.selves.first())
            .unwrap_or(&NO_SELF)
    }

    /// The identity of the server in view, else the first: the one the
    /// profile shows and changes.
    pub fn self_in_view(&self) -> &crate::net::SelfView {
        match &self.active {
            Some(key) => self.self_on(key),
            None => self.selves.first().unwrap_or(&NO_SELF),
        }
    }

    pub fn server(&self, key: &str) -> Option<&Server> {
        self.servers.iter().find(|s| s.key == key)
    }

    fn server_mut(&mut self, key: &str) -> Option<&mut Server> {
        self.servers.iter_mut().find(|s| s.key == key)
    }

    pub fn active_server(&self) -> Option<&Server> {
        self.server(self.active.as_deref()?)
    }

    fn add_server(&mut self, key: Key, name: String) {
        if self.server(&key).is_none() {
            self.servers.push(Server::new(key, name));
        }
    }

    /// Looks at another server.
    pub fn go_to(&mut self, key: Key, tx: &mut Tx) {
        if self.active.as_ref() == Some(&key) {
            return;
        }
        self.stash_draft(tx);
        let _ = self.store.set_active(&key);
        self.active = Some(key);
        self.menu = None;
        self.card = None;
        self.focused = false;
        // A code typed for one server is not sent to another.
        self.join.clear();
        self.after_ready(tx);
        self.load_draft(tx);
    }

    fn save_prefs(&mut self) {
        self.prefs = self.prefs.clone().sane();
        if let Err(e) = self.store.save_prefs(&self.prefs) {
            self.notice = Some(Notice::new(&e, true));
        }
        self.share_follows();
    }

    /// A share that runs takes what was just chosen for it: its size,
    /// pictures a second, kind, pointer, sound and what it shows.
    pub(crate) fn share_follows(&mut self) {
        if !(self.voice.sharing && self.want_share) {
            return;
        }
        // What is gone is not shared, nor anything in its place: the
        // share goes on with what it has.
        let Some(target) = self.share_target() else {
            return;
        };
        let mut options = self.share_options();
        options.target = target;
        self.send(Cmd::ShareOptions(options));
    }

    /// Takes the look from the settings.
    fn apply_look(&mut self, tx: &mut Tx) {
        // Asked of the desktop every time: it is the theme's, and goes
        // with it.
        tx.set_window_backdrop(self.backdrop_wanted());
        self.look = Look {
            theme: self.prefs.theme.clone(),
            accent: self.prefs.accent.map(|a| (a.hue, a.chroma)),
        };
        i18n::use_language(&self.prefs.language);
        self.restyle();
    }

    /// The theme as it now is, everywhere.
    fn restyle(&mut self) {
        let mut th = Theme::with(&self.look, self.system_dark.get(), self.system_clear.get());
        th.faces = self.prefs.faces;
        th.still = self.prefs.less_motion;
        if let Some(blurred) = self.window_through.get() {
            th = th.seen_through(blurred);
        }
        self.th = th;
        self.rebuild();
    }

    /// The field `pick` finds, for a text field's `.on_edit(..)`, which
    /// must always be given one: where what held it is gone (a dialog
    /// that closed while a key was on its way), a spare that nothing
    /// reads.
    pub fn edit(&mut self, pick: fn(&mut Client) -> Option<&mut TextEdit>) -> &mut TextEdit {
        if pick(self).is_none() {
            return &mut self.spare;
        }
        // It was there a line ago. Should a `pick` ever say otherwise, a
        // field of its own that is never read again, rather than a panic.
        pick(self).unwrap_or_else(|| Box::leak(Box::new(TextEdit::new(""))))
    }

    /// Says what went wrong, on the server open (where it was asked for).
    pub(crate) fn say_notice(&mut self, text: impl Into<String>) {
        let key = self.active.clone();
        self.say_on(key.as_deref(), &text.into(), true);
    }

    /// Says what was done: not an error, and not drawn as one.
    pub(crate) fn say_info(&mut self, text: impl Into<String>) {
        let key = self.active.clone();
        self.say_on(key.as_deref(), &text.into(), false);
    }

    /// What was picked in the system's file window. Where none could be
    /// shown (on Linux, without a desktop portal that has one, or while
    /// another is still being opened) that is said, never swallowed: the
    /// button would seem to do nothing.
    pub(crate) fn file_picked<T>(
        &mut self,
        picked: Result<Option<T>, rune::FileDialogError>,
    ) -> Option<T> {
        match picked {
            Ok(picked) => picked,
            Err(e) => {
                let why = no_file_window(&e);
                self.say_on(None, &why, true);
                None
            }
        }
    }

    /// Says something of this server, seen while it is open; without a
    /// server (or one that is gone), of the program.
    pub(crate) fn say_on(&mut self, server: Option<&str>, text: &str, error: bool) {
        self.trace(|| format!("notice {}{text}", if error { "" } else { "(info) " }));
        let notice = Notice::new(text, error);
        match server.and_then(|k| self.server_mut(k)) {
            Some(s) => s.notice = Some(notice),
            None => self.notice = Some(notice),
        }
    }

    /// The notice to draw: [`notice_shown`].
    pub(crate) fn notice(&self) -> Option<&Notice> {
        notice_shown(&self.servers, self.active.as_deref(), self.notice.as_ref())
    }

    // ----------------------------------------------------- from the net

    /// Takes in what the network thread said. Says whether the window is
    /// to be drawn again for it.
    fn took(&mut self, update: Update, tx: &mut Tx) -> bool {
        match update {
            Update::Status { server, status } => {
                self.add_server(server.clone(), String::new());
                self.trace(|| format!("status {}", status_word(&status)));
                if let ConnStatus::Failed { why, .. } = &status {
                    self.trace(|| format!("failed {why}"));
                }
                // A person's card or menu is of what a server said; when it
                // drops, they are not kept open over a list that is gone.
                if !matches!(status, ConnStatus::Online) {
                    self.close_person_of(&server);
                }
                if let Some(s) = self.server_mut(&server) {
                    s.status = status;
                }
            }
            Update::Online { server, ready } => {
                self.add_server(server.clone(), ready.server.name.clone());
                if self.active.is_none() {
                    self.active = Some(server.clone());
                }
                self.cases_ready(&server, ready.cases.as_ref());
                let store = self.store.clone();
                let mut reads = Vec::new();
                let mut edits = Vec::new();
                if let Some(s) = self.server_mut(&server) {
                    s.gone_to_as(&ready.me.id);
                    edits = s.enc.begin();
                    let before = reads_of(
                        s.state
                            .as_ref()
                            .filter(|st| st.server.id == ready.server.id),
                    );
                    s.prefs = ready.prefs.clone();
                    s.blocked = ready.blocked.clone();
                    s.dm_open = ready.dm_open;
                    s.soundboard = ready.soundboard.clone();
                    s.storage = ready.storage;
                    s.saved_name = ready.server.name.clone();
                    // Quotes are asked for anew: what was kept may be of
                    // another server, or have changed meanwhile.
                    s.previews.clear();
                    s.asked_previews.clear();
                    // And names: a set that was full would ask for no more.
                    s.asked_names.clear();
                    // Who reacted is asked again: what was given and taken
                    // back meanwhile did not arrive.
                    s.reacted = reacted::Reacted::default();
                    s.take_ready(*ready);
                    if let Some(state) = &mut s.state {
                        reads = settle_reads(&store, state, &before);
                        reads.extend(move_archive(&store, state, &server, &s.eph_unseen));
                    }
                    reads.extend(s.ask_for_unsent());
                }
                for request in reads {
                    self.send(Cmd::Request {
                        server: server.clone(),
                        request,
                    });
                }
                if let Some(s) = self.server(&server)
                    && let Some(state) = &s.state
                {
                    self.trace(|| {
                        format!(
                            "ready members={} channels={}",
                            state.members.len(),
                            state.channels.len()
                        )
                    });
                    if !s.pending.is_empty() {
                        self.trace(|| format!("unsent {}", s.pending.len()));
                    }
                }
                if self.active.as_deref() == Some(server.as_str()) {
                    self.after_ready(tx);
                }
                self.tables_now(&server);
                // An edit that waited for a key when the connection went.
                for (channel, id, text) in edits {
                    let why = t("core.conn.lostMessage");
                    self.edit_refused(&server, &channel, &id, &text, why, tx);
                }
            }
            Update::EncAsked {
                server,
                channel,
                act,
            } => self.enc_asked(&server, channel, act, tx),
            Update::Frame { server, frame } => {
                // Whether the server has tables shows in these.
                let tables = matches!(*frame, Frame::Server { .. } | Frame::Ready(_));
                // A message for a channel that is not on screen changes the
                // marks beside its channel and its server, or nothing that
                // is drawn: a busy channel elsewhere is no reason to build
                // the window again for each of its messages.
                let aside = match &*frame {
                    Frame::Message { m } if self.dialog.is_none() => {
                        let on_screen = self.active.as_deref() == Some(server.as_str())
                            && self
                                .rows_for
                                .as_ref()
                                .is_some_and(|(k, c)| *k == server && *c == m.channel);
                        (!on_screen)
                            .then(|| self.server(&server).map(Server::marks))
                            .flatten()
                    }
                    _ => None,
                };
                self.frame(server.clone(), *frame, tx);
                if tables {
                    self.tables_now(&server);
                }
                if let Some(before) = aside
                    && self.server(&server).map(Server::marks) == Some(before)
                {
                    return false;
                }
            }
            Update::Game(started) => self.game_started(*started, tx),
            Update::GameOver { server, table, why } => self.game_over(&server, &table, &why),
            Update::Share(stats) => self.share_stats = stats,
            Update::Cameras(found) => {
                self.trace(|| format!("cameras {}", found.len()));
                self.camera_list = found;
            }
            Update::CameraTrouble(why) => {
                // Said where the camera is looked at, or as a notice.
                if self.camera_looks {
                    self.camera_trouble = Some(why);
                } else {
                    self.say_notice(why);
                }
            }
            Update::VoiceError { text, failed } => {
                self.trace(|| format!("voice-error {failed} {text}"));
                self.voice_failure = Some((cut(&text, 300), failed));
            }
            Update::Voice(voice) => {
                // A call that starts again puts away what was said of the
                // one before.
                if !voice.connected {
                    self.levels.clear();
                } else {
                    self.voice_failure = None;
                }
                if !voice.sharing {
                    self.share_stats = None;
                }
                // The question whether the camera goes on is about this call:
                // it closes with it, and nothing is there to say yes to.
                if !voice.connected && matches!(self.dialog, Some(Dialog::Camera(_))) {
                    self.close(tx);
                }
                if voice.channel.is_none() {
                    self.want_share = false;
                    self.screen_sound.clear();
                    self.screen_muted.clear();
                    self.unwatch();
                }
                // A call that was made again knows nothing of what was
                // watched on the one before: ask again.
                if voice.connected && !self.voice.connected {
                    self.sizes.clear();
                    for user in self.watching.clone() {
                        self.send(Cmd::Watch { user, on: true });
                    }
                    for user in self.cameras.clone() {
                        self.send_camera(CameraCmd::Watch { user, on: true });
                    }
                }
                if voice.connected && !self.voice.connected {
                    self.cue(Cue::Join);
                    // Who is there already comes without a tone.
                    if let (Some(server), Some(channel)) = (&voice.server, &voice.channel)
                        && let Some(state) = self.server(server).and_then(|s| s.state.as_ref())
                    {
                        self.heard = state
                            .voices_in(channel)
                            .flat_map(|v| {
                                let screen = v.screen.then(|| format!("screen:{}", v.user));
                                std::iter::once(v.user.clone()).chain(screen)
                            })
                            .collect();
                    }
                }
                if voice.channel.is_none() {
                    self.heard.clear();
                }
                // A share or a call ended: its threads free what they held
                // in a moment, and then it is handed back.
                if (self.voice.sharing && !voice.sharing)
                    || (self.voice.channel.is_some() && voice.channel.is_none())
                {
                    self.hand_back_in = 3;
                }
                if !voice.connected && self.voice.connected && voice.channel.is_none() {
                    self.cue(Cue::Leave);
                }
                self.voice = voice;
            }
            Update::Levels(levels) => {
                let levels: HashMap<String, f32> = levels.into_iter().collect();
                // Five times a second in a call, and never twice the same.
                // Only who speaks is drawn, not how loud: the window is
                // built again when someone starts or stops.
                let same = speakers(&levels) == speakers(&self.levels);
                self.levels = levels;
                if same {
                    return false;
                }
            }
            Update::Size { key, seen } => {
                self.trace(|| format!("size {} {seen:?}", cut_id(&key)));
                self.size_said(key, seen);
            }
            Update::ScreenSound { user, on } => {
                self.trace(|| format!("screen-sound {} {on}", cut_id(&user)));
                if !on {
                    self.screen_sound.remove(&user);
                    self.screen_muted.remove(&user);
                } else if self.screen_sound.len() < 64 {
                    self.screen_sound.insert(user);
                }
            }
            Update::Mic(mic) => {
                // Only the settings show it: nothing else is drawn again.
                let shown = matches!(self.dialog, Some(Dialog::Settings(_)));
                if mic.is_none() {
                    self.mic_testing = false;
                }
                // Speaking counts as being there, like typing and clicking
                // do (`App.svelte`).
                if speaking_is_activity(mic, self.voice.connected, self.muted) {
                    self.note_active();
                }
                self.mic = mic;
                if !shown {
                    return false;
                }
            }
            Update::Notice(text) => self.say_notice(text),
            Update::TestError(why) => {
                self.trace(|| format!("test-error {why:?}"));
                self.mic_test_error = why.map(|w| cut(&w, 300));
                // A test that did not start is not one that runs.
                if self.mic_test_error.is_some() {
                    self.mic_testing = false;
                }
            }
            Update::Waiting(waiting) => {
                if self.waiting == waiting {
                    return false;
                }
                self.trace(|| match &waiting {
                    Some(w) => format!("waiting {} {} of {}", w.game, w.here, w.seats),
                    None => "waiting none".to_owned(),
                });
                self.waiting = waiting;
                self.rebuild();
            }
            // Lights its pad, and the soundboard's button in the voice
            // panel.
            Update::SoundPlaying(key) => {
                self.trace(|| format!("sound playing {}", key.is_some()));
                self.board_playing = key;
            }
            Update::Poking { server, id, to } => {
                if let Some(s) = self.server_mut(&server) {
                    if s.pokes_sent.len() >= MAX_POKES_SENT {
                        s.pokes_sent.pop_front();
                    }
                    s.pokes_sent.push_back((id, to));
                }
                return false;
            }
            Update::NotSent { server, id, why } => {
                if let Some(s) = self.server_mut(&server)
                    && let Some(p) = s.pending.iter_mut().find(|p| p.id == id)
                {
                    p.failed = Some(cut(&why, 200));
                }
                self.rebuild();
            }
            Update::Picture { wanted, picture } => {
                // A picture in the rows is drawn once they are made again,
                // after this batch (`poll`); a whole one is drawn from
                // where it is kept.
                self.pictures_came |= !wanted.whole();
                self.pictures.get_mut().arrived(&wanted, picture);
                // The rows hold the pictures they were made with.
                self.rows_stale = !self.rows.is_empty();
            }
            Update::Own { who, card, picture } => {
                self.own.set(who, card, picture.map(|p| p.pixels));
            }
            Update::Selves(selves) => {
                let keys: Vec<&str> = selves.iter().map(|v| v.id.as_str()).collect();
                self.own.keep_only(&keys);
                if let Some(first) = selves.first() {
                    self.me = first.id.clone();
                    if !first.name.trim().is_empty() {
                        self.my_name = first.name.clone();
                    }
                }
                self.selves = selves;
                self.rebuild();
            }
            Update::CardMade(made) => self.card_made(made),
            Update::PictureLater(wanted) => {
                // Not fetched now (that server's share of the queue was
                // full): forgotten, and asked for again when it is drawn
                // next, not left loading for good.
                let pictures = self.pictures.get_mut();
                if matches!(pictures.known.get(&wanted), Some(Pic::Loading)) {
                    pictures.known.remove(&wanted);
                    pictures.used.retain(|w| w != &wanted);
                }
            }
            Update::Upload { local, progress } => {
                // One upload backs one attachment: the same bytes twice
                // would fail the whole message, so the second is dropped
                // (`chat.file.duplicate`) as the web client does.
                if let Progress::Done(f) = &progress
                    && self.chat_duplicate(local, &f.h)
                {
                    self.attachments.retain(|a| a.local != local);
                    self.say_notice(t("chat.file.duplicate"));
                    return true;
                }
                if let Some(a) = self.attachments.iter_mut().find(|a| a.local == local) {
                    a.progress = progress;
                }
                self.folder_uploads_done();
            }
            Update::EphFile {
                server,
                id,
                author,
                file,
                data,
            } => {
                let held: usize = self
                    .servers
                    .iter()
                    .flat_map(|s| &s.ephemeral)
                    .flat_map(|e| &e.files)
                    .filter_map(|f| f.data.as_ref().map(|d| d.len()))
                    .sum();
                let trace = self.trace;
                if let Some(f) = self
                    .server_mut(&server)
                    .and_then(|s| s.eph_file(&id, &author, file))
                    // Once whole it stays what it was.
                    && f.data.is_none()
                {
                    f.got = f.size;
                    if held.saturating_add(data.len()) > EPH_BYTES {
                        f.error = Some(t("chat.eph.tooMuch"));
                    } else {
                        if trace {
                            println!("TRACE eph-file {} {}", f.name, data.len());
                        }
                        f.data = Some(data);
                    }
                }
                self.rebuild();
            }
            Update::EphGot {
                server,
                id,
                author,
                file,
                got,
            } => {
                if let Some(f) = self
                    .server_mut(&server)
                    .and_then(|s| s.eph_file(&id, &author, file))
                {
                    f.got = got.min(f.size);
                }
                self.rebuild();
            }
            Update::EphBroken {
                server,
                id,
                author,
                file,
                why,
            } => {
                if let Some(f) = self
                    .server_mut(&server)
                    .and_then(|s| s.eph_file(&id, &author, file))
                    && f.data.is_none()
                {
                    f.error = Some(t(match why {
                        crate::net::EphWhy::Damaged => "chat.eph.damaged",
                        crate::net::EphWhy::NotSigned => "core.file.notSigned",
                        crate::net::EphWhy::TooMuch => "chat.eph.tooMuch",
                    }));
                }
                self.rebuild();
            }
            Update::FilePlay { id, how } => self.file_play(id, how),
            Update::EphOwn { server, id, files } => {
                self.eph_own(&server, &id, files);
            }
            Update::EphRefused { server, id, why } => {
                self.eph_refused(&server, &id, why);
            }
            Update::EditRefused {
                server,
                channel,
                id,
                text,
                why,
            } => {
                self.edit_refused(&server, &channel, &id, &text, why, tx);
            }
            Update::EphFailed { server, id, why } => {
                if let Some(e) = self.server_mut(&server).and_then(|s| s.eph_mut(&id)) {
                    e.sending = false;
                    e.failed = Some(cut(&why, 200));
                }
                self.rebuild();
            }
            Update::EphLost { server } => {
                if let Some(s) = self.server_mut(&server) {
                    for e in &mut s.ephemeral {
                        if e.mine && (e.sending || e.to.is_none()) && e.failed.is_none() {
                            e.sending = false;
                            e.failed = Some(t("core.conn.brokeOff"));
                        }
                        if !e.mine {
                            for f in e.files.iter_mut().filter(|f| f.data.is_none()) {
                                f.error.get_or_insert_with(|| t("core.conn.brokeOff"));
                            }
                        }
                    }
                }
                self.rebuild();
            }
            Update::Saved { name, error } => self.saved(&name, error),
            // Kept in the program's folder and checked: the system's
            // picture viewer opens it.
            Update::Opened { name, got } => match got {
                Ok(path) => {
                    self.trace(|| format!("opened {}", path.display()));
                    if let Err(e) = tx.open_path(&path) {
                        self.say_notice(format!("{}: {e}", cut(&name, 100)));
                    }
                }
                Err(e) => self.say_notice(format!("{}: {e}", cut(&name, 100))),
            },
        }
        true
    }

    /// Whether there is a line to write in, in the channel that is open.
    fn line_shown(&self) -> bool {
        self.active_server().is_some_and(|s| {
            let open = |c: &String| self.dm_view == s.dm_peer(c).is_some() && s.writes_in(c);
            s.status == ConnStatus::Online && s.selected.as_ref().is_some_and(open)
        })
    }

    /// The line to write in went, by what a server said or by its connection:
    /// nothing has the keys then. Rune would hand them on to whatever follows
    /// it, and the Return of whoever types on would press that, a channel in
    /// the list for one: the next line would go into it.
    fn line_went(&mut self, tx: &mut Tx) {
        let here = |k: &str| k.starts_with("chat-") || k.starts_with("enc-");
        if self.dialog.is_none() && (self.composer.focused || tx.focused().is_some_and(here)) {
            self.trace(|| "keys nowhere".into());
            self.line_had_keys = std::mem::take(&mut self.composer.focused);
            self.focused = true;
            tx.blur();
        }
    }

    /// The keys go back to what opened a dialog or a menu that closes; or
    /// nowhere, where that went with the line to write in ([`Self::line_went`]).
    fn keys_back(&mut self, opener: String, tx: &mut Tx) {
        let of_state = opener.starts_with("enc-");
        if (of_state || opener.starts_with("chat-")) && !self.line_shown() {
            self.trace(|| "keys nowhere".into());
            tx.blur();
        } else if of_state {
            // What was said of the channel is over, and its buttons with it.
            self.composer.focused = true;
        } else {
            tx.focus_when_shown(opener, tx.focus_visible());
        }
        self.focused = true;
    }

    /// What is on screen after a server said what is there.
    fn after_ready(&mut self, tx: &mut Tx) {
        let Some(key) = self.active.clone() else {
            return;
        };
        let Some(s) = self.server_mut(&key) else {
            return;
        };
        if s.state.is_none() {
            self.rows = std::rc::Rc::new(Vec::new());
            self.rows_for = None;
            return;
        }
        s.settle_selected();
        if let Some(channel) = self.server(&key).and_then(|s| s.selected.clone()) {
            self.select(channel, tx);
        } else {
            self.rows = std::rc::Rc::new(Vec::new());
            self.rows_for = None;
        }
        // Someone watched who is gone, or whose share ended.
        self.drop_gone_watches();
    }

    /// Stops watching the screens that are no longer shared.
    fn drop_gone_watches(&mut self) {
        let gone: Vec<String> = self
            .watching
            .iter()
            .filter(|user| {
                !self
                    .voice_server_state()
                    .is_some_and(|st| st.voice.get(*user).is_some_and(|v| v.screen))
            })
            .cloned()
            .collect();
        for user in gone {
            self.unwatch_one(&user);
        }
        let on = self.camera_users();
        for user in self.cameras.clone() {
            if !on.contains(&user) {
                self.unwatch_camera(&user);
            }
        }
    }

    /// The state of the server the voice call is on.
    pub fn voice_server_state(&self) -> Option<&State> {
        self.server(self.voice.server.as_deref()?)?.state.as_ref()
    }

    fn frame(&mut self, key: Key, frame: Frame, tx: &mut Tx) {
        let active = self.active.as_deref() == Some(key.as_str());
        let selected = self.server(&key).and_then(|s| s.selected.clone());
        // What the web client calls viewing (`isViewing`), for counting and
        // for reading alike: the window in front and focused, this server
        // and channel open, and no dialog over them.
        let viewing = active && self.window_active && self.dialog.is_none();
        let me = self.me_on(&key);
        let trace = self.trace;
        let dm_view = self.dm_view;
        let now = time::now_ms();
        let store = self.store.clone();
        if self.cases_frame(&key, &frame) {
            return;
        }
        self.dialog_frame(&key, &frame);
        let Some(s) = self.server_mut(&key) else {
            return;
        };
        let Some(state) = &mut s.state else { return };
        // The same server again after a gap: what was read since may not
        // have reached it.
        let reads_before = matches!(frame, Frame::Ready(_)).then(|| reads_of(Some(&*state)));
        // A channel not known before, to be taken as read as far as it goes.
        let new_channel = match &frame {
            Frame::Channel { channel } if state.channel(&channel.id).is_none() => {
                Some(channel.id.clone())
            }
            _ => None,
        };
        if matches!(frame, Frame::Ready(_)) {
            state.hold(s.pending.iter().map(|p| p.channel.clone()));
        }
        let was_guest = state.is_guest();
        let changed = state.apply(&frame);
        if self.enc_frame(&key, &frame, tx) {
            return;
        }
        let Some(s) = self.server_mut(&key) else {
            return;
        };
        let Some(state) = &mut s.state else { return };
        // Whether it was asked for or is read again: what is there did get
        // through.
        if let Frame::History { messages, .. } | Frame::Messages { messages, .. } = &frame {
            unsent::got_through(&mut s.pending, &me, messages);
        }
        // What a guest was told is not there may be there for a member.
        if state.is_guest() != was_guest {
            s.previews.clear();
            s.asked_previews.clear();
        }
        // The page a jump asked for has come, or the connection has been
        // made again and nothing is waited for.
        if s.jumping.as_ref().is_some_and(|(channel, _)| match &frame {
            Frame::History { channel: c, .. } => c == channel,
            Frame::Ready(_) => true,
            _ => false,
        }) {
            s.jumping = None;
        }
        if let Some(id) = &new_channel {
            settle_new_channel(&store, state, id);
        }
        let reads = reads_before
            .map(|before| {
                let mut asked = settle_reads(&store, state, &before);
                asked.extend(move_archive(&store, state, &key, &s.eph_unseen));
                asked
            })
            .unwrap_or_default();
        // What `ready` says that the state does not keep.
        if let Frame::Ready(ready) = &frame {
            s.prefs = ready.prefs.clone();
            s.blocked = ready.blocked.clone();
            s.dm_open = ready.dm_open;
            s.soundboard = ready.soundboard.clone();
            s.storage = ready.storage;
            if trace {
                let sounds: Vec<String> = ready
                    .soundboard
                    .sounds
                    .iter()
                    .take(20)
                    .map(|s| {
                        format!(
                            "{}:{:?}:{}",
                            s.name,
                            s.role,
                            s.color.as_deref().unwrap_or("-")
                        )
                    })
                    .collect();
                println!("TRACE sounds {}", sounds.join(" "));
            }
        }
        // Messages of one's own, signed as they stand: a reaction to one is
        // known as such later, also once its channel is not loaded.
        let mine: Vec<(String, String, String)> = match &frame {
            Frame::Message { m } => std::slice::from_ref(m),
            Frame::History { messages, .. } => messages.as_slice(),
            _ => &[],
        }
        .iter()
        .filter(|m| m.author == me && m.verified)
        .take(crate::inbox::MAX_MINE)
        .map(|m| (m.id.clone(), m.channel.clone(), inbox::words_of(state, m)))
        .collect();
        // What goes on the list behind the bell, and what comes off it.
        let mut listed: Option<crate::inbox::Entry> = None;
        let mut read_in: Option<String> = None;
        let mut gone: Option<String> = None;
        // A reaction of someone else's, and whether its message is in the
        // log: `Some(Some(words))` and ours, `Some(None)` and not ours.
        let mut reacted: Option<inbox::Reacted> = None;
        // A conversation that was asked for, to open.
        let mut asked_dm: Option<String> = None;
        let mut notify: Option<(String, String, String, String)> = None;
        // A direct message that came, and whether its conversation is set
        // to notify about nothing.
        let mut dm_came: Option<bool> = None;
        // A poke that came (who, their line), and what to say of one sent.
        let mut poked: Option<(String, String, String)> = None;
        let mut said: Option<String> = None;
        match &frame {
            // Signed by whoever it says, for this client: the core saw to
            // that. What it carries is still cut here, and shown as it is.
            Frame::Poke { from, id, text, .. } => {
                if s.has("poke")
                    && let Some(line) = s.take_poke(from, id, text)
                {
                    let name = s
                        .state
                        .as_ref()
                        .map_or_else(String::new, |st| st.name_of(from));
                    listed = Some(crate::inbox::Entry {
                        kind: crate::inbox::Kind::Poke,
                        server: key.clone(),
                        channel: String::new(),
                        msg: cut(id, 64),
                        from: from.clone(),
                        emoji: String::new(),
                        text: line.clone(),
                        at: now,
                        read: false,
                    });
                    poked = Some((cut(&name, 32), line, cut(id, 64)));
                }
            }
            Frame::Poked { id } => {
                if let Some(at) = s.pokes_sent.iter().position(|(sent, _)| sent == id)
                    && let Some((_, to)) = s.pokes_sent.remove(at)
                {
                    said = Some(tp(
                        "people.poke.sent",
                        &[("name", &cut(&state.name_of(&to), 32))],
                    ));
                }
            }
            Frame::Message { m } => {
                // The message this client sent, confirmed.
                s.pending.retain(|p| p.id != m.id);
                // A conversation between two counts here too.
                if let Some(dm) = state.dms.iter_mut().find(|d| d.channel == m.channel) {
                    dm.last_seq = dm.last_seq.max(m.seq);
                }
                let ping = m.author != me && pings(m, &me);
                let dm = state.dms.iter().any(|d| d.channel == m.channel);
                let seen =
                    viewing && selected.as_deref() == Some(m.channel.as_str()) && dm_view == dm;
                // A message where nothing is written (a voice channel of a
                // server without `voice_text`) has no place to be read in:
                // it is neither counted, listed nor notified.
                let placed = dm
                    || state
                        .channel(&m.channel)
                        .is_some_and(|c| has_chat(state, c));
                if placed
                    && !seen
                    && m.author != me
                    && (ping || dm)
                    // As the web client counts: not what someone blocked wrote,
                    // and only what its author signed (a count that a forger
                    // or a blocked person could raise would be theirs to ring).
                    && m.verified
                    && !s.blocked.contains(&m.author)
                    && let Some(c) = state.channels.iter_mut().find(|c| c.id == m.channel)
                {
                    c.mentions = c.mentions.saturating_add(1);
                }
                if !seen && m.author != me && dm {
                    let n = s.dm_mentions.entry(m.channel.clone()).or_default();
                    *n = n.saturating_add(1);
                }
                // A message that mentions us, or a direct message, goes on
                // the list behind the bell: only as its author signed it, as
                // the list shows it under their name.
                if placed
                    && !seen
                    && m.author != me
                    && (ping || dm)
                    && m.verified
                    && !s.blocked.contains(&m.author)
                    && s.level(&m.channel) != "none"
                    && let Some(state) = &s.state
                {
                    listed = Some(crate::inbox::Entry {
                        kind: if dm {
                            crate::inbox::Kind::Dm
                        } else {
                            crate::inbox::Kind::Mention
                        },
                        server: key.clone(),
                        channel: m.channel.clone(),
                        msg: m.id.clone(),
                        from: m.author.clone(),
                        emoji: String::new(),
                        text: inbox::words_of(state, m),
                        at: now,
                        read: false,
                    });
                }
                if placed && m.author != me && !s.blocked.contains(&m.author) {
                    let level = s.level(&m.channel);
                    if dm {
                        dm_came = Some(level == "none");
                    }
                    let wanted = match level.as_str() {
                        "all" => true,
                        "mentions" => ping || dm,
                        _ => false,
                    };
                    if wanted && let Some(state) = &s.state {
                        let author = shown_name(state, &m.author);
                        let place = match state.channel(&m.channel) {
                            Some(c) => tp(
                                "core.notify.inChannel",
                                &[
                                    ("channel", &cut(&c.name, 48)),
                                    ("server", &cut(&state.server.name, 48)),
                                ],
                            ),
                            None => tp(
                                "core.notify.inDm",
                                &[("server", &cut(&state.server.name, 48))],
                            ),
                        };
                        let files: Vec<String> = m.files.iter().map(|f| f.n.clone()).collect();
                        let words = match m.seal {
                            schatter_core::Seal::Shut => encrypted::shut_text(m.shut),
                            _ => markup::plain(&m.content, &|id| state.name_of(id)),
                        };
                        let body = note_body(words, &files);
                        notify = Some((
                            tp(
                                "core.notify.title",
                                &[("author", &author), ("where", &place)],
                            ),
                            cut(&body, 200),
                            m.channel.clone(),
                            m.id.clone(),
                        ));
                    }
                }
                if self.trace
                    && let Some(state) = &self.server(&key).and_then(|s| s.state.as_ref())
                {
                    let channel = state.channel(&m.channel).map_or("?", |c| c.name.as_str());
                    println!(
                        "TRACE message {channel} {} {} {}",
                        state.name_of(&m.author),
                        if m.verified { "signed" } else { "UNSIGNED" },
                        m.content.replace('\n', " ")
                    );
                    if let Some(invitation) =
                        m.meta.as_deref().and_then(crate::play::Invitation::read)
                    {
                        println!(
                            "TRACE invitation {} from {} table={}",
                            invitation.name.to_lowercase(),
                            state.name_of(&m.author),
                            invitation.table
                        );
                    }
                }
            }
            Frame::Read { channel, seq } => {
                if let Some(dm) = state.dms.iter_mut().find(|d| d.channel == *channel) {
                    dm.read_seq = Some(*seq);
                }
                // Read up to its newest message, here or on another device.
                let newest = state.channel(channel).map(|c| c.last_seq).or_else(|| {
                    state
                        .dms
                        .iter()
                        .find(|d| d.channel == *channel)
                        .map(|d| d.last_seq)
                });
                if newest.is_some_and(|last| *seq >= last) {
                    s.dm_mentions.remove(channel);
                    read_in = Some(channel.clone());
                }
            }
            // Signed by its author and of now, or the core would not have
            // passed it on.
            Frame::Eph { e } => {
                let Some(files) = schatter_core::ephemeral::files(e.meta.as_deref()) else {
                    return;
                };
                if s.blocked.contains(&e.author) || s.ephemeral.iter().any(|x| x.id == e.id) {
                    return;
                }
                // Shown for what is left of its time, counted from when
                // it was signed, and once.
                let now = time::now_ms();
                let left = schatter_core::ephemeral::until(e, now).saturating_sub(now);
                if left <= 0 || !s.eph_seen.first(e, now) {
                    return;
                }
                // From someone we have no conversation with yet: it is
                // ours with them if its id says so; else no place of ours.
                let known = state.channel(&e.channel).is_some()
                    || state.dms.iter().any(|d| d.channel == e.channel);
                if !known {
                    let ours = e.author != me
                        && schatter_proto::dm_channel_id(&state.server.id, &me, &e.author)
                            == e.channel;
                    if !ours || state.dms.len() >= 1000 {
                        return;
                    }
                    state.dms.push(schatter_core::wire::Dm {
                        channel: e.channel.clone(),
                        peer: e.author.clone(),
                        last_seq: 0,
                        read_seq: Some(0),
                        archived: None,
                    });
                }
                if s.ephemeral.len() >= EPH_ITEMS {
                    s.ephemeral.remove(0);
                }
                s.ephemeral.push(EphItem {
                    id: cut(&e.id, 64),
                    channel: e.channel.clone(),
                    author: e.author.clone(),
                    content: cut(&e.content, markup::MAX_TEXT),
                    at: e.at,
                    until: Instant::now() + Duration::from_millis(left.unsigned_abs()),
                    files: files
                        .into_iter()
                        .map(|f| EphFile {
                            name: cut(&f.name, 200),
                            size: f.size,
                            mime: cut(&f.mime, 100),
                            spoiler: f.spoiler,
                            got: 0,
                            data: None,
                            error: None,
                        })
                        .collect(),
                    mine: false,
                    to: None,
                    sending: false,
                    failed: None,
                    seal: e.seal,
                });
                let dm = state.dms.iter().any(|d| d.channel == e.channel);
                let seen =
                    viewing && selected.as_deref() == Some(e.channel.as_str()) && dm_view == dm;
                if e.author != me && !seen {
                    *s.eph_unseen.entry(e.channel.clone()).or_default() += 1;
                }
                let level = s.level(&e.channel);
                if dm && e.author != me {
                    dm_came = Some(level == "none");
                }
                let wanted = match level.as_str() {
                    "all" => true,
                    "mentions" => dm,
                    _ => false,
                };
                let Some(state) = &s.state else { return };
                if e.author != me && dm {
                    dm_came = Some(s.level(&e.channel) == "none");
                }
                if e.author != me && wanted {
                    let author = shown_name(state, &e.author);
                    let place = match state.channel(&e.channel) {
                        Some(c) => tp(
                            "core.notify.inChannel",
                            &[
                                ("channel", &cut(&c.name, 48)),
                                ("server", &cut(&state.server.name, 48)),
                            ],
                        ),
                        None => tp(
                            "core.notify.inDm",
                            &[("server", &cut(&state.server.name, 48))],
                        ),
                    };
                    // Never what it says: a notification outlives it.
                    notify = Some((
                        tp(
                            "core.notify.title",
                            &[("author", &author), ("where", &place)],
                        ),
                        t("core.notify.ephemeral"),
                        e.channel.clone(),
                        e.id.clone(),
                    ));
                }
                if trace {
                    println!(
                        "TRACE eph {} {} files={}",
                        state.name_of(&e.author),
                        e.content.replace('\n', " "),
                        e.meta.is_some()
                    );
                }
            }
            Frame::EphSent { id, to, relay } => {
                if let Some(e) = s.eph_mut(id).filter(|e| e.mine) {
                    e.to = Some(*to);
                    e.sending = *relay && e.failed.is_none();
                }
                if trace {
                    println!("TRACE eph-sent {to} relay={relay}");
                }
            }
            Frame::EphEnd { id, reason } => {
                if let Some(e) = s.eph_mut(id) {
                    let why = eph_reason(reason, e.mine);
                    if e.mine {
                        if e.sending {
                            e.sending = false;
                            e.failed = Some(why);
                        }
                    } else {
                        for f in e.files.iter_mut().filter(|f| f.data.is_none()) {
                            f.error.get_or_insert_with(|| why.clone());
                        }
                    }
                }
            }
            Frame::History { channel, .. }
                if s.paging
                    .as_ref()
                    .is_some_and(|(p, _)| p.contains(&format!(":{channel}:"))) =>
            {
                s.paging = None;
            }
            Frame::Messages { messages, gone, .. } => {
                // What was asked for is among them; a server that sends
                // more does not get to fill the window.
                for m in messages {
                    if s.previews.len() < MAX_PREVIEWS || s.previews.contains_key(&m.id) {
                        s.previews.insert(m.id.clone(), Some(m.clone()));
                    }
                }
                for id in gone {
                    if s.previews.len() < MAX_PREVIEWS || s.previews.contains_key(id) {
                        s.previews.insert(id.clone(), None);
                    }
                }
            }
            Frame::Deleted { id, .. } => {
                if trace {
                    println!("TRACE deleted {id}");
                }
                gone = Some(id.clone());
                if s.previews.contains_key(id) {
                    s.previews.insert(id.clone(), None);
                }
                s.reacted.deleted(id);
            }
            Frame::Notify { scope, level } => {
                match level {
                    Some(level) => {
                        s.prefs.insert(scope.clone(), level.clone());
                    }
                    None => {
                        s.prefs.remove(scope);
                    }
                }
                if trace {
                    println!("TRACE notify {}", level.as_deref().unwrap_or("default"));
                }
            }
            Frame::DmSettings { blocked, dm_open } => {
                s.blocked = blocked.clone();
                s.dm_open = *dm_open;
            }
            Frame::Dm { dm } => {
                // A conversation that was asked for opens.
                if s.acting.remove(&format!("dm:{}", dm.peer)).is_some() {
                    asked_dm = Some(dm.channel.clone());
                }
                if trace {
                    println!(
                        "TRACE dm {} archived={}",
                        state.name_of(&dm.peer),
                        dm.archived()
                    );
                }
            }
            Frame::Presence { presence } => {
                if s.presence.len() < 1000 || s.presence.contains_key(&presence.user) {
                    s.presence.insert(presence.user.clone(), presence.clone());
                }
            }
            Frame::Acted { id } => {
                if let Some(what) = s.acting.remove(id)
                    && what == Acting::Leave
                {
                    self.remove_server(&key, tx);
                    return;
                }
            }
            Frame::Invite { code } => {
                let code = cut(code, 200);
                if let Some((life, until)) = s.invite_asked.take() {
                    // At most a few lengths of life are offered, so this
                    // stays as small as that.
                    s.invites.insert(life, (code.clone(), until));
                }
                if let Some(Dialog::Invite(d)) = &mut self.dialog
                    && d.server == key
                {
                    d.set_code(Some(code));
                }
            }
            Frame::Edited {
                id,
                content,
                opened,
                ..
            } if trace => {
                let content = opened.as_ref().map_or(content, |o| &o.content);
                println!("TRACE edited {id} {}", content.replace('\n', " "));
            }
            // Signed by who gave it or took it back: the core passes on
            // no other.
            Frame::Reaction {
                channel,
                id,
                emoji,
                on,
                user,
                ..
            } => {
                s.reacted.live(id, user, emoji, *on);
                if trace {
                    println!("TRACE reaction {id} {emoji} {on} {}", state.name_of(user));
                }
                // Someone else's, to a message of ours (signed, or the core
                // would not have passed it on).
                if *user != me && !s.blocked.contains(user) {
                    let logged = state
                        .log(channel)
                        .and_then(|l| l.messages.iter().find(|x| x.id == *id))
                        .map(|x| (x.author == me && x.verified).then(|| inbox::words_of(state, x)));
                    reacted = Some(inbox::Reacted {
                        channel: channel.clone(),
                        id: id.clone(),
                        user: user.clone(),
                        emoji: emoji.clone(),
                        on: *on,
                        logged,
                    });
                }
            }
            // Who reacted to a message that was asked about, each signed.
            Frame::Reactions { id, items } => {
                if s.reacted.answer(id, items) && trace {
                    println!("TRACE reacted {id} {}", items.len());
                }
            }
            Frame::VoiceState { state: v } if trace => {
                println!(
                    "TRACE voicestate {} in={} screen={} viewers={} title={:?}",
                    state.name_of(&v.user),
                    v.channel.is_some(),
                    v.screen,
                    v.viewers.len(),
                    v.title.as_deref().map(|title| cut(title, 64))
                );
                println!(
                    "TRACE camerastate {} on={} viewers={}",
                    state.name_of(&v.user),
                    v.camera,
                    v.camera_viewers.len()
                );
            }
            Frame::Error {
                code,
                message,
                reference,
                ..
            } => {
                self.trace(|| format!("error {code} {message}"));
                // A camera that may not be watched: refused by whose it is,
                // and said below like any other refusal.
                if self.voice.server.as_deref() == Some(key.as_str())
                    && let Some(user) = reference.as_deref()
                {
                    self.watch_refused(user);
                }
                // The refusal of a fetch of who reacted names nothing. One
                // for a message that was deleted meanwhile is quiet, as on
                // the web (`reactJob.gone`).
                let quiet = reference.is_none()
                    && self
                        .server_mut(&key)
                        .is_some_and(|s| s.reacted.refused(code, Instant::now()));
                // The message to jump to is gone (or not there for this
                // person): back to the present, as the web client does.
                let refused_jump = reference.as_deref().and_then(|r| {
                    let s = self.server_mut(&key)?;
                    let (channel, id) = s.jumping.take_if(|(_, id)| id == r)?;
                    s.marked = None;
                    if s.previews.len() < MAX_PREVIEWS || s.previews.contains_key(&id) {
                        s.previews.insert(id, None);
                    }
                    (s.selected.as_deref() == Some(channel.as_str())).then_some(channel)
                });
                if let Some(channel) = refused_jump {
                    self.trace(|| format!("jump refused {channel}"));
                    self.jump_present(&key, &channel, tx);
                }
                // A link that was asked for and refused can be asked for again.
                if let Some(Dialog::Invite(d)) = &mut self.dialog
                    && d.server == key
                {
                    // Said in the dialog, where the link would have been, as
                    // the server said it.
                    if d.asked && !message.is_empty() {
                        d.error = Some(cut(message, 200));
                    }
                    d.asked = false;
                }
                // Too many requests, said of no request in particular: the
                // page asked for is not waited for the five seconds.
                if reference.is_none()
                    && code == "rate_limited"
                    && let Some(s) = self.server_mut(&key)
                {
                    s.paging = None;
                }
                // A poke the server refused: said as such.
                if let Some(r) = reference.as_deref()
                    && let Some(s) = self.server_mut(&key)
                    && let Some(at) = s.pokes_sent.iter().position(|(sent, _)| sent == r)
                    && let Some((_, to)) = s.pokes_sent.remove(at)
                {
                    let name = s
                        .state
                        .as_ref()
                        .map_or_else(String::new, |st| shown_name(st, &to));
                    let reason = if message.is_empty() { code } else { message };
                    let text = tp(
                        "people.poke.failed",
                        &[("name", &cut(&name, 32)), ("reason", &cut(reason, 200))],
                    );
                    self.say_on(Some(&key), &text, true);
                    return self.rebuild();
                }
                let known = reference.as_deref().is_some_and(|r| {
                    self.server(&key).is_some_and(|s| {
                        s.pending.iter().any(|p| p.id == r)
                            || s.ephemeral.iter().any(|e| e.mine && e.id == r)
                    })
                });
                if let Some(r) = reference.as_deref()
                    && let Some(s) = self.server_mut(&key)
                {
                    if let Some(p) = s.pending.iter_mut().find(|p| p.id == r) {
                        p.failed = Some(cut(&encrypted::refusal(code, message), 200));
                    }
                    if let Some(e) = s
                        .eph_mut(r)
                        .filter(|e| e.mine && e.to.is_none() || e.sending)
                    {
                        e.sending = false;
                        e.failed = Some(cut(&encrypted::refusal(code, message), 200));
                    }
                    s.acting.remove(r);
                }
                // A refused join is said until it is put away, by the
                // voice panel, not here.
                if !known
                    && !quiet
                    && reference.as_deref() != Some("voice_join")
                    && !matches!(code.as_str(), "kicked" | "banned")
                {
                    self.say_on(Some(&key), &encrypted::refusal(code, message), true);
                }
                // Only an error about a message of ours changes a row: any
                // other is said above, and the rows stay.
                if known {
                    self.rebuild();
                }
            }
            _ => {}
        }
        for request in reads {
            self.send(Cmd::Request {
                server: key.clone(),
                request,
            });
        }
        for (id, channel, words) in mine {
            self.inbox.note_mine(&key, &id, &channel, &words);
        }
        if let Some(entry) = listed {
            self.listed(entry);
        }
        if let Some(channel) = read_in {
            self.inbox.channel_read(&key, &channel);
        }
        if let Some(id) = gone {
            self.inbox.gone(&key, &id);
        }
        if let Some(r) = reacted {
            let seen = viewing
                && selected.as_deref() == Some(r.channel.as_str())
                && self.in_view(&key, &r.channel);
            self.reacted(&key, r, seen);
        }
        if let Some(channel) = asked_dm
            && active
        {
            self.open_channel(channel, tx);
        }
        // Said on the server it was sent from, and as what was done.
        if let Some(text) = said {
            self.say_on(Some(&key), &text, false);
        }
        if let Some((name, line, poke_id)) = poked {
            self.trace(|| format!("poke from {name} {line}"));
            // Shown each; heard and notified of at most every other second,
            // however many a server passes on.
            let now = Instant::now();
            if self
                .poke_rang
                .is_none_or(|at| now.duration_since(at) >= POKE_RING_EVERY)
            {
                self.poke_rang = Some(now);
                self.cue(Cue::Poke);
                self.attend(Trigger::Poke, false);
                if self.prefs.notifications && !self.window_active {
                    let server = self.server(&key).map(|s| s.name()).unwrap_or_default();
                    let tag = self.next_note;
                    self.next_note = self.next_note.wrapping_add(1);
                    if self.notes.len() >= 32 {
                        self.notes.pop_front();
                    }
                    self.notes.push_back((tag, key.clone(), String::new()));
                    crate::desktop::notify(
                        &tp("people.poke.title", &[("name", &name), ("server", &server)]),
                        &if line.is_empty() {
                            t("people.poke.noText")
                        } else {
                            line
                        },
                        tag,
                        &poke_id,
                    );
                }
            }
        }
        if let Some(muted) = dm_came {
            self.attend(Trigger::Dm, muted);
        }
        if let Some((title, body, channel, replaces)) = notify
            && self.prefs.notifications
        {
            let body = if self.prefs.notify_preview {
                body
            } else {
                t("core.notify.newMessage")
            };
            // As the web client's `notify`: none while the window is in
            // front, whatever channel is open; the bell lists it.
            if !self.window_active {
                let tag = self.next_note;
                self.next_note = self.next_note.wrapping_add(1);
                if self.notes.len() >= 32 {
                    self.notes.pop_front();
                }
                self.notes.push_back((tag, key.clone(), channel.clone()));
                crate::desktop::notify(&title, &body, tag, &replaces);
            }
        }
        if changed.all
            && let Some(state) = self.server(&key).and_then(|s| s.state.as_ref())
        {
            self.trace(|| {
                format!(
                    "ready members={} channels={}",
                    state.members.len(),
                    state.channels.len()
                )
            });
        }
        if active {
            if changed.all {
                self.after_ready(tx);
            } else if (changed.messages
                || changed.members
                || matches!(
                    frame,
                    Frame::Messages { .. }
                        | Frame::Reactions { .. }
                        | Frame::Eph { .. }
                        | Frame::EphSent { .. }
                        | Frame::EphEnd { .. }
                ))
                && touches(&frame, selected.as_deref())
            {
                // A message at the end of the channel is the one thing
                // that happens all the time in a busy one.
                if matches!(frame, Frame::Message { .. }) && !changed.members {
                    self.rebuild_appended();
                } else {
                    self.rebuild();
                }
            }
        }
        if changed.voice {
            self.voice_changed(&key, &frame);
        }
        // One answer came: the next message on screen is asked about.
        if active && matches!(frame, Frame::Reactions { .. }) {
            self.watch_reactions();
        }
    }

    /// Someone came, went or started sharing in voice.
    fn voice_changed(&mut self, key: &str, frame: &Frame) {
        if self.voice.server.as_deref() != Some(key) {
            return;
        }
        if let Frame::VoiceState { state: v } = frame
            && v.user != self.me_on(key)
        {
            let mine = self.voice.channel.clone();
            let screen = format!("screen:{}", v.user);
            if mine.is_some() && v.channel == mine {
                // Came, or changed what they do: a share that starts.
                if v.screen && self.heard.insert(screen.clone()) {
                    self.cue(Cue::Stream);
                    self.attend(Trigger::Stream, false);
                }
                if self.heard.insert(v.user.clone()) {
                    self.cue(Cue::Join);
                    self.attend(Trigger::Join, false);
                }
            } else if self.heard.remove(&v.user) {
                self.cue(Cue::Leave);
                self.attend(Trigger::Leave, false);
            }
            if !v.screen {
                self.heard.remove(&screen);
            }
        }
        self.drop_gone_watches();
    }

    /// The window asks to be looked at, if this event is one chosen for
    /// it and the window is not in front; until it is in front again.
    fn attend(&self, trigger: Trigger, muted: bool) {
        if crate::attention::should_blink(trigger, &self.prefs.attention, self.window_active, muted)
        {
            self.asking.set(true);
            crate::attention::flash(&self.app, true);
            self.trace(|| format!("attention {}", trigger.name()));
        }
    }

    /// A tone, where tones are on. Asking to be looked at is done where
    /// someone else comes, goes or shares (`attend`), as the web client's
    /// `onPeer`: not for one's own call.
    fn cue(&self, cue: Cue) {
        if self.prefs.sounds {
            let tone = match cue {
                Cue::Join => schatter_audio::Tone::Join,
                Cue::Leave => schatter_audio::Tone::Leave,
                Cue::Stream => schatter_audio::Tone::Stream,
                Cue::Poke => schatter_audio::Tone::Poke,
                Cue::Mute => schatter_audio::Tone::Mute,
                Cue::Unmute => schatter_audio::Tone::Unmute,
                Cue::Deafen => schatter_audio::Tone::Deafen,
                Cue::Undeafen => schatter_audio::Tone::Undeafen,
            };
            self.send(Cmd::Cue {
                tone,
                volume: self.prefs.cue_volume,
            });
        }
    }

    /// What a share shows, if it is there to be shown: the window chosen in
    /// this run, or what the settings keep.
    fn share_target(&self) -> Option<String> {
        let there: Vec<String> = schatter_video::capture::targets()
            .iter()
            .map(|t| t.key())
            .collect();
        share_target_of(
            self.share_window.as_deref(),
            &self.prefs.share_target,
            &there,
        )
    }

    /// Starts or stops sharing, as the Share button and Ctrl+S do. What was
    /// chosen and is not there any more is not shared, nor anything in its
    /// place: the person is asked to choose again.
    fn toggle_share(&mut self) {
        if self.voice.channel.is_none() {
            return;
        }
        if !self.voice.sharing {
            // Before anything is asked of the desktop: the server would
            // refuse it.
            let guest = self.voice_server_state().is_some_and(State::is_guest);
            if guest {
                self.say_notice(t("native.guests.refused"));
                return;
            }
            let Some(target) = self.share_target() else {
                self.trace(|| "share target gone".into());
                self.say_notice(t("native.share.gone"));
                return;
            };
            let mut options = self.share_options();
            options.target = target;
            self.share_asks = false;
            self.want_share = true;
            self.send(Cmd::ShareOptions(options));
        } else {
            self.want_share = false;
        }
        self.send(Cmd::Share(self.want_share));
    }

    /// How a share is made, as the settings say.
    fn share_options(&self) -> crate::net::ShareOptions {
        let p = &self.prefs;
        let motion = p.screen_hint == "motion";
        let max = match p.screen_res.as_str() {
            "720" => (1280, 720),
            "1440" => (2560, 1440),
            "source" => (4096, 2160),
            _ => (1920, 1080),
        };
        crate::net::ShareOptions {
            target: self
                .share_window
                .clone()
                .unwrap_or_else(|| p.share_target.clone()),
            pointer: p.share_pointer,
            fps: if motion {
                p.screen_game_fps
            } else {
                p.screen_fps
            },
            max,
            mbit: p.screen_mbit,
            motion,
            sound: p.share_sound,
            programs: p.share_programs.clone(),
            gpu: p.screen_gpu,
        }
    }

    /// Takes which programs play sound now, for the share menu, and says
    /// whether that changed. Nothing is waited for: what is known is
    /// taken, and asked again beside the window when it is old.
    pub(crate) fn hear_programs(&mut self) -> bool {
        #[cfg(target_os = "linux")]
        let playing = schatter_share::playing()
            .map(|list| list.into_iter().map(|p| (p.name, p.title)).collect());
        #[cfg(not(target_os = "linux"))]
        let playing = None;
        let changed = self.share_playing != playing;
        self.share_playing = playing;
        changed
    }

    /// Picks a program for the sound of a share, or lets it go. A share
    /// that runs follows.
    pub(crate) fn pick_program(&mut self, name: &str, on: bool) {
        let mut pick = self.prefs.share_programs.take().unwrap_or_default();
        pick.retain(|n| n != name);
        if on {
            pick.push(name.to_owned());
        }
        self.prefs.share_programs = Some(pick);
        self.save_prefs();
        self.trace(|| format!("share hears {:?}", self.prefs.share_programs));
    }

    /// Lets go of the card and the person's menu that belong to a server.
    fn close_person_of(&mut self, server: &str) {
        if self.card.as_ref().is_some_and(|c| c.server == server) {
            self.card = None;
        }
        if self
            .menu
            .as_ref()
            .is_some_and(|m| matches!(&m.kind, MenuKind::Member { server: k, .. } if k == server))
        {
            self.menu = None;
        }
    }

    fn remove_server(&mut self, key: &str, tx: &mut Tx) {
        self.send(Cmd::Remove {
            server: key.to_owned(),
        });
        self.servers.retain(|s| s.key != key);
        self.close_person_of(key);
        self.inbox.forget_server(key);
        // The version noticed for it is not kept for a server that is gone.
        if self.prefs.noticed.remove(key).is_some() {
            self.save_prefs();
        }
        if self.last_dm.as_ref().is_some_and(|(k, _)| k == key) {
            self.last_dm = None;
        }
        if self.active.as_deref() == Some(key) {
            self.active = self.servers.first().map(|s| s.key.clone());
            self.after_ready(tx);
        }
        self.dialog = None;
    }

    /// Once a second: messages that were not confirmed in time, notices
    /// that were read, marks that faded.
    fn second(&mut self, _tx: &mut Tx) -> bool {
        self.save_inbox();
        self.enc_second();
        let mut changed = false;
        self.tell_read();
        if self.hand_back_in > 0 {
            self.hand_back_in -= 1;
            if self.hand_back_in == 0 {
                hand_back();
            }
        }
        self.trace(|| {
            let log = self
                .rows_for
                .as_ref()
                .and_then(|(key, channel)| self.server(key)?.state.as_ref()?.log(channel));
            format!(
                "drawn {} rows={} kept={} older={}",
                COUNTS.line(),
                self.rows.len(),
                log.map_or(0, |l| l.messages.len()),
                log.is_some_and(|l| l.more_before),
            )
        });
        // Programs come and go while the share menu is open.
        if self.prefs.share_sound
            && matches!(&self.menu, Some(m) if matches!(m.kind, MenuKind::Share))
        {
            changed |= self.hear_programs();
        }
        // The same on the Screen page of the settings.
        if matches!(&self.dialog, Some(Dialog::Settings(d)) if d.tab == settings::Tab::Screen) {
            changed |= self.hear_programs();
        }
        let now = Instant::now();
        let looking = self.rows_for.clone();
        for s in &mut self.servers {
            // What has had its time goes; where some are shown, their time
            // left is counted down.
            let before = s.ephemeral.len();
            s.ephemeral.retain(|e| e.until > now);
            let gone = s.ephemeral.len() != before;
            let ephemeral = &s.ephemeral;
            s.eph_unseen
                .retain(|c, _| ephemeral.iter().any(|e| e.channel == *c && !e.mine));
            if gone
                || looking.as_ref().is_some_and(|(k, c)| {
                    *k == s.key && s.ephemeral.iter().any(|e| e.channel == *c)
                })
            {
                changed = true;
            }
            for p in &mut s.pending {
                // Into an encrypted channel the core sends until it says that
                // it will not: called failed here, it could go out after all.
                let waits = schatter_proto::is_enc_channel(&p.channel);
                // (That it waits is said after as long, in its row.)
                let since = p.at.elapsed();
                changed |=
                    waits && since > SEND_WITHIN && since < SEND_WITHIN + Duration::from_secs(3);
                if !waits && p.failed.is_none() && p.at.elapsed() > SEND_WITHIN {
                    p.failed = Some(t("core.msg.sendingFailed"));
                    changed = true;
                }
            }
            if s.marked
                .as_ref()
                .is_some_and(|(_, until)| *until < Instant::now())
            {
                s.marked = None;
                changed = true;
            }
        }
        // Those whose time ran out, let go of for room, or gone with
        // their server.
        self.forget_gone_eph();
        if changed {
            self.rebuild();
        }
        self.watch_reactions();
        if self.notice.as_ref().is_some_and(Notice::over) {
            self.notice = None;
            changed = true;
        }
        for s in &mut self.servers {
            if s.notice.as_ref().is_some_and(Notice::over) {
                s.notice = None;
                changed = true;
            }
        }
        // The presence of whoever's connection is shown in their menu,
        // every four seconds.
        if let Some(Menu {
            kind: MenuKind::Member { server, user, .. },
            ..
        }) = &self.menu
            && self.card_details
            && time::now_ms() / 1000 % 4 == 0
            && self
                .server(server)
                .is_some_and(|s| s.may_ask_presence(user))
        {
            self.send(Cmd::Request {
                server: server.clone(),
                request: Request::PresenceGet { user: user.clone() },
            });
        }
        changed | self.cases_second()
    }

    // ------------------------------------------------------- pictures

    /// While what this gives is held, the pictures asked for count as
    /// drawn longer ago than those asked for before: the rows are made
    /// newest first.
    pub(crate) fn newest_first(&self) -> NewestFirst<'_> {
        let mut pictures = self.pictures.borrow_mut();
        pictures.pass = Some(pictures.used.len());
        drop(pictures);
        NewestFirst(&self.pictures)
    }

    /// The picture `wanted`, asked for if it was not.
    /// When there is no room for it (pictures drawn just now fill it),
    /// it is not asked for, and is asked for at a later drawing.
    pub fn picture(&self, wanted: Wanted) -> Option<Pixels> {
        let (pixels, fetch) = self.pictures.borrow_mut().want(&wanted);
        if fetch {
            match &wanted {
                Wanted::Eph {
                    server,
                    id,
                    author,
                    file,
                    ..
                } => match self.eph_data(server, id, author, *file) {
                    Some(data) => self.send(Cmd::Decode { wanted, data }),
                    // Not (or no longer) here: none to be had.
                    None => self.pictures.borrow_mut().arrived(&wanted, None),
                },
                _ => self.send(Cmd::Fetch(wanted)),
            }
        }
        pixels
    }

    /// The bytes of file `file` of the ephemeral message `id` by `author`,
    /// where they have all come.
    pub fn eph_data(
        &self,
        server: &str,
        id: &str,
        author: &str,
        file: usize,
    ) -> Option<Arc<Vec<u8>>> {
        self.server(server)?
            .ephemeral
            .iter()
            .find(|e| e.id == id && e.author == author)?
            .files
            .get(file)?
            .data
            .clone()
    }

    /// The size a picture has in its file, if it is here.
    pub fn picture_source(&self, wanted: &Wanted) -> Option<(u32, u32)> {
        match self.pictures.borrow().known.get(wanted) {
            Some(Pic::Ready(p)) => Some(p.source),
            _ => None,
        }
    }

    /// What of ephemeral messages plays, or was asked to, and is gone with
    /// its message, by its key ([`chat::eph_key`]).
    fn gone_eph_plays(&self) -> Vec<String> {
        let mut keys: Vec<String> = self
            .more
            .played
            .keys()
            .cloned()
            .chain(self.players.iter().filter_map(|p| p.look().map(|l| l.id)))
            .filter(|k| k.starts_with(chat::EPH_KEY))
            .collect();
        keys.sort();
        keys.dedup();
        if !keys.is_empty() {
            let here: std::collections::HashSet<String> = self
                .servers
                .iter()
                .flat_map(|s| s.ephemeral.iter().map(move |e| (s, e)))
                .flat_map(|(s, e)| {
                    (0..e.files.len()).map(move |i| chat::eph_key(&s.key, &e.author, &e.id, i))
                })
                .collect();
            keys.retain(|k| !here.contains(k));
        }
        keys
    }

    /// Lets go of the pictures of ephemeral messages that are gone, ends
    /// what plays of them, and closes the viewer or the film on one:
    /// nothing of them outlasts them.
    pub(super) fn forget_gone_eph(&mut self) {
        for key in self.gone_eph_plays() {
            if matches!(&self.dialog, Some(Dialog::Film(v)) if v.id == key) {
                self.dialog = None;
            }
            // What plays goes from the map once its player has ended.
            if !matches!(self.more.played.get(&key), Some(chat::Played::Now(_))) {
                self.more.played.remove(&key);
            }
            self.send(Cmd::StopFile(key));
        }
        let here = |servers: &[Server], w: &Wanted| match w {
            Wanted::Eph {
                server, id, author, ..
            } => servers.iter().any(|s| {
                s.key == *server
                    && s.ephemeral
                        .iter()
                        .any(|e| e.id == *id && e.author == *author)
            }),
            _ => true,
        };
        let servers = &self.servers;
        let pictures = self.pictures.get_mut();
        let viewing = matches!(&self.dialog, Some(Dialog::Picture(v)) if v.ephemeral());
        if !viewing
            && !pictures
                .known
                .keys()
                .any(|w| matches!(w, Wanted::Eph { .. }))
        {
            return;
        }
        pictures.known.retain(|w, _| here(servers, w));
        pictures.used.retain(|w| here(servers, w));
        if let Some(Dialog::Picture(v)) = &self.dialog
            && v.pictures.iter().any(|p| !here(servers, &p.whole))
        {
            self.dialog = None;
        }
    }

    /// Whether `wanted` was asked for and did not come.
    pub fn picture_failed(&self, wanted: &Wanted) -> bool {
        matches!(
            self.pictures.borrow().known.get(wanted),
            Some(Pic::Missing(_))
        )
    }

    /// Whether someone is a program and not a person, as an admin of the
    /// server said.
    pub fn is_bot(&self, server: &str, user: &str) -> bool {
        self.server(server)
            .and_then(|s| s.state.as_ref())
            .is_some_and(|st| st.is_bot(user))
    }

    /// The picture of a member of a server, if they have one.
    pub fn face(&self, server: &str, user: &str) -> Option<Pixels> {
        let hash = self
            .server(server)?
            .state
            .as_ref()?
            .members
            .get(user)?
            .avatar
            .clone()?;
        self.picture(Wanted::Avatar {
            server: server.to_owned(),
            hash,
        })
    }

    // ---------------------------------------------------------- voice

    fn toggle_voice(&mut self, target: Option<(Key, String)>) {
        let target = target.or_else(|| {
            let s = self.active_server()?;
            let state = s.state.as_ref()?;
            state
                .channels_of(ChannelKind::Voice)
                .next()
                .map(|c| (s.key.clone(), c.id.clone()))
        });
        let current = self.voice.server.clone().zip(self.voice.channel.clone());
        match (current, target) {
            (Some(current), Some(wanted)) if current != wanted => {
                self.join_voice(wanted.0, wanted.1);
            }
            (Some(_), _) => self.send(Cmd::LeaveVoice),
            (None, Some(wanted)) => self.join_voice(wanted.0, wanted.1),
            (None, None) => {}
        }
    }

    fn join_voice(&mut self, server: Key, channel: String) {
        self.trace(|| format!("join {channel}"));
        // A new try: what went wrong before is no longer news.
        self.voice_failure = None;
        if self.voice.channel.is_none() && self.prefs.join_muted && !self.muted {
            self.muted = true;
            self.send(Cmd::SetMuted(true));
        }
        self.send(Cmd::JoinVoice { server, channel });
    }

    /// Goes to the voice channel after the one this client is in.
    fn next_voice(&mut self) {
        let Some(s) = self.active_server() else {
            return;
        };
        let Some(state) = &s.state else { return };
        let ids: Vec<String> = state
            .channels_of(ChannelKind::Voice)
            .map(|c| c.id.clone())
            .collect();
        let here = (self.voice.server.as_deref() == Some(s.key.as_str()))
            .then(|| self.voice.channel.clone())
            .flatten();
        let at = ids.iter().position(|id| Some(id) == here.as_ref());
        let next = ids
            .get(at.map_or(0, |at| (at + 1) % ids.len().max(1)))
            .cloned();
        let key = s.key.clone();
        if let Some(next) = next
            && Some(&next) != here.as_ref()
        {
            self.join_voice(key, next);
        }
    }

    /// The watched screens over the whole screen, `user`'s alone or all
    /// of them, or back into the window.
    pub(crate) fn fill_screen(&mut self, user: Option<String>, on: bool, tx: &mut Tx) {
        self.stage_full = on && !(self.watched_here().is_empty() && self.cameras.is_empty());
        // One screen alone belongs to the full screen: in the window the
        // tiles stand beside each other, as on the web.
        self.stage_focus = if self.stage_full { user } else { None };
        self.trace(|| format!("stage full {}", self.stage_full));
        tx.set_full_screen(self.stage_full);
    }

    /// Stops watching every screen.
    fn unwatch(&mut self) {
        for user in std::mem::take(&mut self.watching) {
            self.send(Cmd::Watch { user, on: false });
        }
        for user in std::mem::take(&mut self.cameras) {
            self.send_camera(CameraCmd::Watch { user, on: false });
        }
        self.drop_sizes();
        self.stage_focus = None;
        self.stage_narrow.clear();
    }

    fn unwatch_one(&mut self, user: &str) {
        if let Some(at) = self.watching.iter().position(|w| w == user) {
            let user = self.watching.remove(at);
            self.stage_narrow.remove(&user);
            self.send(Cmd::Watch { user, on: false });
            self.drop_sizes();
        }
        if self.stage_focus.as_deref() == Some(user) {
            self.stage_focus = None;
        }
    }

    /// Watches `user`'s screen beside the others, or stops; without a
    /// user: the next screen shared in the channel that is not watched
    /// yet, or, when there is none (or no more room), stops watching all.
    fn toggle_watch(&mut self, user: Option<String>) {
        let Some(channel) = self.voice.channel.clone() else {
            return;
        };
        let Some(state) = self.voice_server_state() else {
            return;
        };
        let me = state.me.id.clone();
        let next = state
            .voices_in(&channel)
            .find(|v| v.screen && v.user != me && !self.watching.contains(&v.user))
            .map(|v| v.user.clone())
            .filter(|_| self.watching.len() + self.cameras.len() < MAX_WATCHED);
        let user = match user {
            Some(user) => user,
            None => match next {
                Some(user) => user,
                None => {
                    self.unwatch();
                    return;
                }
            },
        };
        if self.watching.contains(&user) {
            self.unwatch_one(&user);
        } else if self.room_to_watch() {
            self.send(Cmd::Watch {
                user: user.clone(),
                on: true,
            });
            self.watching.push(user);
        }
    }

    fn set_gate(&mut self, gate: schatter_gate::Settings) {
        let gate = schatter_gate::Settings::unpack(gate.pack());
        if gate != self.gate {
            self.gate = gate;
            self.send(Cmd::SetGate(gate));
        }
    }

    fn toggle_mute(&mut self) {
        let now = mute_pressed((self.muted, self.deafened, self.muted_before_deafen));
        self.set_ears(now);
    }

    fn toggle_deafen(&mut self) {
        let now = deafen_pressed((self.muted, self.deafened, self.muted_before_deafen));
        self.set_ears(now);
    }

    /// Takes how one is in voice now, tells the call what changed, and
    /// plays the tone for it while in a call.
    fn set_ears(&mut self, ((muted, deafened, before), cue): (Ears, Cue)) {
        self.muted_before_deafen = before;
        if deafened != self.deafened {
            self.deafened = deafened;
            self.send(Cmd::SetDeafened(deafened));
        }
        if muted != self.muted {
            self.muted = muted;
            self.send(Cmd::SetMuted(muted));
        }
        // Heard also outside a call, as the web client's.
        self.cue(cue);
    }

    /// The push-to-talk key went down or up.
    fn talk(&mut self, held: bool) {
        if self.prefs.push_to_talk && self.talk_held != held {
            self.talk_held = held;
            self.trace(|| format!("talk {held}"));
            self.send(Cmd::PushToTalk { on: true, held });
        }
    }

    /// Listens for the key to talk while another program is in front, for
    /// as long as all of it holds: push to talk, switched on for that, in
    /// a call, and, where the key is looked at, the window not in front.
    /// Anything else ends it, which lets go of the key.
    fn tend_elsewhere(&mut self) {
        if self.prefs.push_to_talk && !self.elsewhere_asked {
            // The desktop may take its time to say.
            self.elsewhere_asked = true;
            let app = self.app.clone();
            let _ = std::thread::Builder::new()
                .name("talk-way".into())
                .spawn(move || {
                    let way = crate::elsewhere::way();
                    app.update(move |s: &mut Client, _| {
                        s.trace(|| format!("elsewhere way {way:?}"));
                        s.elsewhere_way = Some(way);
                    });
                });
        }
        if self.elsewhere_way == Some(Way::Look)
            && self.prefs.push_to_talk
            && self.prefs.ptt_elsewhere
            && self.elsewhere_known.0 != self.prefs.ptt_key
        {
            let (key, app) = (self.prefs.ptt_key.clone(), self.app.clone());
            self.elsewhere_known = (key.clone(), true);
            let _ = std::thread::Builder::new()
                .name("talk-way".into())
                .spawn(move || {
                    let known = crate::elsewhere::known(&key);
                    app.update(move |s: &mut Client, _| {
                        if s.elsewhere_known.0 == key {
                            s.elsewhere_known.1 = known;
                        }
                    });
                });
        }
        let wanted = self.elsewhere_way.filter(|way| {
            self.prefs.push_to_talk
                && self.prefs.ptt_elsewhere
                && self.voice.channel.is_some()
                && match way {
                    Way::Look => !self.window_active,
                    // The desktop keeps the key from this window too, and
                    // says what it does whichever is in front.
                    Way::Portal => true,
                    Way::Nowhere => false,
                }
        });
        let key = &self.prefs.ptt_key;
        match (wanted, &self.elsewhere) {
            (None, None) => return,
            (Some(way), Some(watch)) if watch.is_for(way, key) => return,
            _ => {}
        }
        // The one before is over before the next begins.
        self.elsewhere = None;
        self.elsewhere_stands = None;
        self.elsewhere_no += 1;
        self.trace(|| format!("elsewhere {wanted:?}"));
        if let Some(way) = wanted {
            let (net, app, no) = (self.net.clone(), self.app.clone(), self.elsewhere_no);
            self.elsewhere = Some(Watch::start(way, key, move |told| match told {
                // Not by way of the window, which may be busy or not drawn:
                // the microphone is the network thread's.
                Told::Held(held) => {
                    let _ = net.send(Cmd::TalkElsewhere(held));
                }
                Told::Stands(standing) => app.update(move |s: &mut Client, _| {
                    if s.elsewhere_no == no {
                        s.trace(|| format!("elsewhere {standing:?}"));
                        s.elsewhere_stands = Some(standing);
                    }
                }),
            }));
        }
    }

    fn next_server(&mut self, tx: &mut Tx) {
        let keys: Vec<Key> = self.servers.iter().map(|s| s.key.clone()).collect();
        let at = keys.iter().position(|k| Some(k) == self.active.as_ref());
        if let Some(next) = keys.get(at.map_or(0, |at| (at + 1) % keys.len().max(1))) {
            self.go_to(next.clone(), tx);
        }
    }

    pub fn open(&mut self, dialog: Dialog, tx: &mut Tx) {
        self.trace(|| format!("dialog {}", dialog.name()));
        self.copied = None;
        self.dialog_opened = self.dialog_opened.wrapping_add(1);
        // Where the keys go back to when it closes: what had them, or,
        // from a menu's entry, what opened the menu. A dialog opened from
        // another keeps the first one's.
        self.dialog_under = None;
        if self.dialog.is_none() {
            self.dialog_opener = if self.menu.is_some() {
                self.menu_opener.clone()
            } else {
                tx.focused().map(str::to_owned)
            };
        }
        // The confirmation's button has the keys, ringed however it was
        // opened, as the web's script focus is: else nothing seems to.
        if matches!(dialog, Dialog::Confirm(_)) {
            tx.focus_when_shown("dlg-confirm-go", true);
        }
        self.cases_closing();
        self.end_mic_test();
        self.menu = None;
        // A dialog takes its place: the soundboard and the large look at
        // one's own share make way (`Soundboard.svelte`).
        self.board_open = false;
        self.own_large = false;
        // Nothing of a person stays open over a dialog.
        self.card = None;
        self.own.card_error = None;
        self.dialog = Some(dialog);
    }

    /// The test of the microphone ends with the settings; a call goes on.
    pub(super) fn end_mic_test(&mut self) {
        if self.mic_testing {
            self.mic_testing = false;
            self.send(Cmd::MicTest(false));
        }
        if self.monitoring {
            self.monitoring = false;
            self.send(Cmd::Monitor(false));
        }
    }

    /// Opens `dialog` over the one that is open, which comes back when it
    /// closes, either way (the web's modal inside a modal: the file
    /// browser's question whether to delete).
    pub fn open_over(&mut self, dialog: Dialog, tx: &mut Tx) {
        let under = self.dialog.take();
        let opener = self.dialog_opener.take();
        // The one under comes back where it was left.
        let opened = self.dialog_opened;
        let below = self.dialog_under.take().map(Box::new);
        self.open(dialog, tx);
        self.dialog_opened = opened;
        self.dialog_under = under.map(|d| Under {
            dialog: Box::new(d),
            opener,
            below,
        });
    }

    /// The dialog under the one closing, back, if there is one: true then.
    fn back_to_under(&mut self) -> bool {
        let Some(Under {
            dialog,
            opener,
            below,
        }) = self.dialog_under.take()
        else {
            return false;
        };
        self.dialog_under = below.map(|b| *b);
        let mut under = *dialog;
        // Its file menu, which opened what closed, is shut.
        if let Dialog::Files(d) = &mut under {
            d.menu = None;
        }
        self.dialog = Some(under);
        self.dialog_opener = opener;
        self.trace(|| "dialog back".to_owned());
        true
    }

    pub fn close(&mut self, tx: &mut Tx) {
        self.copied = None;
        if self.dialog_under.is_some() {
            self.dialog.take();
            self.back_to_under();
            return;
        }
        // An explanation open in it goes with it.
        self.term_hover = None;
        self.end_mic_test();
        self.cases_closing();
        // The viewer gives the keys back to the picture it was opened from
        // (the web's `previous?.focus()`), with the ring only if the keys
        // were what was last used.
        // Any other dialog to what had the keys when it opened, the same
        // way; the line to write in does not take them meanwhile.
        let opener = self.dialog_opener.take();
        if let Some(Dialog::Picture(v)) = &self.dialog
            && let Some(opener) = &v.opener
        {
            tx.focus_when_shown(opener.clone(), tx.focus_visible());
            self.focused = true;
        } else if let Some(opener) = opener.filter(|_| self.dialog.is_some()) {
            self.keys_back(opener, tx);
        } else {
            self.focused = false;
        }
        if self.dialog.take().is_some() {
            self.trace(|| "dialog closed".to_owned());
        }
    }

    fn act(
        &mut self,
        server: &str,
        action: schatter_core::wire::Action,
        what: Acting,
    ) -> Option<String> {
        let id = schatter_core::new_id().ok()?;
        if let Some(s) = self.server_mut(server) {
            // A server from before signed actions confirms nothing by an id
            // (the web client keeps none for it either).
            if s.has("act") {
                s.acting.insert(id.clone(), what);
            }
        }
        self.send(Cmd::Act {
            server: server.to_owned(),
            id: id.clone(),
            action,
        });
        Some(id)
    }
}

/// The tray's words in the language in use. How one is in voice says also
/// what the others see: with the window in the tray, nothing else does.
fn tray_words(camera: bool, screen: bool) -> crate::desktop::Words {
    let seen = match (camera, screen) {
        (true, true) => Some("core.desktop.both"),
        (true, false) => Some("core.desktop.camera"),
        (false, true) => Some("core.desktop.screen"),
        (false, false) => None,
    };
    let state = |key: &str| match seen {
        Some(seen) => format!("{}, {}", t(key), t(seen)),
        None => t(key),
    };
    crate::desktop::Words {
        show: t("core.desktop.show"),
        mute: t("core.desktop.mute"),
        deafen: t("core.desktop.deafen"),
        leave: t("core.desktop.leave"),
        quit: t("core.desktop.quit"),
        off: t("core.desktop.off"),
        live: state("core.desktop.live"),
        muted: state("core.desktop.muted"),
        deaf: state("core.desktop.deaf"),
    }
}

/// The tones of voice (`voice.svelte.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    Join,
    Leave,
    Stream,
    Poke,
    Mute,
    Unmute,
    Deafen,
    Undeafen,
}

/// How one is in voice: muted, deafened, and whether one was muted before
/// one deafened.
type Ears = (bool, bool, bool);

/// The mute button or key, by the web client's rules: unmuting while
/// deafened undeafens, with that tone alone.
fn mute_pressed((muted, deafened, before): Ears) -> (Ears, Cue) {
    if deafened {
        ((false, false, before), Cue::Undeafen)
    } else if muted {
        ((false, false, before), Cue::Unmute)
    } else {
        ((true, false, before), Cue::Mute)
    }
}

/// The deafen button or key: who deafens is muted too, and who hears again
/// is muted only if they were before.
fn deafen_pressed((muted, deafened, before): Ears) -> (Ears, Cue) {
    if deafened {
        ((before, false, before), Cue::Undeafen)
    } else {
        ((true, true, muted), Cue::Deafen)
    }
}

/// Whether a message mentions `me`.
pub fn pings(m: &Message, me: &str) -> bool {
    if m.ping {
        return true;
    }
    let Some(meta) = m
        .meta
        .as_deref()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
    else {
        return false;
    };
    pings_in(false, &meta, me)
}

/// [`pings`], of a message whose `meta` was read already.
pub fn pings_in(ping: bool, meta: &serde_json::Value, me: &str) -> bool {
    ping || meta.get("all").and_then(|v| v.as_bool()) == Some(true)
        || meta.get("here").and_then(|v| v.as_bool()) == Some(true)
        || meta
            .get("at")
            .and_then(|v| v.as_array())
            .is_some_and(|at| at.iter().take(20).any(|v| v.as_str() == Some(me)))
}

/// An invite field: what a server prints at its first start is a claim,
/// what a member hands out is an invite (a code or a link with one).
pub fn split_code(code: &str) -> (Option<String>, Option<String>) {
    let code = code.trim();
    if let Some(claim) = code.strip_prefix("claim:") {
        return (None, Some(claim.to_owned()));
    }
    if let Some(at) = code.find("claim=") {
        let claim = code[at + 6..].split(['&', '#', ' ']).next().unwrap_or("");
        return (None, Some(claim.to_owned()));
    }
    let invite = match code.find("invite=") {
        Some(at) => code[at + 7..].split(['&', '#', ' ']).next().unwrap_or(""),
        None => code,
    };
    ((!invite.is_empty()).then(|| invite.to_owned()), None)
}

/// The characters of a message where a server does not say how many it
/// takes.
const CONTENT_LIMIT: usize = 4000;

/// How long a message may be written, from what a server says of itself
/// (`limitOf(info, 'content')` on the web): its word where it says one,
/// followed up to sixteen times what servers allow, so that no server
/// makes the line take text without end.
pub fn content_limit(told: usize) -> usize {
    match told {
        0 => CONTENT_LIMIT,
        told => told.min(16 * CONTENT_LIMIT),
    }
}

/// Between two tellings that the person is active.
const ACTIVE_EVERY: Duration = Duration::from_secs(30);

/// Whether the servers are owed word that the person does something:
/// they were never told, or not for [`ACTIVE_EVERY`].
fn active_due(told: Option<Instant>, now: Instant) -> bool {
    told.is_none_or(|at| now.saturating_duration_since(at) >= ACTIVE_EVERY)
}

/// Whether what the microphone does (its level and whether the gate
/// lets it through) is the person being there: the gate is open in a call
/// that is up, and the microphone is not muted (`App.svelte`).
fn speaking_is_activity(mic: Option<(f32, bool)>, connected: bool, muted: bool) -> bool {
    connected && !muted && matches!(mic, Some((_, true)))
}

/// How often the window was drawn, built anew and its rows were made, and
/// how long the last two took: said once a second with `--trace`, for
/// `measure.sh`, which tells from it what a quiet window and a busy
/// channel cost.
pub(crate) struct Counts {
    frames: AtomicU64,
    views: AtomicU64,
    view_us: AtomicU64,
    rebuilds: AtomicU64,
    /// Of those, the ones that made every row and not the newest alone.
    whole: AtomicU64,
    rebuild_us: AtomicU64,
}

pub(crate) static COUNTS: Counts = Counts {
    frames: AtomicU64::new(0),
    views: AtomicU64::new(0),
    view_us: AtomicU64::new(0),
    rebuilds: AtomicU64::new(0),
    whole: AtomicU64::new(0),
    rebuild_us: AtomicU64::new(0),
};

impl Counts {
    fn view(&self, took: Duration) {
        self.views.fetch_add(1, Ordering::Relaxed);
        self.view_us
            .fetch_add(took.as_micros() as u64, Ordering::Relaxed);
    }

    pub(crate) fn rebuild(&self, took: Duration, whole: bool) {
        self.rebuilds.fetch_add(1, Ordering::Relaxed);
        self.whole.fetch_add(u64::from(whole), Ordering::Relaxed);
        self.rebuild_us
            .fetch_add(took.as_micros() as u64, Ordering::Relaxed);
    }

    fn line(&self) -> String {
        format!(
            "frames={} views={} view_us={} rebuilds={} whole={} rebuild_us={}",
            self.frames.load(Ordering::Relaxed),
            self.views.load(Ordering::Relaxed),
            self.view_us.load(Ordering::Relaxed),
            self.rebuilds.load(Ordering::Relaxed),
            self.whole.load(Ordering::Relaxed),
            self.rebuild_us.load(Ordering::Relaxed),
        )
    }
}

/// In how long the window asks to be woken for its clock, which last struck
/// at `ticked`: `None` while the wake asked for (`due`) is still to come.
/// `clock` and `due` are on Rune's own clock (`Tx::clock`, in seconds),
/// from which it counts a wake: by any other clock, one that came could be
/// taken for one still to come, and would never be asked for again.
fn wake_in(clock: f64, due: f64, since_tick: Duration) -> Option<Duration> {
    // A thousandth of slack for the sum of two floats.
    (clock + 0.001 >= due).then(|| Duration::from_secs(1).saturating_sub(since_tick))
}

/// Hands the memory that was freed back to the system. A share holds a few
/// pictures of the screen at a time, megabytes each; glibc keeps what a
/// thread freed for that thread's next use, the thread ends with the
/// share, and the next share's thread fills another such heap: after two
/// shares the program held 90 MB more than before them, and with others in
/// the call more with every share (`measure.sh`). The start leaves 35 MB
/// of the kind, and a long channel that was left its rows. Asked a few
/// seconds after each of these, glibc gives the free pages back; it takes
/// a few milliseconds of the window's thread. Elsewhere the allocator does
/// that by itself, or there is no asking it.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn hand_back() {
    unsafe extern "C" {
        // Takes no pointer and touches nothing that is in use: it may be
        // called at any time, from any thread.
        safe fn malloc_trim(pad: usize) -> i32;
    }
    malloc_trim(0);
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn hand_back() {}

/// Above this a voice is drawn as speaking (the voice panel and the
/// members list). One's own is 1 or 0.
pub(crate) const SPEAKS: f32 = 0.02;

/// Who speaks, by the levels a call reports: all of them that is drawn.
fn speakers(levels: &HashMap<String, f32>) -> Vec<&str> {
    let mut who: Vec<&str> = levels
        .iter()
        .filter(|(_, level)| **level > SPEAKS)
        .map(|(user, _)| user.as_str())
        .collect();
    who.sort_unstable();
    who
}

/// Whether a frame is about the channel on screen.
fn touches(frame: &Frame, selected: Option<&str>) -> bool {
    let channel = match frame {
        Frame::Message { m } => &m.channel,
        Frame::Eph { e } => &e.channel,
        Frame::History { channel, .. }
        | Frame::Edited { channel, .. }
        | Frame::Deleted { channel, .. }
        | Frame::FileChanged { channel, .. }
        | Frame::Reaction { channel, .. } => channel,
        // About several channels, or none in particular.
        _ => return true,
    };
    selected == Some(channel.as_str())
}

/// At most `max` characters of what a server sent, for showing: the
/// server's own limits are far below these, and a server that ignores them
/// does not get to fill the window.
/// The key of what a share shows: the window chosen in this run, else what
/// the settings keep, if it is among `there` (the keys of what can be shared
/// now). The whole screen and the desktop's own choice are always there; a
/// window kept from an earlier run is not (its id may name another window
/// now), nor is a monitor that was unplugged.
fn share_target_of(window: Option<&str>, saved: &str, there: &[String]) -> Option<String> {
    let key = match window {
        Some(window) => window,
        None if saved.starts_with("window:") => return None,
        None => saved,
    };
    if key.is_empty() || key == "screen" || key == "portal" || there.iter().any(|t| t == key) {
        Some(key.to_string())
    } else {
        None
    }
}

/// A member's name as the window shows it: a server's, so cut to an end
/// before anything is laid out of it.
pub fn shown_name(state: &State, id: &str) -> String {
    cut(&state.name_of(id), 64)
}

pub fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

/// `text` set apart from the sentence it is put into (first-strong isolate
/// … pop isolate), so that one written right to left moves nothing around
/// it, as in the web client. For what holds no isolate of its own
/// (`screen_title_ok`), which could end this one early.
pub fn isolated(text: &str) -> String {
    format!("\u{2068}{text}\u{2069}")
}

/// The first characters of an id a server gave, for `--trace`.
pub fn cut_id(id: &str) -> String {
    id.chars().take(8).collect()
}

/// The whole window, drawn from its state.
pub fn view(s: &Client, cx: &mut Cx<Client>) -> El {
    let began = Instant::now();
    let drawn = view_of(s, cx);
    COUNTS.view(began.elapsed());
    drawn
}

fn view_of(s: &Client, cx: &mut Cx<Client>) -> El {
    // The screens in this view say so as they are put in it, and so do
    // the pictures out of cases that move.
    s.stage.begin_view();
    s.cases.sheen.begin_view();
    s.window_full.set(cx.is_full_screen());
    let clear = !cx.system_reduced_transparency();
    // Clear glass: whether what is behind the window shows, and how.
    let blur = theme::backdrop_for(&s.prefs.theme, clear);
    let blur_ok = blur.is_active() && cx.window_backdrop_supported(blur);
    let blurred = cx.window_backdrop().is_active();
    // Through the surface as it is, where no blur is to come; while one
    // is still to come, not yet.
    let through =
        (blur.is_active() && s.surface_clear.get() && (blurred || !blur_ok)).then_some(blurred);
    s.follow_system(cx.system_dark(), clear, through, blur_ok);
    // Less motion where the system asks for it, or the settings do: then
    // nothing of Rune's travels, and nothing of this program's moves by
    // itself (metal, fire, a case rolling).
    if s.prefs.less_motion {
        cx.reduced_motion(true);
    }
    s.system_calm
        .set(cx.system_reduced_motion() || s.prefs.less_motion);
    cx.focus_ring(2.0, 2.0, s.th.accent);
    cx.zoom(crate::store::zoom_factor(s.prefs.zoom));
    let th = &s.th;
    let root = material::root(row().key("schatter").w_full().h_full(), th)
        .children(material::ground(th, 1.0))
        // A file dropped where nothing takes it: an identity's is offered
        // to keep; nothing else is done with one.
        .on_drop_files(|s: &mut Client, paths: &[std::path::PathBuf], tx| {
            let paths: Vec<_> = paths.iter().take(16).cloned().collect();
            let _ = s.keep_identities_back(paths, tx);
        })
        // Before a text field takes them: the window's keys work while
        // one is written in.
        .on_key_preview(|s: &mut Client, e: &KeyEvent, tx| s.key(e, tx))
        .on_key_up(|s: &mut Client, e: &KeyEvent, tx| s.key_up(e, tx))
        .on_any_press(|s: &mut Client, _button, p, _tx| {
            s.trace(|| format!("click {} {}", p.window_x, p.window_y));
            s.note_active();
            s.term_press_outside();
            s.last_press = (p.window_x, p.window_y);
            // Where the click takes the keys from the line to write in
            // and gives them to nothing, they go back to it (`poll`).
            s.focused = false;
        });
    let nobody = s.shutter.is_some() || s.my_name.trim().is_empty();
    if nobody {
        let password = matches!(s.dialog, Some(Dialog::IdentityUnlock(_)));
        return root
            .child(match &s.shutter {
                Some(shutter) => s.shutter_view(shutter),
                None => s.welcome_view(cx),
            })
            .children(password.then(|| s.dialog_view(cx)).flatten());
    }
    let show_members = s.prefs.members_open
        && !s.dm_view
        && s.active_server()
            .is_some_and(|s| s.state.is_some() && s.status == ConnStatus::Online);
    // Screens that fill the screen stand alone in the window.
    if let Some(stage) = s.stage_full.then(|| s.stage_view(cx)).flatten() {
        return root.child(stage);
    }
    // How wide the window is, before anything is drawn that depends on it.
    let width = cx.window_layout("schatter").map_or(f32::MAX, |r| r[2]);
    s.more.width.set(width);
    let main = s.main_view(cx);
    // As narrow as the web client folds its layout at: the members lie
    // over the window up to 1040 points, and the rail with the sidebar
    // too up to 760 (`App.svelte`).
    let narrow_nav = width <= chat::NARROW_NAV;
    let narrow_members = width <= chat::NARROW_MEMBERS;
    let layout = u8::from(narrow_members) + u8::from(narrow_nav);
    if s.more.layout.replace(layout) != layout {
        s.trace(|| {
            format!(
                "layout {}",
                ["wide", "narrow-members", "narrow-nav"][usize::from(layout)]
            )
        });
    }
    let can_members = !s.dm_view
        && s.active_server()
            .is_some_and(|s| s.state.is_some() && s.status == ConnStatus::Online);
    let mut root = root;
    if !narrow_nav {
        root = root.child(s.rail(cx)).child(s.sidebar(cx));
    }
    root = root.child(main);
    if show_members && !narrow_members {
        root = root.child(s.members(cx));
    }
    // A panel over the window, with a veil over the rest that closes it.
    let panel = match s.more.drawer {
        chat::Drawer::Nav if narrow_nav => Some(
            row()
                .key("drawer-nav")
                .pin(Some(0.0), Some(0.0), None, Some(0.0))
                .child(s.rail(cx))
                .child(s.sidebar(cx)),
        ),
        chat::Drawer::Members if narrow_members && can_members => Some(
            row()
                .key("drawer-members")
                .pin(None, Some(0.0), Some(0.0), Some(0.0))
                .child(s.members(cx)),
        ),
        _ => None,
    };
    if let Some(panel) = panel {
        root = root
            .child(
                rune::el()
                    .key("drawer-veil")
                    .role("button")
                    .label(t("sidebar.app.closePanel"))
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .fill(s.th.veil)
                    .cursor(rune::Cursor::Pointer)
                    .on_press(|s: &mut Client| s.set_drawer(chat::Drawer::None)),
            )
            .child(panel);
    }
    root.children(s.soundboard(cx))
        .children(s.card_view(cx))
        .children(s.menu_view(cx))
        // Pokes and the offer float under dialogs and the picture viewer.
        .children(s.top_floats(cx))
        .children(s.dialog_view(cx))
        .children(s.film_speeds_view())
        .children(s.own_large_view(cx))
        .children(s.term_view(cx))
}

impl Client {
    /// Whether liquid metal stands as it is (`crate::effects`): while the
    /// window is not the one in front, and where the system asks for less
    /// motion. The window then draws no frames of its own accord.
    pub fn effects_rest(&self) -> bool {
        !self.window_active || self.system_calm.get()
    }

    /// Whether liquid metal takes the one pose it has for those who want
    /// less motion.
    pub fn effects_calm(&self) -> bool {
        self.system_calm.get()
    }

    /// The system turned light or dark, or the desktop began or stopped
    /// showing what is behind the window: seen while drawing, which may
    /// change nothing, so the theme follows on the next turn.
    fn follow_system(&self, dark: bool, clear: bool, through: Option<bool>, blur_ok: bool) {
        let was = (
            self.system_dark.replace(dark),
            self.system_clear.replace(clear),
            self.window_through.replace(through),
            self.blur_ok.replace(blur_ok),
        );
        if was != (dark, clear, through, blur_ok) {
            // At once: the first picture of a light system would
            // otherwise fade in from the dark.
            self.app.update(|s: &mut Client, tx| {
                tx.instant();
                tx.set_window_backdrop(s.backdrop_wanted());
                s.restyle();
            });
        }
    }

    /// What the desktop is asked to do with what is behind the window:
    /// the theme's wish ([`theme::backdrop_for`]), where the desktop says
    /// it can.
    fn backdrop_wanted(&self) -> rune::WindowBackdrop {
        if self.blur_ok.get() {
            theme::backdrop_for(&self.prefs.theme, self.system_clear.get())
        } else {
            rune::WindowBackdrop::None
        }
    }

    /// A frame was drawn (`main.rs`, with `--trace` only): counted, and
    /// the first one with messages in it said, for `measure.sh`.
    pub fn frame_drawn(&self) {
        COUNTS.frames.fetch_add(1, Ordering::Relaxed);
        if !self.rows.is_empty() {
            static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !SAID.swap(true, Ordering::Relaxed) {
                println!("TRACE usable");
            }
        }
    }

    /// Rune says whether the window's surface lets through what is behind
    /// it (`crate::effects`, at every frame). The theme follows on the
    /// next turn.
    pub fn surface_is(&self, clear: bool) {
        if self.surface_clear.replace(clear) != clear {
            self.app.update(|s: &mut Client, tx| {
                tx.instant();
                s.restyle();
            });
        }
    }

    /// The channel or conversation in view.
    fn channel_shown(&self) -> Option<(Key, String)> {
        let server = self.active_server()?;
        Some((self.active.clone()?, server.selected.clone()?))
    }

    /// What follows from the state without being drawn: the title, the
    /// tray, who has the keys, the clock. Rune calls it at the start of a
    /// frame and after every handler; it says whether it changed what is
    /// drawn.
    pub fn poll(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        // Thumbnails are made for the density the window draws at (a
        // monitor of another scale, the zoom): where it grew, they are
        // made again, sharp.
        if fetch::set_density(tx.scale()) {
            self.pictures.get_mut().sharper();
            if !self.rows.is_empty() {
                self.rebuild();
                changed = true;
            }
        }
        // Nothing left to fill the screen with: back into the window.
        if self.stage_full && self.watched_here().is_empty() {
            self.fill_screen(None, false, tx);
            changed = true;
        }
        // A menu that opens takes the keys: Up and Down move in it, Return
        // presses, Tab goes on. Its first entry is ringed only where the
        // keyboard opened it. The line to write in does not take them
        // back while it is open.
        let menu_open = self.menu.is_some();
        if menu_open {
            self.menu_pressed_away = false;
        }
        if menu_open != self.menu_seen {
            self.copied = None;
        }
        let menu_at = self.menu.as_ref().and_then(|m| m.at);
        // A menu that took the place of another (a right click elsewhere
        // while one was open): what had the keys before is the first
        // one's opener, not this one's; the keys in the first one go
        // nowhere when it closes.
        if menu_open && self.menu_seen && menu_at != self.menu_at_seen {
            self.trace(|| "menu opened".into());
            if tx.focus_within("menu") || tx.focused() == Some("menu") {
                self.menu_opener = None;
            } else {
                self.menu_opener = tx.focused().map(str::to_owned);
            }
            tx.focus_when_shown("menu", tx.focus_visible());
        }
        self.menu_at_seen = menu_at;
        if menu_open && !self.menu_seen {
            self.menu_over = self.channel_shown();
            self.trace(|| "menu opened".into());
            self.menu_opener = tx.focused().map(str::to_owned);
            tx.focus_when_shown("menu", tx.focus_visible());
            self.focused = true;
        }
        // Closed again: the keys go back to what opened it, unless a
        // dialog opened from it has them; with nothing to go back to, the
        // line to write in may have them.
        if !menu_open && self.menu_seen {
            // A press elsewhere that closed it keeps the keys where it put
            // them, as a web menu's restore leaves focus that moved out.
            // Where the keys are now is no sign of that: when the menu goes,
            // Rune hands them on to whatever follows it (the members), and
            // Escape or an entry closes it with them there.
            let left = std::mem::take(&mut self.menu_pressed_away);
            if self.menu_over.take() != self.channel_shown() {
                self.menu_opener = None;
            }
            self.trace(|| {
                format!(
                    "menu closed keys={}",
                    match (&self.menu_opener, left) {
                        (_, true) => "stay",
                        (Some(_), false) if self.dialog.is_none() => "back",
                        _ => "line",
                    }
                )
            });
            match self.menu_opener.take() {
                Some(opener) if self.dialog.is_none() && !left => self.keys_back(opener, tx),
                _ => self.focused = false,
            }
        }
        self.menu_seen = menu_open;
        // A card that is kept has the keys as it opens, so that Tab goes
        // through what is on it (`cardBox.focus()` in `PersonCard.svelte`),
        // ringed only where the keyboard opened it.
        let kept = self
            .card
            .as_ref()
            .filter(|c| c.pinned)
            .map(|c| c.user.clone());
        if kept.is_some() && kept != self.card_focused && self.menu.is_none() {
            tx.focus_when_shown("person-card", tx.focus_visible());
            self.focused = true;
        }
        self.card_focused = kept;
        // The server passes on nothing of this person: the net thread
        // takes no microphone and stops a sound.
        let silenced = self.silenced().is_some();
        if silenced != self.told_silenced {
            self.told_silenced = silenced;
            self.send(Cmd::Silenced(silenced));
        }
        self.camera_look_follows();
        if self.own_large && !self.voice.sharing {
            self.own_large = false;
            changed = true;
        }
        changed |= self.stage_rest(tx);
        // Caps Lock is no key event: while it is the key to talk and the
        // window is in front, it is looked at every few milliseconds.
        if self.prefs.push_to_talk
            && self.prefs.ptt_key == crate::capslock::NAME
            && self.window_active
            && let Some(held) = crate::capslock::held()
        {
            self.talk(held);
            tx.wake_after(Duration::from_millis(25));
        }
        self.tend_elsewhere();
        // The title says how many mentions wait, as the web client's tab.
        let waiting = total(self.servers.iter().map(Server::mentions));
        if waiting != self.title_count {
            self.title_count = waiting;
            tx.set_title(if waiting > 0 {
                format!("({waiting}) Schatter")
            } else {
                "Schatter".to_owned()
            });
        }
        // The tray shows how one is in voice, and that mentions wait.
        let voice = if self.voice.channel.is_none() {
            crate::desktop::Voice::Off
        } else if self.deafened {
            crate::desktop::Voice::Deaf
        } else if self.muted {
            crate::desktop::Voice::Muted
        } else {
            crate::desktop::Voice::Live
        };
        let words = tray_words(self.voice.camera, self.voice.sharing);
        self.desk.show(voice, waiting > 0, &words);

        // A newer version offered is traced once.
        if let Some((_, offer)) = self.offer() {
            let line = format!("offer {} {}", offer.version, offer.href);
            if self.offer_traced.as_ref() != Some(&line) {
                self.trace(|| line.clone());
                self.offer_traced = Some(line);
            }
        }

        // The keys go to the line to write in once when a channel comes
        // into view, and once again after a click or after something else
        // held them (a click on something that takes no keys leaves them
        // there, as in the web client). Only once, or Tab could never
        // leave the line.
        // The line of a poke goes with the card it was written in.
        if self.card.is_none() {
            self.card_poke = None;
        }
        let writing_elsewhere = self.welcome.focused
            || self.card_poke.as_ref().is_some_and(|(_, f)| f.focused)
            || self.board_pad.as_ref().is_some_and(|(_, f)| f.focused)
            || self.game_keys && self.play.is_some();
        // Where there is no line to write in yet (no name, no server
        // that answered), it is owed the keys once there is one.
        let no_line = self.my_name.trim().is_empty()
            || !self.active_server().is_some_and(|s| s.state.is_some());
        if self.dialog.is_some() || writing_elsewhere || no_line {
            self.focused = false;
        } else if !self.focused
            && !self.composer.focused
            // Not after a press on text to select, nor while some is
            // selected: the selection is for copying, as on the web, where
            // such a press takes the keys from the line too.
            && self.text_press != Some(self.last_press)
            && tx.text_selection().is_none()
        {
            self.composer.focused = true;
            self.focused = true;
            changed = true;
        }

        // A card opens where the pointer rested, or one that passed by goes.
        changed |= self.rest_due(tx);
        // The clock: once a second.
        if self.ticked.elapsed() >= Duration::from_secs(1) {
            self.ticked = Instant::now();
            changed |= self.second(tx);
        }
        // Woken for the next second, and asked for once: Rune keeps every
        // wake asked for, so asking at each run would leave the window
        // running at the pace of an animation long after it ended.
        let clock = tx.clock();
        if let Some(left) = wake_in(clock, self.wake_due, self.ticked.elapsed()) {
            tx.wake_after(left);
            self.wake_due = clock + left.as_secs_f64();
        }

        // A screen came, went or changed its size.
        let screens = self.stage.changes();
        if screens != self.stage_seen {
            self.stage_seen = screens;
            changed = true;
        }
        // The file of the chat that plays started, paused, ended or failed.
        let played = self.players.changes();
        if played != self.player_seen {
            self.player_seen = played;
            self.player_sync();
            changed = true;
        }
        changed |= self.play_tick(tx);
        changed |= self.animate(tx, clock);
        // What lies over a picture out of a case and moves: live values
        // only, nothing built again.
        self.sheen_turn(tx, clock);
        // The large view of a film closed, however it did: the window it
        // made full screen is a window again.
        self.film_turn(tx);
        if std::mem::take(&mut self.pictures_came) {
            self.rebuild();
            changed = true;
        }
        // The fire of a voice stage moves while it burns, slowly while
        // nobody speaks; it stands still with the window behind others
        // and where the system asks for less motion. One wake at a time,
        // as for the clock.
        if let Some(period) = self
            .stage_fire()
            .and_then(screens::Fire::period)
            .filter(|_| self.window_active && !self.system_calm.get())
            && clock + 0.001 >= self.fire_due
        {
            self.fire_frame = (self.fire_frame + 1) % 3;
            self.fire_due = clock + period.as_secs_f64();
            tx.wake_after(period);
            changed = true;
        }
        changed |= self.cases_poll(tx);
        self.apart_turn();
        changed
    }

    /// The window came to the front, or left it.
    pub fn fronted(&mut self, active: bool, _tx: &mut Tx) {
        self.window_active = active;
        // What was held for another program is not held on for this one, nor
        // the other way round. At once, not on the next turn.
        if let Some(watch) = &self.elsewhere {
            watch.let_go();
        }
        self.tend_elsewhere();
        if active {
            if self.asking.replace(false) {
                crate::attention::flash(&self.app, false);
                self.trace(|| "attention off".into());
            }
            self.mark_read();
            self.send(Cmd::LookAgain);
        } else {
            // A key held for talking is not seen going up from elsewhere.
            self.talk(false);
        }
    }

    /// What is in the window is drawn half a level larger or smaller, or
    /// (`by` 0) as it is; kept for the next start.
    fn zoom_by(&mut self, by: i8) {
        let zoom = crate::store::zoom_step(self.prefs.zoom, by);
        if zoom != self.prefs.zoom {
            self.prefs.zoom = zoom;
            self.save_prefs();
        }
        self.trace(|| format!("zoom {zoom}"));
    }

    /// The program was started once more, and this one is shown in its
    /// place. What shows the window is Rune's to do: false.
    /// A text field's menu, asked for where the desktop shows none: at
    /// the pointer, or under the field for the Menu key.
    pub fn field_menu(&mut self, request: rune::FieldMenuRequest) {
        let at = request.point();
        self.trace(|| "field menu".into());
        self.menu = Some(Menu {
            at: Some((at.x, at.y)),
            kind: MenuKind::Field(Box::new(request)),
        });
    }

    pub fn reopened(&mut self) -> bool {
        self.trace(|| "reopened".into());
        false
    }

    /// Hides the window. Nobody looks at their camera in one that is not
    /// there: a picture that only its owner sees ends with it.
    fn hide(&mut self, tx: &mut Tx) {
        if matches!(self.dialog, Some(Dialog::Camera(_))) {
            self.close(tx);
        }
        self.camera_shown = false;
        self.camera_look_follows();
        self.app.hide();
    }

    /// The window is asked to close: to the tray, where there is one and
    /// the setting says so. It is hidden, as the desktop app hides its
    /// own, and the first time in a run it is said where the program went.
    pub fn close_asked(&mut self, tx: &mut Tx) -> CloseResponse {
        if self.keep_in_tray.load(std::sync::atomic::Ordering::Relaxed) {
            self.hide(tx);
            if !self.told_tray {
                self.told_tray = true;
                // Its number is no message's: a click on it shows the window.
                crate::desktop::notify("Schatter", &t("core.desktop.tray"), u32::MAX, "");
            }
            self.trace(|| "closed to the tray".into());
            CloseResponse::Defer
        } else {
            self.close_apart();
            CloseResponse::Close
        }
    }

    /// The person did something: a key, a click. Told to every connected
    /// server that keeps presence, at most twice a minute, as the web
    /// client does (`noteActive`); without it everyone here looks idle.
    fn note_active(&mut self) {
        let now = Instant::now();
        if !active_due(self.active_told, now) {
            return;
        }
        self.active_told = Some(now);
        let mut told = 0;
        for s in &self.servers {
            if s.status == ConnStatus::Online && s.has("presence") {
                self.send(Cmd::Request {
                    server: s.key.clone(),
                    request: Request::Active,
                });
                told += 1;
            }
        }
        self.trace(|| format!("active {told}"));
    }

    /// A key went down in the window. Says whether it was the window's.
    pub fn key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        self.key_heard(e, tx, false)
    }

    /// The same key once more, where nothing in the window took it: no
    /// text field wrote it, no button was pressed by it.
    pub fn key_left(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        self.key_heard(e, tx, true)
    }

    /// `left`: nothing in the window took the key, or nothing has the keys.
    fn key_heard(&mut self, e: &KeyEvent, tx: &mut Tx, left: bool) -> bool {
        self.note_active();
        // The keys that open a menu, as they came (`e2e.rs` checks them).
        if matches!(e.key, Pressed::Function(10) | Pressed::ContextMenu) {
            self.trace(|| {
                format!(
                    "key {:?} shift={} ctrl={} alt={} logo={} focus={}",
                    e.key,
                    e.mods.shift,
                    e.mods.ctrl,
                    e.mods.alt,
                    e.mods.logo,
                    tx.focused().unwrap_or("-")
                )
            });
        }
        // The settings are waiting for a key to be chosen.
        if self.captured(e, tx) {
            return true;
        }
        // A modifier on its own (`App::modifier_keys`): the key to talk, if
        // it is that, and nothing else, down or up.
        if let Pressed::Modifier { pressed, .. } = e.key {
            if self.prefs.push_to_talk && self.is_talk_key(e, tx) {
                self.talk(pressed);
            }
            return false;
        }
        // A key a text field may take is the key to talk only once it did
        // not (`isWriting` on the web): a backtick in a message would open
        // the microphone. One that writes nothing talks at once.
        if self.prefs.push_to_talk
            && !tx.key_repeat()
            && (left || matches!(e.key, Pressed::Function(_)))
            && self.is_talk_key(e, tx)
        {
            self.talk(true);
        }
        let m = e.mods;
        // Tab hands the keys on: the line to write in does not take them
        // back for a click that came before.
        if matches!(e.key, Pressed::Tab) && !m.ctrl {
            self.focused = true;
        }
        if self.viewer_key(e) || self.film_key(e, tx) {
            return true;
        }
        // Nobody to open anything for yet.
        if self.shutter.is_some() && !matches!(e.key, Pressed::Escape) {
            return false;
        }
        match &e.key {
            Pressed::Escape if !m.cmd && !m.alt => return self.cancel(tx),
            // A question asked confirms with Enter, as its button has the
            // focus on the web.
            Pressed::Enter
                if !m.cmd
                    && !m.alt
                    && !m.shift
                    && matches!(self.dialog, Some(Dialog::Confirm(_))) =>
            {
                self.confirmed(tx);
                return true;
            }
            // In the list of people to mention, Tab takes the one marked;
            // anywhere else it goes to the next field, which is Rune's.
            Pressed::Tab if !m.cmd && !m.alt && !m.shift && self.mention.is_some() => {
                self.mention_pick(tx);
            }
            Pressed::Tab if m.ctrl => self.next_channel(tx),
            Pressed::PageDown if m.ctrl => self.next_server(tx),
            Pressed::Command(c) if !m.alt => match (*c, m.shift) {
                ('j', false) => self.toggle_voice(None),
                ('j', true) => self.next_voice(),
                ('m', false) => self.toggle_mute(),
                ('d', false) => self.toggle_deafen(),
                ('g', false) => {
                    use schatter_gate::Mode;
                    let mode = match self.gate.mode {
                        Mode::Voice => Mode::Always,
                        Mode::Always => Mode::Voice,
                    };
                    self.set_gate(schatter_gate::Settings { mode, ..self.gate });
                }
                ('e', false) => {
                    let can = self.editing.is_none()
                        && self.active_server().is_some_and(|s| s.has("eph"))
                        && self.rows_for.as_ref().is_some_and(|(k, c)| {
                            // Not where there is no line to write in.
                            !schatter_proto::is_enc_channel(c)
                                || self.server(k).is_some_and(|s| s.writes_in(c))
                        });
                    if can || self.eph {
                        self.toggle_eph();
                        self.trace(|| format!("ephemeral {}", self.eph));
                    }
                }
                ('s', true) => self.toggle_share(),
                ('w', true) => self.toggle_watch(None),
                (',', _) => {
                    let dialog = settings::SettingsDialog::new(self);
                    self.open(Dialog::Settings(dialog), tx);
                }
                ('p', true) => self.toggle_game(tx),
                ('o', true) => self.invite_game(tx),
                ('g', true) => self.join_newest_game(),
                ('k', true) => self.toggle_game_sound(),
                ('q', false) => tx.quit(),
                // As the desktop app zooms; `+` is typed with Shift on
                // some keyboards and without on others.
                ('+' | '=', _) => self.zoom_by(1),
                ('-', false) => self.zoom_by(-1),
                ('0', false) => self.zoom_by(0),
                _ => return false,
            },
            _ => return false,
        }
        true
    }

    /// Whether a key is the one chosen for talking: by the character it
    /// types alone, or, for a key chosen before keys were named so, by
    /// what it types as it is pressed (`~` for one chosen with Shift held).
    fn is_talk_key(&self, e: &KeyEvent, tx: &Tx) -> bool {
        let chosen = Some(self.prefs.ptt_key.as_str());
        settings::key_base_name(e, tx).as_deref() == chosen
            || settings::key_name(&e.key).as_deref() == chosen
    }

    /// A key went up: the one held for talking, if it is that one.
    fn key_up(&mut self, e: &KeyEvent, tx: &Tx) -> bool {
        // By the key's own name, not by what it types: Shift pressed while
        // it is held changes the one and not the other.
        if self.prefs.push_to_talk && self.is_talk_key(e, tx) {
            self.talk(false);
        }
        false
    }

    fn welcome_view(&self, _cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let go = |this: &mut Client, tx: &mut Tx| {
            // A name a server would refuse is said, and not sent.
            let limit = this.own_name_limit();
            if let Some(name) = crate::names::sendable(&this.welcome.text, limit) {
                let who = this.me.clone();
                this.named(&who, &name);
                this.send(Cmd::SetName { who, name });
                this.welcome.clear();
                this.welcome.focused = false;
                if let Some((address, code)) = this.welcome_to.take() {
                    this.go_in(&address, &code, tx);
                }
            }
        };
        // As the web client's `Welcome.svelte`: on the surface, the mark
        // and the name, the question over its field, and the hint last.
        let form = col().w(320.0).gap(theme::S4).children(mark_view());
        // The desktop app is here, and its identity only it can open.
        let sealed = self.moved.as_ref().and_then(|r| r.sealed.as_ref());
        let problem = if self.welcome.text.trim().is_empty() {
            None
        } else {
            crate::names::error(&self.welcome.text, self.own_name_limit())
        };
        let empty = self.welcome.text.trim().is_empty() || problem.is_some();
        row().w_full().h_full().center().fill(th.surface).child(
            form.child(
                text("Schatter")
                    .font(theme::TEXT_L)
                    .color(th.text)
                    .mb(theme::S5),
            )
            .child(parts::field(
                t("sidebar.welcome.name"),
                parts::input(
                    text_input(&self.welcome, theme::TEXT_M)
                        .key("welcome-name")
                        .label(t("sidebar.welcome.name"))
                        .single_line()
                        .on_edit(|s: &mut Client| &mut s.welcome)
                        .on_input_change(|s: &mut Client, _tx| {
                            parts::cap(&mut s.welcome, crate::names::HARD);
                        })
                        .on_submit(move |s: &mut Client, tx| go(s, tx)),
                    th,
                ),
                th,
            ))
            .children(problem.map(|p| parts::error_text(p, th).key("welcome-name-error")))
            .child({
                let go_on = parts::btn(
                    "welcome-go",
                    t("sidebar.welcome.continue"),
                    parts::Kind::Primary,
                    th,
                );
                // `button:disabled`: faded, and nothing to press.
                if empty {
                    go_on
                        .disabled(true)
                        .opacity(0.5)
                        .hover_fill(th.accent)
                        .cursor(rune::Cursor::Default)
                } else {
                    go_on.on_press_tx(go)
                }
            })
            .child(parts::hint(t("sidebar.welcome.hint"), th).mt(theme::S2))
            .children(sealed.map(|s| {
                let name = if s.name.is_empty() {
                    t("native.identity.unnamed")
                } else {
                    s.name.clone()
                };
                let key = parts::fingerprint(&s.id);
                parts::small(
                    tp("native.moved.sealed", &[("name", &name), ("key", &key)]),
                    th.text_2,
                )
                .wrap()
                .key("welcome-sealed")
            }))
            // Or who one is already: a file exported here or from the
            // web client, which is the identity from now on.
            .child(
                parts::btn(
                    "welcome-file",
                    t("native.welcome.file"),
                    parts::Kind::Quiet,
                    th,
                )
                .on_press_tx(|s: &mut Client, tx| s.welcome_file(tx)),
            )
            .children(self.welcome_said.as_ref().map(|(error, said)| {
                if *error {
                    parts::error_text(said.clone(), th).key("welcome-said")
                } else {
                    parts::small(said.clone(), th.text_2)
                        .wrap()
                        .key("welcome-said")
                        .role("status")
                }
            })),
        )
    }

    /// The middle: the channel, or what stands where it would be.
    fn main_view(&self, cx: &mut Cx<Client>) -> El {
        // In the direct messages only a conversation is shown; in a
        // server's view only its channels.
        // As the web's: a server that is not there shows why, not its
        // channel as it was.
        let has_channel = self.active_server().is_some_and(|s| {
            s.state.is_some()
                && s.status == ConnStatus::Online
                && s.selected
                    .as_ref()
                    .is_some_and(|c| self.dm_view == s.dm_peer(c).is_some())
        });
        let mut main = col()
            // `<main>` on the web: a landmark, which F6 goes to.
            .role("main")
            .grow(1.0)
            .min_w(0.0)
            .min_h(0.0)
            .h_full()
            .fill(self.th.surface)
            .children(self.notices_view(cx));
        // The open channel was an encrypted one and is gone.
        let left = self
            .active_server()
            .filter(|_| has_channel)
            .and_then(Server::left);
        let has_channel = has_channel && left.is_none();
        // With a channel open, the chat shows them under its header.
        if !has_channel {
            // A notice is seen wherever one is, not only under a channel.
            if let Some(n) = self.notice() {
                main = main.child(
                    row()
                        .key("notice")
                        .px(theme::S4)
                        .py(theme::S2)
                        .fill(self.th.fill)
                        .child(parts::notice_text(n, &self.th).grow(1.0).shrink()),
                );
            }
            main = main
                .children(self.stage_view(cx))
                .children(self.game_panel(cx));
        }
        main.child(if let Some(words) = left {
            self.left_view(words)
        } else if has_channel {
            self.chat(cx)
        } else if self.dm_view {
            self.dm_pick(cx)
        } else {
            self.conn_state(cx)
        })
    }

    /// A newer version of this program that a server offers, not yet
    /// noticed: the desktop app's notice (`App.svelte`).
    fn offer(&self) -> Option<(Key, crate::offer::Offer)> {
        let own = env!("CARGO_PKG_VERSION");
        self.servers.iter().find_map(|s| {
            let info = s.state.as_ref().map(|st| &st.server)?;
            let offer = crate::offer::offer(info.native.as_ref(), &s.key)?;
            let noticed = self.prefs.noticed.get(&s.key).map_or("", String::as_str);
            crate::offer::should_notice(&offer.version, own, noticed)
                .then(|| (s.key.clone(), offer))
        })
    }

    /// The rows at the top of the middle, as the web client's notices
    /// (`App.svelte`): this program's update, or a newer version on
    /// offer; what the first start took over; what changed after an update.
    fn notices_view(&self, _cx: &mut Cx<Client>) -> Vec<El> {
        let mut rows = Vec::new();
        match &self.app_update {
            Some(u) if !u.put_off => rows.push(self.update_view(u)),
            // Else a newer version on offer floats: `top_floats`.
            _ => {}
        }
        rows.extend(self.moved_view());
        rows.extend(self.updated_view());
        rows
    }

    /// A row of a notice: its words, then its buttons.
    fn notice_row(&self, key: &'static str, words: String, buttons: Vec<El>) -> El {
        let th = &self.th;
        row()
            .key(key)
            .center_y()
            .gap(theme::S3)
            .px(theme::S4)
            .py(theme::S2)
            .fill(th.fill)
            .child(
                parts::small(words.trim().to_owned(), th.text)
                    .grow(1.0)
                    .shrink()
                    .wrap(),
            )
            .children(buttons)
    }

    /// Whether this copy can load and install `offer` itself, and how.
    pub fn self_update(
        &self,
        offer: &crate::offer::Offer,
    ) -> Option<(crate::update::Package, crate::update::Place)> {
        let place = self.update_place.clone()?;
        let package = crate::update::package(offer, env!("CARGO_PKG_VERSION"))?;
        Some((package, place))
    }

    /// A newer version on offer, as the web's `.update` is: a quiet card
    /// floating at the top, not a bar across the window, and no primary
    /// button: any server may offer a program, so it is named, by its name
    /// and its host, and what to load is the person's own idea. The card
    /// is laid at the top with the pokes (`top_floats`).
    fn offer_view(&self, _cx: &mut Cx<Client>) -> Option<El> {
        if self.app_update.is_some() {
            return None;
        }
        let (key, offer) = self.offer()?;
        let th = &self.th;
        let server = offer_from(
            &self.server(&key).map(Server::name).unwrap_or_default(),
            &offer.host,
        );
        let (k1, k2, v1, v2, href) = (
            key.clone(),
            key,
            offer.version.clone(),
            offer.version.clone(),
            offer.href.clone(),
        );
        let dismiss = parts::small_btn(
            "offer-dismiss",
            t("sidebar.dismiss"),
            parts::Kind::Plain,
            th,
        )
        .on_press(move |this: &mut Client| this.noticed(&k2, &v2));
        let card = |words: String, buttons: Vec<El>| {
            parts::float(true, th)
                .key("offer")
                .role("status")
                // As wide as a poke's card, under which it stands.
                .w(420.0)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(theme::S3)
                        .px(theme::S4)
                        .py(theme::S2)
                        .child(
                            parts::small(words.trim().to_owned(), th.text)
                                .grow(1.0)
                                .min_w(0.0)
                                .wrap(),
                        )
                        .children(buttons),
                )
        };
        // Where it can replace itself: Update, as the desktop app has it.
        if self.self_update(&offer).is_some() {
            let words = tp(
                "sidebar.app.updateOffer",
                &[("version", &offer.version), ("server", &server)],
            );
            let load = parts::small_btn(
                "offer-update",
                t("sidebar.app.update"),
                parts::Kind::Plain,
                th,
            )
            .help(format!("sha256 {}", offer.sha256))
            .on_press(move |this: &mut Client| this.load_update(offer.clone()));
            return Some(card(words, vec![load, dismiss]));
        }
        // The words around the link, and the link's, as the web has them.
        let words = tp(
            "sidebar.app.desktopNotice",
            &[("version", &offer.version), ("server", &server)],
        );
        let (before, rest) = words.split_once("<link>").unwrap_or((&words, ""));
        let (link, after) = rest.split_once("</link>").unwrap_or((rest, ""));
        let get = parts::small_btn("offer-get", link.trim().to_owned(), parts::Kind::Plain, th)
            .help(format!("sha256 {}", offer.sha256))
            .on_press_tx(move |this: &mut Client, tx| {
                // What a server names is opened only as a link of the web:
                // Rune refuses anything else.
                if let Err(e) = tx.open_url(&href) {
                    this.say_notice(format!("{e:?}"));
                }
                this.noticed(&k1, &v1);
            });
        Some(card(format!("{before}{after}"), vec![get, dismiss]))
    }

    /// What floats at the top of the window, under dialogs and the picture
    /// viewer: the offer of a newer version, then the pokes.
    fn top_floats(&self, cx: &mut Cx<Client>) -> Option<El> {
        let offer = self.offer_view(cx);
        let pokes = self.pokes_view();
        if offer.is_none() && pokes.is_none() {
            return None;
        }
        Some(
            row()
                .key("pokes")
                .pin(Some(0.0), Some(theme::S4), Some(0.0), None)
                .justify_center()
                .child(
                    col()
                        .gap(theme::S2)
                        .items_center()
                        .children(offer)
                        .children(pokes),
                ),
        )
    }

    /// The update being loaded, loaded, or failed (`App.svelte`).
    fn update_view(&self, u: &AppUpdate) -> El {
        let th = &self.th;
        let (version, server) = (u.package.version.as_str(), u.package.host.as_str());
        let later = |key: &'static str, word: &str| {
            parts::small_btn(key, t(word), parts::Kind::Plain, th).on_press(|this: &mut Client| {
                if let Some(u) = this.app_update.as_mut() {
                    u.put_off = true;
                }
            })
        };
        match u.state {
            UpdateState::Loading(part) => self.notice_row(
                "update",
                tp(
                    "sidebar.app.updateLoading",
                    &[
                        ("version", version),
                        ("server", server),
                        ("part", &part.to_string()),
                    ],
                ),
                vec![later("update-later", "sidebar.dismiss")],
            ),
            UpdateState::Ready | UpdateState::Installing => self.notice_row(
                "update",
                tp("sidebar.app.updateLoaded", &[("version", version)]),
                vec![
                    parts::small_btn(
                        "update-restart",
                        t("sidebar.app.restart"),
                        parts::Kind::Primary,
                        th,
                    )
                    .on_press_tx(|this: &mut Client, tx| this.restart_to_update(tx)),
                    later("update-later", "sidebar.app.later"),
                ],
            ),
            // No link to the package: it may be the wrong one.
            UpdateState::Failed => self.notice_row(
                "update",
                tp(
                    "sidebar.app.updateFailed",
                    &[("version", version), ("server", server)],
                ),
                vec![
                    parts::small_btn(
                        "update-dismiss",
                        t("sidebar.dismiss"),
                        parts::Kind::Plain,
                        th,
                    )
                    .on_press(|this: &mut Client| this.app_update = None),
                ],
            ),
        }
    }

    /// Loads the offered version. Only from a press of the person's: this
    /// program replaces itself on their word alone.
    pub fn load_update(&mut self, offer: crate::offer::Offer) {
        let busy = self.app_update.as_ref().is_some_and(|u| {
            matches!(
                u.state,
                UpdateState::Loading(_) | UpdateState::Ready | UpdateState::Installing
            )
        });
        if busy {
            return;
        }
        let Some((package, place)) = self.self_update(&offer) else {
            return;
        };
        place.sweep();
        self.trace(|| format!("update loading {}", package.version));
        let app = self.app.clone();
        let started = crate::update::load(package.clone(), place.file(), move |p| {
            app.update(move |this: &mut Client, _| this.update_progress(p));
        });
        self.app_update = Some(AppUpdate {
            package,
            place,
            state: if started.is_ok() {
                UpdateState::Loading(0)
            } else {
                UpdateState::Failed
            },
            put_off: false,
        });
        self.rebuild();
    }

    fn update_progress(&mut self, p: crate::update::Progress) {
        use crate::update::Progress;
        let Some(u) = self.app_update.as_mut() else {
            return;
        };
        match p {
            Progress::Part(part) => {
                if let UpdateState::Loading(_) = u.state {
                    u.state = UpdateState::Loading(part.min(100));
                }
            }
            // Also when its notice was closed meanwhile: the question about
            // the restart is asked.
            Progress::Ready => {
                u.state = UpdateState::Ready;
                u.put_off = false;
                self.trace(|| "update ready".to_owned());
            }
            Progress::Failed(why) => {
                u.state = UpdateState::Failed;
                u.put_off = false;
                self.trace(|| format!("update failed {why}"));
            }
        }
        self.rebuild();
    }

    /// Puts what was loaded in place and starts it; this program ends.
    /// The person said yes to that. On a thread of its own: the new
    /// program is asked its version first, which may take a while.
    pub fn restart_to_update(&mut self, _tx: &mut Tx) {
        let Some(u) = self
            .app_update
            .as_mut()
            .filter(|u| u.state == UpdateState::Ready)
        else {
            return;
        };
        u.state = UpdateState::Installing;
        let (package, place) = (u.package.clone(), u.place.clone());
        let args: Vec<String> = std::env::args().skip(1).take(16).collect();
        let app = self.app.clone();
        let spawned = std::thread::Builder::new()
            .name("update".into())
            .spawn(move || {
                let done =
                    crate::update::install(&package, &place, env!("CARGO_PKG_VERSION"), &args);
                app.update(move |this: &mut Client, tx| match done {
                    Ok(()) => {
                        this.trace(|| "update installed".to_owned());
                        tx.quit();
                    }
                    Err(why) => this.update_progress(crate::update::Progress::Failed(why)),
                });
            });
        if let Err(e) = spawned {
            self.update_progress(crate::update::Progress::Failed(e.to_string()));
        }
    }

    /// What the first start took over from the desktop app, or why it
    /// could not, and what to do instead.
    fn moved_view(&self) -> Option<El> {
        let report = self.moved.as_ref()?;
        let mut words = Vec::new();
        let taken: Vec<String> = report
            .taken
            .iter()
            .map(|taken| match taken {
                crate::migrate::Taken::Identity => t("native.moved.identity"),
                crate::migrate::Taken::Servers(n) => tn(
                    "native.moved.servers",
                    i64::try_from(*n).unwrap_or(i64::MAX),
                    &[],
                ),
                crate::migrate::Taken::Settings => t("native.moved.settings"),
                crate::migrate::Taken::Picture => t("native.moved.picture"),
                crate::migrate::Taken::Sounds(n) => tn(
                    "native.moved.soundsTaken",
                    i64::try_from(*n).unwrap_or(i64::MAX),
                    &[],
                ),
            })
            .collect();
        if !taken.is_empty() {
            words.push(tp("native.moved.taken", &[("what", &taken.join(", "))]));
        }
        if let Some(why) = &report.failed {
            words.push(tp("native.moved.failed", &[("why", &cut(why, 200))]));
        }
        if let Some(why) = &report.sounds_failed {
            words.push(tp("native.moved.soundsFailed", &[("why", &cut(why, 200))]));
        } else if report.sounds_left > 0 {
            words.push(tn(
                "native.moved.sounds",
                i64::try_from(report.sounds_left).unwrap_or(i64::MAX),
                &[],
            ));
        }
        if words.is_empty() {
            return None;
        }
        let close = parts::small_btn(
            "moved-dismiss",
            t("sidebar.dismiss"),
            parts::Kind::Plain,
            &self.th,
        )
        .on_press(|this: &mut Client| this.moved = None);
        Some(self.notice_row("moved", words.join(" "), vec![close]))
    }

    /// After an update: what changed, in Settings → About.
    fn updated_view(&self) -> Option<El> {
        self.updated_from.as_ref()?;
        let th = &self.th;
        let words = tp("native.updated", &[("version", env!("CARGO_PKG_VERSION"))]);
        let open = parts::small_btn(
            "updated-notes",
            t("settings.about.changes"),
            parts::Kind::Primary,
            th,
        )
        .on_press_tx(|this: &mut Client, tx| {
            this.updated_from = None;
            let mut dialog = settings::SettingsDialog::new(this);
            dialog.tab = settings::Tab::About;
            this.open(Dialog::Settings(dialog), tx);
        });
        let close = parts::small_btn(
            "updated-dismiss",
            t("sidebar.dismiss"),
            parts::Kind::Plain,
            th,
        )
        .on_press(|this: &mut Client| this.updated_from = None);
        Some(self.notice_row("updated", words, vec![open, close]))
    }

    fn noticed(&mut self, server: &str, version: &str) {
        self.trace(|| format!("noticed {version}"));
        self.prefs
            .noticed
            .insert(server.to_owned(), version.to_owned());
        self.save_prefs();
    }

    /// Escape: closes what is open, or stops a reply or an edit. Says
    /// whether there was anything to close.
    fn cancel(&mut self, tx: &mut Tx) -> bool {
        // An explanation that is open, before what it stands in.
        if self.term_hover.take_if(|h| h.shown()).is_some() {
            self.trace(|| "term closed".into());
            return true;
        }
        // The menu first, then the card, and nothing behind them. A card
        // gives the keys back to what it was opened from.
        if self.mention.take().is_some() || self.menu.take().is_some() {
            return true;
        }
        if let Some(card) = self.card.take() {
            if let members::CardAnchor::Key(k) = card.anchor {
                tx.focus_when_shown(k, tx.focus_visible());
                self.focused = true;
            }
            return true;
        }
        // A panel that lies over the window in a narrow one.
        if self.more.drawer != chat::Drawer::None && self.dialog.is_none() {
            self.set_drawer(chat::Drawer::None);
            return true;
        }
        if self.stage_full {
            self.fill_screen(None, false, tx);
            return true;
        }
        if self.dialog.is_some() {
            self.close(tx);
        } else if self.board_open {
            // The soundboard, as the web client's closes.
            self.board_open = false;
        } else if self.editing.is_some() {
            self.stop_editing(tx);
        } else if self.replying.take().is_none() {
            return false;
        }
        true
    }
}

/// What a notification says of a message: its text, or for one of files
/// alone the file's name or how many there are.
fn note_body(text: String, files: &[String]) -> String {
    if !text.trim().is_empty() {
        return text;
    }
    match files {
        [] => text,
        [one] => format!("📎 {}", crate::fetch::safe_name(one)),
        many => format!("📎 {}", i18n::tn("files.count", many.len() as i64, &[])),
    }
}

/// `1080p · 60 fps · 7.8 Mbit/s`, as the web client writes it.
pub(crate) fn share_line(stats: &crate::net::ShareStats) -> String {
    format!(
        "{}p · {} fps · {} Mbit/s",
        stats.height,
        stats.fps,
        one_decimal(stats.mbit)
    )
}

/// A sentence or two with all that is known of what the share sends.
pub(crate) fn share_detail(stats: &crate::net::ShareStats) -> String {
    use crate::net::ShareLimit;
    let (width, height) = (stats.width.to_string(), stats.height.to_string());
    let (fps, mbit) = (stats.fps.to_string(), one_decimal(stats.mbit));
    let base = i18n::tp(
        if stats.hardware {
            "voice.share.detailGpu"
        } else {
            "voice.share.detailCpu"
        },
        &[
            ("width", &width),
            ("height", &height),
            ("fps", &fps),
            ("mbit", &mbit),
            ("codec", "H.264"),
        ],
    );
    match stats.limit {
        _ if stats.small => format!("{base} {}", t("voice.share.small")),
        Some(ShareLimit::Processor) => format!("{base} {}", t("voice.share.limitCpu")),
        Some(ShareLimit::Connection) => format!("{base} {}", t("voice.share.limitBandwidth")),
        None => base,
    }
}

/// A number with one place after the point, or after the comma in German.
fn one_decimal(n: f32) -> String {
    let n = if n.is_finite() { n.max(0.0) } else { 0.0 };
    i18n::decimal(f64::from(n), 1)
}

/// The server that offers a version, as it is named in the offer: by its
/// name and, beside it, the host the file would come from.
pub(crate) fn offer_from(name: &str, host: &str) -> String {
    let name = name.trim();
    if name.is_empty() || name.eq_ignore_ascii_case(host) {
        host.to_owned()
    } else {
        format!("{} ({host})", cut(name, 64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    // The web client's `has`: a server that lists replies, mentions or files
    // without `msg2` could not take what they send, so there they are not
    // offered; its other features do not wait for `msg2`.
    #[test]
    fn replies_mentions_and_files_need_msg2() {
        let server = |features: &[&str]| ready_with(features, 0, None).server;
        for f in ["reply", "mention", "files"] {
            assert!(!has_feature(&server(&[f]), f), "{f} alone");
            assert!(has_feature(&server(&[f, "msg2"]), f), "{f} with msg2");
            assert!(!has_feature(&server(&["msg2"]), f), "{f} not listed");
        }
        assert!(has_feature(&server(&["read"]), "read"));
        assert!(!has_feature(&server(&["read"]), "archive"));
    }

    // The desktop app's tray takes 40 characters of a word.
    #[test]
    fn the_tray_says_what_the_others_see() {
        assert_eq!(tray_words(false, false).live, t("core.desktop.live"));
        assert_eq!(tray_words(true, false).live, "in voice, camera on");
        assert_eq!(tray_words(false, true).muted, "muted, screen shared");
        let both = tray_words(true, true);
        assert_eq!(both.deaf, "deafened, camera and screen on");
        assert_eq!(both.off, t("core.desktop.off"));
    }

    #[test]
    fn a_message_is_as_long_as_the_server_says_within_reason() {
        assert_eq!(content_limit(0), 4000);
        assert_eq!(content_limit(4000), 4000);
        assert_eq!(content_limit(500), 500);
        assert_eq!(content_limit(10_000), 10_000);
        assert_eq!(content_limit(usize::MAX), 64_000);
    }

    // What a browser put away before the server kept the archive is put
    // away once on the first `ready`, as `moveArchive` does: not what is
    // unread, not what is put away already, nothing the server does not
    // list, and nothing on a server without the feature.
    #[test]
    fn conversations_put_away_in_a_browser_are_put_away_once() {
        let dir = scratch("archive-moved");
        let store = Store::at(&dir).unwrap();
        let id = "5e".repeat(32);
        let address = "https://chat.example.org";
        let ready = |features: &[&str]| -> State {
            let r: schatter_core::wire::Ready =
                serde_json::from_value(serde_json::json!({
                    "me": {"id": "a".repeat(64), "name": "Me", "role": "member"},
                    "server": {"id": id, "name": "S", "features": features},
                    "channels": [],
                    "dms": [
                        {"channel": "read", "peer": "b".repeat(64), "last_seq": 5, "read_seq": 5},
                        {"channel": "unread", "peer": "c".repeat(64), "last_seq": 5, "read_seq": 2},
                        {"channel": "away", "peer": "d".repeat(64), "last_seq": 5, "read_seq": 5, "archived": 5},
                        {"channel": "fresh", "peer": "e".repeat(64), "last_seq": 5},
                    ],
                }))
                .unwrap();
            State::new(r)
        };
        let lists = vec![
            (
                id.clone(),
                vec!["read".to_owned(), "unread".to_owned(), "away".to_owned()],
            ),
            (
                address.to_owned(),
                vec!["gone".to_owned(), "read".to_owned(), "fresh".to_owned()],
            ),
            ("https://other.example".to_owned(), vec!["read".to_owned()]),
        ];
        store.save_old_archive(&lists).unwrap();
        let none = std::collections::HashMap::new();
        // A server without the feature keeps them for later.
        assert!(move_archive(&store, &ready(&[]), address, &none).is_empty());
        let asked = move_archive(&store, &ready(&["archive"]), address, &none);
        let got: Vec<(&str, Option<i64>)> = asked
            .iter()
            .map(|r| match r {
                Request::DmArchive {
                    channel,
                    on: true,
                    seq,
                } => (channel.as_str(), *seq),
                _ => panic!("not an archive request"),
            })
            .collect();
        // Once each: read ones, whatever list they were in, with the
        // newest message there is; not unread, not put away, not unknown.
        assert_eq!(got, [("read", Some(5))]);
        // Not again, and what is of another server stays.
        assert!(move_archive(&store, &ready(&["archive"]), address, &none).is_empty());
        assert_eq!(
            store.take_old_archive("", "https://other.example"),
            ["read"]
        );
        // An ephemeral message not yet seen is unread.
        store.save_old_archive(&lists).unwrap();
        let unseen = std::collections::HashMap::from([("read".to_owned(), 1u32)]);
        assert!(move_archive(&store, &ready(&["archive"]), address, &unseen).is_empty());
    }

    // Another identity goes to a server that was gone to before: the window
    // held on to the first one's state (the core takes no `ready` of
    // someone else into it), so that who was in voice, what one might do
    // and whose conversations there were stayed the first one's until the
    // program was started anew. (Reported from use, 2026-12-25.)
    #[test]
    fn whoever_comes_to_a_server_finds_nothing_of_the_one_before() {
        let was = ready_with(&["msg2"], 0, None);
        let mut now = was.clone();
        now.me.id = "f".repeat(64);
        let mut s = Server::new("https://s".into(), "S".into());
        assert!(!s.gone_to_as(&was.me.id), "nobody was there before");
        s.state = Some(State::new(was.clone()));
        s.status = ConnStatus::Online;
        s.selected = Some("general".into());
        s.drafts.insert("dm".into(), "to a friend".into());
        s.blocked = vec!["e".repeat(64)];
        assert!(!s.gone_to_as(&was.me.id), "the same person again");
        assert!(s.state.is_some() && !s.drafts.is_empty());
        assert!(s.gone_to_as(&now.me.id));
        assert!(s.state.is_none(), "the state is the other's");
        assert!(s.drafts.is_empty() && s.blocked.is_empty());
        assert_eq!(s.selected.as_deref(), Some("general"));
        assert_eq!((s.key.as_str(), s.name().as_str()), ("https://s", "S"));
        assert!(matches!(s.status, ConnStatus::Online));
    }

    // A file window that does not come is said to be missing, with why.
    #[test]
    fn a_file_window_that_does_not_open_says_why() {
        let e = rune::FileDialogError("no portal".into());
        assert!(no_file_window(&e).contains("no portal"));
    }

    // A notice belongs to the server it was said of: a poke sent on one
    // is not shown on another, and the program's own shows on each, unless
    // the open server said something since.
    #[test]
    fn a_notice_is_shown_on_its_own_server() {
        let mut a = Server::new("https://a".into(), "A".into());
        let b = Server::new("https://b".into(), "B".into());
        a.notice = Some(Notice::new("You poked Olivia.", false));
        let servers = vec![a, b];
        let shown = |active, program| {
            notice_shown(&servers, active, program).map(|n: &Notice| n.text.clone())
        };
        assert_eq!(
            shown(Some("https://a"), None).as_deref(),
            Some("You poked Olivia.")
        );
        assert_eq!(shown(Some("https://b"), None), None);
        assert_eq!(shown(None, None), None);
        let program = Notice::new("Could not save.", true);
        assert_eq!(
            shown(Some("https://b"), Some(&program)).as_deref(),
            Some("Could not save.")
        );
        // The newer of the two.
        assert_eq!(
            shown(Some("https://a"), Some(&program)).as_deref(),
            Some("Could not save.")
        );
        let older = Notice {
            at: servers[0].notice.as_ref().unwrap().at - Duration::from_secs(1),
            ..program.clone()
        };
        assert_eq!(
            shown(Some("https://a"), Some(&older)).as_deref(),
            Some("You poked Olivia.")
        );
        // Long words are cut, and what is not an error says so.
        let n = Notice::new(&"x".repeat(1000), false);
        assert!(n.text.chars().count() <= 301 && !n.error);
    }

    /// A server's `ready`, as the program is handed it.
    fn ready_with(features: &[&str], last: i64, read: Option<i64>) -> schatter_core::wire::Ready {
        serde_json::from_value(serde_json::json!({
            "me": {"id": "a".repeat(64), "name": "Me", "role": "member"},
            "server": {"id": "5e".repeat(32), "name": "S", "features": features},
            "channels": [
                {"id": "general", "name": "general", "kind": "text",
                 "last_seq": last, "read_seq": read},
                {"id": "lounge", "name": "lounge", "kind": "voice", "last_seq": 9},
            ],
        }))
        .unwrap()
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("schatter-ui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    // The web client keeps where reading stopped for a server that does
    // not (`server.svelte.ts`, `onReady`): every channel is not unread
    // after each start.
    #[test]
    fn a_server_without_read_is_not_all_unread_after_a_start() {
        let dir = scratch("reads-kept");
        let store = Store::at(&dir).unwrap();
        let id = "5e".repeat(32);
        // The first time: nothing of its past is unread, and kept.
        let mut state = State::new(ready_with(&[], 40, None));
        let asked = settle_reads(&store, &mut state, &Default::default());
        assert!(asked.is_empty(), "a server without `read` is told nothing");
        assert_eq!(state.channels[0].read_seq, Some(40));
        assert_eq!(store.read_marks(&id).get("general"), Some(&40));
        // Reading went on, and was kept; the next start, with more written
        // meanwhile, is unread from where it stopped, not from the start.
        let kept = BTreeMap::from([("general".to_owned(), 45), ("lounge".to_owned(), 9)]);
        store.save_read_marks(&id, &kept).unwrap();
        let mut state = State::new(ready_with(&[], 50, None));
        settle_reads(&store, &mut state, &Default::default());
        assert_eq!(state.channels[0].read_seq, Some(45));
        assert!(
            state.channels[0]
                .read_seq
                .is_some_and(|r| r < state.channels[0].last_seq)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_channel_that_appears_later_starts_as_read_voice_channels_with_chat_too() {
        let dir = scratch("reads-new");
        let store = Store::at(&dir).unwrap();
        let id = "5e".repeat(32);
        for (features, kind) in [(&["voice_text"][..], "voice"), (&[][..], "text")] {
            let mut state = State::new(ready_with(features, 40, Some(40)));
            let new: schatter_core::wire::Channel = serde_json::from_value(serde_json::json!({
                "id": "later", "name": "later", "kind": kind, "last_seq": 12,
            }))
            .unwrap();
            assert!(state.channel("later").is_none());
            state.apply(&Frame::Channel { channel: new });
            // Before: all twelve unread.
            assert_eq!(state.channel("later").unwrap().read_seq, None);
            settle_new_channel(&store, &mut state, "later");
            assert_eq!(state.channel("later").unwrap().read_seq, Some(12), "{kind}");
            // Kept here, for a server that keeps no positions.
            assert_eq!(store.read_marks(&id).get("later"), Some(&12), "{kind}");
            // Another position, or one that was set, is not overwritten.
            state
                .channels
                .iter_mut()
                .find(|c| c.id == "later")
                .unwrap()
                .last_seq = 20;
            settle_new_channel(&store, &mut state, "later");
            assert_eq!(state.channel("later").unwrap().read_seq, Some(12));
        }
        // A server with `read` keeps them itself: nothing is kept here.
        let mut state = State::new(ready_with(&["read"], 40, Some(40)));
        let new: schatter_core::wire::Channel = serde_json::from_value(serde_json::json!({
            "id": "fresh", "name": "fresh", "kind": "text", "last_seq": 3,
        }))
        .unwrap();
        state.apply(&Frame::Channel { channel: new });
        settle_new_channel(&store, &mut state, "fresh");
        assert_eq!(state.channel("fresh").unwrap().read_seq, Some(3));
        assert_eq!(store.read_marks(&id).get("fresh"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_server_with_read_is_told_where_reading_starts_for_a_channel_it_has_none_for() {
        let dir = scratch("reads-told");
        let store = Store::at(&dir).unwrap();
        let mut state = State::new(ready_with(&["read"], 40, None));
        let asked = settle_reads(&store, &mut state, &Default::default());
        assert_eq!(state.channels[0].read_seq, Some(40));
        assert!(
            asked.iter().any(|r| matches!(r,
                Request::Read { channel, seq } if channel == "general" && *seq == 40)),
            "{asked:?}"
        );
        // The server's own word stands where it has one, and nothing is
        // told of that.
        let mut state = State::new(ready_with(&["read"], 40, Some(7)));
        assert!(settle_reads(&store, &mut state, &Default::default()).is_empty());
        assert_eq!(state.channels[0].read_seq, Some(7));
        // The same server again after a gap: what was read since stays.
        let before = reads_of(Some(&state));
        let mut again = State::new(ready_with(&["read"], 60, Some(7)));
        let mut seen = before.clone();
        seen.insert("general".into(), 30);
        settle_reads(&store, &mut again, &seen);
        assert_eq!(again.channels[0].read_seq, Some(30));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_state_of_a_connection_has_its_word_in_the_trace() {
        use crate::net::ConnStatus::*;
        assert_eq!(status_word(&Offline { tries: 3 }), "offline 3");
        assert_eq!(status_word(&Unreachable), "unreachable");
        assert_eq!(
            status_word(&NeedsInvite { invalid: true }),
            "invite invalid"
        );
        assert_eq!(
            status_word(&NeedsInvite { invalid: false }),
            "invite needed"
        );
        assert_eq!(
            status_word(&Failed {
                why: "No.".into(),
                changed: false
            }),
            "refused No."
        );
    }

    #[test]
    fn speaking_in_a_call_is_being_there_and_silence_or_a_muted_microphone_is_not() {
        assert!(speaking_is_activity(Some((-30.0, true)), true, false));
        // The gate shut, the microphone muted, no call up, no microphone.
        assert!(!speaking_is_activity(Some((-30.0, false)), true, false));
        assert!(!speaking_is_activity(Some((-30.0, true)), true, true));
        assert!(!speaking_is_activity(Some((-30.0, true)), false, false));
        assert!(!speaking_is_activity(None, true, false));
    }

    #[test]
    fn the_servers_are_told_of_activity_at_most_twice_a_minute() {
        let start = Instant::now();
        assert!(active_due(None, start));
        assert!(!active_due(Some(start), start));
        assert!(!active_due(Some(start), start + Duration::from_secs(29)));
        assert!(active_due(Some(start), start + Duration::from_secs(30)));
        // A clock that went back owes nothing, and does not panic.
        assert!(!active_due(Some(start + Duration::from_secs(5)), start));
    }

    // Mute and deafen go by the web client's rules (`voice.svelte.ts`).
    #[test]
    fn deafening_mutes_and_hearing_again_gives_back_what_was() {
        // Deafened from unmuted, and back: unmuted again.
        let (deaf, cue) = deafen_pressed((false, false, false));
        assert_eq!((deaf, cue), ((true, true, false), Cue::Deafen));
        assert_eq!(deafen_pressed(deaf), ((false, false, false), Cue::Undeafen));
        // Deafened while muted, and back: still muted.
        let (deaf, _) = deafen_pressed((true, false, false));
        assert_eq!(deaf, (true, true, true));
        assert_eq!(deafen_pressed(deaf).0, (true, false, true));
        // Unmuting while deafened hears and is heard again, with one tone.
        assert_eq!(mute_pressed(deaf), ((false, false, true), Cue::Undeafen));
        assert_eq!(mute_pressed((false, false, false)).1, Cue::Mute);
        assert_eq!(
            mute_pressed((true, false, false)),
            ((false, false, false), Cue::Unmute)
        );
    }

    // A message of files alone is not notified with nothing in it.
    #[test]
    fn a_notification_names_the_files_of_a_message_without_text() {
        let files = |n: usize| (0..n).map(|i| format!("f{i}.png")).collect::<Vec<_>>();
        assert_eq!(note_body("hello".into(), &files(2)), "hello");
        assert_eq!(note_body(String::new(), &[]), "");
        assert_eq!(note_body("  ".into(), &files(1)), "📎 f0.png");
        assert_eq!(note_body(String::new(), &files(3)), "📎 3 files");
        // A name that would turn its ending around is shown as it is saved.
        let turned = note_body(String::new(), &["a\u{202e}gnp.exe".to_owned()]);
        assert!(!turned.contains('\u{202e}'));
    }

    // fix-09: R15-10, a name from a server is cut before it is shown.
    #[test]
    fn a_name_of_any_length_is_shown_cut() {
        // Longer than is shown, within what the core lets through
        // (`wire::MAX_NAME`; a longer one never reaches the window).
        let long = "n".repeat(200);
        let ready: schatter_core::wire::Ready = serde_json::from_value(serde_json::json!({
            "me": {"id": "a".repeat(64), "name": "Me", "role": "member"},
            "server": {"id": "s", "name": "S"},
            "members": [
                {"id": "b".repeat(64), "name": long, "role": "member"},
                {"id": "c".repeat(64), "name": "Ida", "role": "member"},
            ],
        }))
        .unwrap();
        let state = State::new(ready);
        // 64 and the mark that it was cut.
        assert_eq!(shown_name(&state, &"b".repeat(64)).chars().count(), 65);
        assert_eq!(shown_name(&state, &"c".repeat(64)), "Ida");
    }

    // fix-09: R13-2, a share target that is gone is asked for again.
    #[test]
    fn a_share_target_that_is_gone_is_not_shared_nor_anything_in_its_place() {
        let there: Vec<String> = ["screen", "monitor:1", "monitor:2", "window:7"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let one: Vec<String> = vec!["screen".into()];
        assert_eq!(
            share_target_of(None, "screen", &one).as_deref(),
            Some("screen")
        );
        assert_eq!(
            share_target_of(None, "portal", &one).as_deref(),
            Some("portal")
        );
        assert_eq!(
            share_target_of(None, "monitor:2", &there).as_deref(),
            Some("monitor:2")
        );
        // A monitor unplugged since.
        assert_eq!(share_target_of(None, "monitor:2", &one), None);
        // A window chosen in this run, there, and gone.
        assert_eq!(
            share_target_of(Some("window:7"), "screen", &there).as_deref(),
            Some("window:7")
        );
        assert_eq!(share_target_of(Some("window:7"), "screen", &one), None);
        // A window kept from an earlier run, even one whose id is taken now.
        assert_eq!(share_target_of(None, "window:7", &there), None);
    }

    #[test]
    fn a_poke_is_one_line_of_a_length_with_nothing_that_turns_it_around() {
        assert_eq!(poke_line("  tea?  ").as_deref(), Some("tea?"));
        assert_eq!(poke_line("").as_deref(), Some(""));
        // Cut where the core cuts, by characters and not by bytes.
        let long = "ü".repeat(schatter_core::wire::MAX_POKE_TEXT + 50);
        assert_eq!(
            poke_line(&long).map(|l| l.chars().count()),
            Some(schatter_core::wire::MAX_POKE_TEXT)
        );
        // Not markup, not read as anything: it stays what it is.
        assert_eq!(poke_line("**<b>x</b>**").as_deref(), Some("**<b>x</b>**"));
        for bad in [
            "a\nb",
            "a\tb",
            "a\u{0}b",
            "\u{202E}evil",
            "a\u{2066}b",
            "a\u{2028}b",
        ] {
            assert_eq!(poke_line(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn pokes_from_a_server_that_misbehaves_stay_few_and_short() {
        let mut s = Server::new("https://s".into(), String::new());
        s.blocked.push("blocked".into());
        assert_eq!(s.take_poke("olivia", "1", "tea?").as_deref(), Some("tea?"));
        // The same again, from someone blocked, too long, turned around: nothing.
        assert_eq!(s.take_poke("olivia", "1", "tea?"), None);
        assert_eq!(s.take_poke("blocked", "2", "tea?"), None);
        assert_eq!(s.take_poke("olivia", "3", &"x".repeat(101)), None);
        assert_eq!(s.take_poke("olivia", "4", "a\nb"), None);
        assert_eq!(s.take_poke("olivia", "5", "\u{202E}tea"), None);
        assert_eq!(s.pokes.len(), 1);
        // However many come, and however long their ids and senders are.
        let long = "i".repeat(10_000);
        for n in 0..1000 {
            s.take_poke(&long, &format!("{long}{n}"), "");
            s.take_poke(&long, &format!("n{n}"), "");
        }
        assert_eq!(s.pokes.len(), MAX_POKES_SHOWN);
        assert!(s.pokes_seen.len() <= MAX_POKES_SEEN);
        assert!(s.pokes.iter().all(|p| p.id.chars().count() <= 65));
        assert!(s.pokes.iter().all(|p| p.from.chars().count() <= 129));
        assert!(s.pokes_seen.iter().all(|id| id.chars().count() <= 65));
    }

    fn large(side: u32) -> Option<fetch::Picture> {
        // As large as it says for the count; the pixels are not needed.
        Some(fetch::Picture {
            pixels: Pixels::new(),
            frames: None,
            width: side,
            height: side,
            source: (side, side),
        })
    }

    /// The rows are made newest first: where not all their thumbnails
    /// fit, those of the newest rows, which are on screen, are kept and
    /// the oldest rows' go; past the count, the rows ask for no more than
    /// there is room for, and the next rows ask for none again.
    #[test]
    fn the_newest_rows_keep_their_pictures_and_none_go_in_a_circle() {
        let thumb = |n: usize| Wanted::Thumb {
            server: "s".into(),
            hash: format!("{n:064x}"),
        };
        // Rows made newest first, as `make_rows` makes them; then what was
        // asked for arrives.
        let rows = |pictures: &mut Pictures, count: usize, size: u32| {
            pictures.pass = Some(pictures.used.len());
            let asked: Vec<usize> = (0..count)
                .rev()
                .filter(|n| pictures.want(&thumb(*n)).1)
                .collect();
            pictures.pass = None;
            assert_eq!(pictures.used.len(), pictures.known.len());
            for n in &asked {
                pictures.arrived(&thumb(*n), large(size));
            }
            asked.len()
        };
        // 300 thumbnails of 960 pixels: a third of them fit in the bytes.
        let mut pictures = Pictures::default();
        assert_eq!(
            rows(&mut pictures, 300, 960),
            64,
            "as many as the queue takes"
        );
        while rows(&mut pictures, 300, 960) > 0 {}
        assert!(
            pictures.want(&thumb(299)).0.is_some(),
            "the newest are kept"
        );
        assert!(pictures.want(&thumb(250)).0.is_some());
        assert!(pictures.want(&thumb(0)).0.is_none(), "the oldest went");
        assert!(pictures.bytes() <= MAX_PICTURE_BYTES);
        // Messages come and the rows are made again: nothing is fetched.
        for _ in 0..5 {
            assert_eq!(rows(&mut pictures, 300, 960), 0);
        }

        // 480 small ones: 400 are kept, the newest, and the next rows ask
        // for none again.
        let mut pictures = Pictures::default();
        let mut asked = 0;
        loop {
            let now = rows(&mut pictures, 480, 16);
            if now == 0 {
                break;
            }
            asked += now;
        }
        assert_eq!(asked, MAX_PICTURES, "each once");
        assert_eq!(pictures.known.len(), MAX_PICTURES);
        assert!(pictures.want(&thumb(479)).0.is_some());
        assert!(pictures.want(&thumb(80)).0.is_some());
        for _ in 0..5 {
            assert_eq!(rows(&mut pictures, 480, 16), 0, "not in a circle");
        }

        // Faces drawn beside the rows (the members, the rail) are not
        // pushed out by them, and do not push them out in turn.
        let face = |n: usize| Wanted::Avatar {
            server: "s".into(),
            hash: format!("{:064x}", 10_000 + n),
        };
        let mut pictures = Pictures::default();
        for n in 0..20 {
            assert!(pictures.want(&face(n)).1);
            pictures.arrived(&face(n), large(16));
        }
        let mut asked = 0;
        for _ in 0..20 {
            asked += rows(&mut pictures, 480, 16);
            for n in 0..20 {
                assert!(pictures.want(&face(n)).0.is_some(), "the face {n} stays");
            }
        }
        assert_eq!(asked, MAX_PICTURES - 20, "each once");
    }

    /// Rows made again only to stand before rows kept (the oldest message,
    /// after new ones came) show their pictures as they are: nothing is
    /// asked for or pushed out for them.
    #[test]
    fn rows_made_before_kept_rows_take_their_pictures_as_they_are() {
        let thumb = |n: usize| Wanted::Thumb {
            server: "s".into(),
            hash: format!("{n:064x}"),
        };
        let pictures = RefCell::new(Pictures::default());
        for n in 0..MAX_PICTURES {
            let mut p = pictures.borrow_mut();
            assert!(p.want(&thumb(n)).1);
            p.arrived(&thumb(n), large(16));
        }
        let order: Vec<Wanted> = pictures.borrow().used.iter().cloned().collect();
        {
            pictures.borrow_mut().pass = Some(MAX_PICTURES);
            let rows = NewestFirst(&pictures);
            rows.as_they_are();
            let mut p = pictures.borrow_mut();
            let (none, ask) = p.want(&thumb(MAX_PICTURES));
            assert!(none.is_none() && !ask);
            assert!(p.want(&thumb(0)).0.is_some());
        }
        let p = pictures.borrow();
        assert!(!p.as_they_are && p.pass.is_none());
        assert_eq!(p.used.iter().cloned().collect::<Vec<_>>(), order);
        assert_eq!(p.known.len(), MAX_PICTURES);
    }

    /// No more of a server's pictures are asked for than its queue takes;
    /// another server's are, and the rest at a later drawing.
    #[test]
    fn no_more_is_asked_for_than_a_servers_queue_takes() {
        let thumb = |server: &str, n: usize| Wanted::Thumb {
            server: server.into(),
            hash: format!("{n:064x}"),
        };
        let mut pictures = Pictures::default();
        let asked = (0..200)
            .filter(|n| pictures.want(&thumb("a", *n)).1)
            .count();
        assert_eq!(asked, fetch::SERVER_QUEUED);
        // What was not asked for is not in the order of those kept, where
        // making room would take it for one.
        assert_eq!(pictures.used.len(), pictures.known.len());
        assert!(pictures.want(&thumb("b", 0)).1);
        pictures.arrived(&thumb("a", 0), large(16));
        assert!(pictures.want(&thumb("a", 100)).1);
        assert!(!pictures.want(&thumb("a", 101)).1);
        // An ephemeral message's are decoded, not fetched: not held up.
        let eph = Wanted::Eph {
            server: "a".into(),
            id: "e".into(),
            author: "x".into(),
            file: 0,
            whole: false,
        };
        assert!(pictures.want(&eph).1);
    }

    #[test]
    fn r2_19_one_drawing_does_not_push_its_own_pictures_out() {
        let face = |n: usize| Wanted::Avatar {
            server: "s".into(),
            hash: format!("{n:064x}"),
        };
        let mut pictures = Pictures::default();
        let start = Instant::now();
        // A member list of more faces than are kept, drawn three times.
        let mut fetched = 0;
        for drawing in 0..3u32 {
            let now = start + Duration::from_millis(100) * drawing;
            for n in 0..MAX_PICTURES + 50 {
                let (_, fetch) = pictures.want_at(&face(n), now);
                if fetch {
                    fetched += 1;
                    pictures.arrived(&face(n), large(160));
                }
            }
            assert!(pictures.known.len() <= MAX_PICTURES);
            assert!(pictures.used.len() <= MAX_PICTURES);
            assert!(pictures.drawn.len() <= MAX_PICTURES);
        }
        // Each that has room is fetched once; the rest show a placeholder.
        assert_eq!(fetched, MAX_PICTURES);
        assert!(pictures.want_at(&face(0), start).0.is_some());
        let (placeholder, fetch) = pictures.want_at(&face(MAX_PICTURES), start);
        assert!(placeholder.is_none() && !fetch);
        // Once that drawing is a while ago, another picture takes the place
        // of the one drawn longest ago, as before.
        let later = start + PICTURE_KEPT + Duration::from_secs(1);
        assert!(pictures.want_at(&face(MAX_PICTURES), later).1);
        assert_eq!(pictures.known.len(), MAX_PICTURES);
    }

    #[test]
    fn pictures_are_kept_up_to_so_many_bytes_whatever_a_server_sends() {
        let thumb = |n: usize| Wanted::Thumb {
            server: "s".into(),
            hash: format!("{n:064x}"),
        };
        let whole = |n: usize| Wanted::Original {
            server: "s".into(),
            hash: format!("{n:064x}"),
            name: "a.png".into(),
        };
        let face = Wanted::Avatar {
            server: "s".into(),
            hash: "f".repeat(64),
        };
        let mut pictures = Pictures::default();
        assert!(pictures.want(&face).1);
        pictures.arrived(&face, large(160));

        // A server whose every thumbnail is as large as one is drawn: 300
        // of them are 1.1 GB. Each is fetched once and kept while there is
        // room; the ones drawn longest ago go.
        let mut fetched = 0;
        for round in 0..3 {
            for n in 0..300 {
                let (_, fetch) = pictures.want(&thumb(n));
                assert_eq!(fetch, round == 0, "fetched once, not in a circle");
                if fetch {
                    fetched += 1;
                    pictures.arrived(&thumb(n), large(960));
                }
                assert!(pictures.bytes() <= MAX_PICTURE_BYTES);
                assert!(pictures.known.len() <= MAX_PICTURES);
            }
        }
        assert_eq!(fetched, 300);
        // The newest are there, the oldest are not, and the face stayed.
        assert!(pictures.want(&thumb(299)).0.is_some());
        let (oldest, again) = pictures.want(&thumb(0));
        assert!(oldest.is_none() && !again);
        assert!(pictures.want(&face).0.is_some());
        let kept = pictures.bytes();
        assert!(kept > MAX_PICTURE_BYTES - 2 * 960 * 960 * 4);

        // Whole pictures looked at, one after another: each is shown, the
        // one before it makes room, and no thumbnail goes for them that
        // did not have to.
        for n in 0..10 {
            assert!(pictures.want(&whole(n)).1);
            pictures.arrived(&whole(n), large(4096));
            assert!(
                pictures.want(&whole(n)).0.is_some(),
                "the one opened is shown"
            );
            assert!(pictures.bytes() <= MAX_PICTURE_BYTES);
        }
        // Opened again, it is fetched again: that is a person's doing.
        assert!(pictures.want(&whole(0)).1);

        // A thumbnail that had to go is asked for again once half of the
        // room is free, and once only while it loads: it does not stay
        // blank for as long as it is looked at.
        let mut pictures = Pictures::default();
        pictures.known.insert(thumb(0), Pic::NoRoom);
        assert!(pictures.want(&thumb(0)).1);
        assert!(!pictures.want(&thumb(0)).1);

        // What is no longer wanted when it comes is not kept.
        let mut pictures = Pictures::default();
        pictures.arrived(&thumb(1), large(960));
        assert_eq!(pictures.bytes(), 0);
        // More of them than are kept: the count still ends them.
        for n in 0..2 * MAX_PICTURES {
            pictures.want(&thumb(n));
            pictures.arrived(&thumb(n), large(16));
        }
        assert_eq!(pictures.known.len(), MAX_PICTURES);
        assert_eq!(pictures.used.len(), MAX_PICTURES);
    }

    #[test]
    fn counts_a_server_made_up_do_not_overflow() {
        assert_eq!(total([2, 3].into_iter()), 5);
        assert_eq!(total([u32::MAX, 1].into_iter()), u32::MAX);
        assert_eq!(total(std::iter::empty()), 0);
    }

    #[test]
    fn a_message_elsewhere_changes_a_mark_once_and_then_nothing() {
        let ready: schatter_core::wire::Ready = serde_json::from_value(serde_json::json!({
            "me": {"id": "a".repeat(64), "name": "Me", "role": "member"},
            "server": {"id": "s", "name": "S"},
            "members": [{"id": "b".repeat(64), "name": "Ida", "role": "member"}],
            "channels": [{"id": "c", "name": "general", "kind": "text"}],
        }))
        .unwrap();
        let mut server = Server::new("k".into(), "S".into());
        server.state = Some(State::new(ready));
        let message = |seq: i64| Frame::Message {
            m: serde_json::from_value(serde_json::json!({
                "seq": seq, "id": format!("m{seq}"), "channel": "c", "author": "b".repeat(64),
                "content": "hello", "ts": 0, "at": 0, "sig": "",
            }))
            .unwrap(),
        };
        let apply = |server: &mut Server, frame: Frame| {
            server.state.as_mut().unwrap().apply(&frame);
            server.marks()
        };
        let quiet = server.marks();
        // The first one makes the channel unread: that is drawn.
        let unread = apply(&mut server, message(1));
        assert_ne!(quiet, unread);
        // Those after it change nothing that is.
        assert_eq!(apply(&mut server, message(2)), unread);
        assert_eq!(apply(&mut server, message(3)), unread);
        // A mention is counted beside the channel: drawn again.
        server.state.as_mut().unwrap().channels[0].mentions += 1;
        assert_ne!(server.marks(), unread);
        // Read: as before any came.
        let state = server.state.as_mut().unwrap();
        state.channels[0].mentions = 0;
        state.channels[0].read_seq = Some(state.channels[0].last_seq);
        assert_eq!(server.marks(), quiet);
    }

    #[test]
    fn a_voice_that_only_changes_its_loudness_draws_nothing() {
        let levels = |pairs: &[(&str, f32)]| -> HashMap<String, f32> {
            pairs.iter().map(|(u, l)| ((*u).to_owned(), *l)).collect()
        };
        let quiet = levels(&[("ada", 0.0), ("ben", 0.01), ("me", 0.0)]);
        let talking = levels(&[("ada", 0.31), ("ben", 0.004), ("me", 0.0)]);
        let louder = levels(&[("ada", 0.74), ("ben", 0.019), ("me", 0.0)]);
        let both = levels(&[("ada", 0.74), ("ben", 0.021), ("me", 1.0)]);
        // Louder and softer is the same picture; someone starting is not.
        assert_eq!(speakers(&talking), speakers(&louder));
        assert_ne!(speakers(&quiet), speakers(&talking));
        assert_ne!(speakers(&louder), speakers(&both));
        assert_eq!(speakers(&both), ["ada", "ben", "me"]);
        // What is no number speaks for nobody.
        assert!(speakers(&levels(&[("ada", f32::NAN)])).is_empty());
    }

    #[test]
    fn an_id_is_cut_between_characters() {
        assert_eq!(cut_id("0123456789"), "01234567");
        assert_eq!(cut_id("abc"), "abc");
        // Byte 8 falls inside the fifth of these.
        assert_eq!(cut_id("üüüüüüüüü"), "üüüüüüüü");
    }

    #[test]
    fn the_wake_for_the_clock_is_asked_for_once() {
        let second = Duration::from_secs(1);
        let ms = Duration::from_millis;
        // None asked for yet: for the next second.
        assert_eq!(wake_in(0.0, 0.0, Duration::ZERO), Some(second));
        // One on its way: not again, however often the window runs.
        assert_eq!(wake_in(10.016, 11.0, ms(16)), None);
        assert_eq!(wake_in(10.5, 11.0, ms(500)), None);
        // It came: for what is left of the second, so the clock strikes.
        assert_eq!(wake_in(11.0, 11.0, ms(999)), Some(ms(1)));
        // Late, and the clock struck just now; or is about to.
        assert_eq!(wake_in(11.005, 11.0, Duration::ZERO), Some(second));
        assert_eq!(wake_in(11.005, 11.0, ms(1005)), Some(Duration::ZERO));
        // Rune's clock stood still through a slow turn (it is the turn's
        // start): the wake that then comes is still known as come.
        assert_eq!(wake_in(21.0, 21.0, ms(1400)), Some(Duration::ZERO));
        assert_eq!(wake_in(f64::NAN, 1.0, Duration::ZERO), None);
    }

    #[test]
    fn the_files_of_an_ephemeral_message_are_only_its_authors() {
        let mut s = Server::new("https://s".into(), String::new());
        s.ephemeral.push(EphItem {
            id: "x".into(),
            channel: "c".into(),
            author: "alice".into(),
            content: String::new(),
            at: 0,
            until: Instant::now(),
            files: vec![EphFile {
                name: "key.bin".into(),
                size: 1,
                mime: "application/octet-stream".into(),
                spoiler: false,
                got: 0,
                data: None,
                error: None,
            }],
            mine: false,
            to: None,
            sending: false,
            failed: None,
            seal: Default::default(),
        });
        // Mallory reusing Alice's id once her transfer ended.
        assert!(s.eph_file("x", "mallory", 0).is_none());
        assert!(s.eph_file("x", "alice", 0).is_some());
        assert!(s.eph_file("x", "alice", 1).is_none());
        // Nor does what plays of the one stand under the other.
        let key = |author: &str| chat::eph_key("https://s", author, "x", 0);
        assert_ne!(key("alice"), key("mallory"));
    }

    // fix-08: R15-9, on the picture cache from main.

    fn thumb(n: usize) -> Wanted {
        Wanted::Thumb {
            server: "s".into(),
            hash: format!("{n:064x}"),
        }
    }

    /// A picture that did not come is known to have failed, is not asked
    /// for again at once, and is after a while.
    #[test]
    fn fix08_a_failed_picture_is_asked_for_again() {
        let mut p = Pictures::default();
        assert!(p.want(&thumb(1)).1);
        p.arrived(&thumb(1), None);
        assert!(matches!(p.known[&thumb(1)], Pic::Missing(_)));
        assert!(!p.want(&thumb(1)).1, "asked for again at once");
        let Some(long_ago) = Instant::now().checked_sub(MISSING_FOR) else {
            return;
        };
        p.known.insert(thumb(1), Pic::Missing(long_ago));
        assert!(p.want(&thumb(1)).1, "given up on for good");
    }

    // An offer names the server by its name, with the host beside it: a
    // name alone may be anyone's.
    #[test]
    fn an_offer_names_its_server_and_host() {
        assert_eq!(
            offer_from("Lighthouse", "chat.example.org"),
            "Lighthouse (chat.example.org)"
        );
        assert_eq!(offer_from("  ", "chat.example.org"), "chat.example.org");
        assert_eq!(
            offer_from("chat.example.org", "chat.example.org"),
            "chat.example.org"
        );
        assert!(offer_from(&"n".repeat(500), "h").chars().count() < 80);
    }
}
