//! A channel (`Chat.svelte`): its header, its messages grouped by author
//! and day, with formatting, replies, reactions, files, edits and
//! deletions, and the line to write in with mentions, replies, edits and
//! attachments.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use rune::{
    Color, Cursor, Cx, El, GrowthSpec, KeyEvent, Pixels, ScrollSpec, Span, Tx, col, el, row, text,
    text_input,
};
use schatter_core::Seal;
use schatter_core::wire::{ChannelKind, Message, Request, Shut};
use serde_json::{Value, json};

use super::i18n::{t, tn, tp};
use super::icons::icon;
use super::markup::{self, Block};
use super::parts::{self, Face, Named, Reach};
use super::theme::*;
use super::{Attachment, Client, EphItem, Menu, MenuKind, Pending, cut, time};
use crate::fetch::{MetaFile, Progress, Upload, Wanted};
use crate::net::Cmd;
use crate::net::Key;

/// A line of the message list, ready to draw.
#[derive(Clone)]
pub enum Row {
    /// Older messages: the page before `before` is asked for when this
    /// comes into view.
    Older {
        before: i64,
    },
    /// Where the channel begins, or what a conversation between two is.
    Edge(String),
    /// Where an encrypted channel begins for this device; `alone`: its
    /// keeper is the only one in it.
    Begin {
        alone: bool,
    },
    /// What happened in an encrypted channel: who came, who went. Made here,
    /// and no message of anybody.
    Happened {
        key: String,
        words: String,
    },
    /// So many messages from before this device had the channel's keys, the
    /// first of them `id`.
    Closed {
        id: String,
        n: usize,
    },
    Day(String),
    Msg(Rc<MsgRow>),
    /// An ephemeral message, among the others where it came.
    Eph(Rc<EphRow>),
    /// Newer messages: the page after `after` is asked for when this comes
    /// into view (the footer offers the jump to the present as well).
    Newer {
        after: i64,
    },
}

impl PartialEq for Row {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Row::Older { before: a }, Row::Older { before: b }) => a == b,
            (Row::Edge(a), Row::Edge(b)) | (Row::Day(a), Row::Day(b)) => a == b,
            (
                Row::Happened { key, words },
                Row::Happened {
                    key: key2,
                    words: words2,
                },
            ) => (key, words) == (key2, words2),
            (Row::Begin { alone: a }, Row::Begin { alone: b }) => a == b,
            (Row::Closed { id, n }, Row::Closed { id: id2, n: n2 }) => (id, n) == (id2, n2),
            (Row::Msg(a), Row::Msg(b)) => a.sig == b.sig,
            (Row::Eph(a), Row::Eph(b)) => a.sig == b.sig,
            (Row::Newer { after: a }, Row::Newer { after: b }) => a == b,
            _ => false,
        }
    }
}

#[derive(Clone)]
pub struct FileView {
    pub hash: String,
    pub name: String,
    pub size: u64,
    pub mime: String,
    pub thumb: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub spoiler: bool,
    /// Named in the message, no longer on the server.
    pub removed: bool,
    pub picture: Option<Pixels>,
    /// Its thumbnail was asked for and did not come.
    pub failed: bool,
    /// The name the server holds it under, where that is not the one its
    /// author signed (`filedAs`).
    pub filed: Option<String>,
    /// When the server deletes it by itself (unix ms), if its author said
    /// how long it is kept.
    pub ends: Option<i64>,
    /// A sound that is being played: how it stands.
    pub played: Option<Played>,
}

#[derive(Clone)]
pub struct Quote {
    pub id: String,
    pub text: String,
}

#[derive(Default)]
pub struct MsgRow {
    pub id: String,
    pub author: String,
    pub name: String,
    /// The start of the author's key, where another person here bears the
    /// same name (`nameTag`): the names alone would not say who is who.
    pub tag: Option<String>,
    pub face: Option<Pixels>,
    /// Which picture `face` is: another one is another row.
    pub face_hash: Option<String>,
    /// The first of a group: with picture and name.
    pub head: bool,
    pub time: String,
    pub full: String,
    pub blocks: Rc<Vec<Block>>,
    /// Stands for the text `blocks` were read from.
    pub text: u64,
    pub verified: bool,
    /// It came in the clear, into a conversation that is sealed.
    pub clear: bool,
    /// It came sealed and does not open here: what is said in its place.
    pub shut: Option<String>,
    /// Why that is said already, in an encrypted channel.
    pub shut_why: bool,
    /// It goes out once its encrypted channel has a key to seal it with.
    pub waits: bool,
    pub edited: Option<String>,
    pub pending: bool,
    pub failed: Option<String>,
    /// Each emoji with how many gave it (the server's count), whether
    /// this person did, and who did, in words (`reacted_by`).
    pub reactions: Vec<(String, u32, bool, String)>,
    /// Who reacted was checked: until then the chips are drawn dashed and
    /// faint (`.chip.unchecked`).
    pub reactions_checked: bool,
    pub quote: Option<Quote>,
    pub files: Vec<FileView>,
    pub ping: bool,
    pub marked: bool,
    /// Being edited in the line below: lit as one jumped to.
    pub editing: bool,
    pub mine: bool,
    pub can_edit: bool,
    pub can_delete: bool,
    pub can_react: bool,
    pub can_reply: bool,
    pub blocked: bool,
    pub long: bool,
    pub expanded: bool,
    /// Names of the members a text mentions.
    pub names: BTreeMap<String, String>,
    pub me: String,
    pub revealed: Vec<String>,
    /// By a program, as an admin of the server said.
    pub bot: bool,
    /// The commands a bot offers under it, and whether one may be pressed:
    /// a press writes in the channel.
    pub cmds: Vec<String>,
    pub can_say: bool,
    /// An invitation to a game, and what can be done about it here.
    pub game: Option<super::game::RowGame>,
    /// Stands for all of the above, to tell rows that changed.
    pub sig: u64,
}

impl MsgRow {
    /// What a few small words beside a message say of it: that it came in
    /// the clear, that it was edited.
    pub fn beside(&self) -> Option<String> {
        let clear = self.clear.then(|| t("chat.sealed.clear"));
        let edited = self.edited.is_some().then(|| t("chat.edited"));
        match (clear, edited) {
            (Some(clear), Some(edited)) => Some(format!("{clear} {edited}")),
            (clear, edited) => clear.or(edited),
        }
    }

    /// The same at length, for the tooltip.
    fn beside_help(&self) -> Option<String> {
        let clear = self.clear.then(|| t("chat.sealed.clearWhy"));
        match (clear, self.edited.clone()) {
            (Some(clear), Some(edited)) => Some(format!("{clear}\n{edited}")),
            (clear, edited) => clear.or(edited),
        }
    }
}

/// An ephemeral message, ready to draw. Its text is drawn as a message's.
pub struct EphRow {
    pub m: MsgRow,
    /// The server it came from.
    pub server: Key,
    /// Its time left, `m:ss` or `h:mm:ss`.
    pub left: String,
    pub files: Vec<EphFileRow>,
    /// Ours: how it went out.
    pub status: Option<String>,
    pub failed: Option<String>,
    pub sending: bool,
    pub sig: u64,
}

#[derive(Clone)]
pub struct EphFileRow {
    pub name: String,
    pub size: u64,
    pub got: u64,
    pub data: Option<std::sync::Arc<Vec<u8>>>,
    pub error: Option<String>,
    /// A spoiler not uncovered yet.
    pub covered: bool,
    /// A picture that came: drawn small, its size in its file.
    pub picture: Option<(Pixels, u32, u32)>,
    /// A sound (or, `true`, a film) that came and can be played.
    pub film: Option<bool>,
    /// What it is played as ([`eph_key`]), and how that stands.
    pub key: String,
    pub played: Option<Played>,
}

/// How long the files of a message can be asked to be kept.
pub const KEEPS: [(u32, &str); 4] = [
    (0, "chat.file.keep.always"),
    (3600, "chat.eph.ttl.hour"),
    (86_400, "chat.eph.ttl.day"),
    (604_800, "chat.file.keep.week"),
];

/// What a file of an ephemeral message is played as. Its author too: an
/// id can be another's, taken again.
pub(super) fn eph_key(server: &str, author: &str, id: &str, file: usize) -> String {
    format!("{EPH_KEY}{server} {author} {id} {file}")
}

/// How such a key starts, as no message's does.
pub(super) const EPH_KEY: &str = "eph ";

/// How long an ephemeral message can be asked to be shown.
pub const EPH_TTLS: [(u32, &str); 4] = [
    (60, "chat.eph.ttl.minute"),
    (600, "chat.eph.ttl.tenMinutes"),
    (3600, "chat.eph.ttl.hour"),
    (86_400, "chat.eph.ttl.day"),
];

/// A mention being written: where the `@` is, what follows it, who fits.
pub struct Mention {
    pub at: usize,
    pub candidates: Vec<(String, String)>,
    pub index: usize,
}

/// How two names are told to be one (`nameKey` of the web client): case
/// and the space between words do not count. The web client also folds
/// the forms Unicode's NFKC does (full-width letters, ligatures); there is
/// no table for them in this program.
pub fn name_key(name: &str) -> String {
    name.to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The keys, of those that are known by name, whose name another of them
/// bears as well (`sharedNames`): members and people who left, a member
/// by their present name. A name is not bound to a key, so where two
/// are one, each is shown with the start of its key.
pub fn shared_names<'a>(people: impl IntoIterator<Item = (&'a str, &'a str)>) -> HashSet<String> {
    let mut by_name: HashMap<String, Vec<&str>> = HashMap::new();
    // One name for a key: the last given.
    let mut named: HashMap<&str, &str> = HashMap::new();
    for (id, name) in people {
        named.insert(id, name);
    }
    for (id, name) in named {
        by_name.entry(name_key(name)).or_default().push(id);
    }
    by_name
        .into_values()
        .filter(|ids| ids.len() > 1)
        .flatten()
        .map(str::to_owned)
        .collect()
}

/// The start of a key as it stands beside a name: `abcd·efgh`.
pub fn short_id(id: &str) -> String {
    let mut chars = id.chars();
    let head: String = chars.by_ref().take(4).collect();
    let tail: String = chars.take(4).collect();
    format!("{head}·{tail}")
}

/// What the chat keeps besides its rows: where the list is scrolled, whom
/// of `@everyone` and `@here` was picked from the list, and which of the
/// panels that fold away in a narrow window is open.
#[derive(Default)]
pub struct More {
    /// The list is scrolled 64 points or more away from its end.
    pub away: bool,
    /// The rows were made for a conversation that is sealed, in which what
    /// came in the clear is marked.
    pub rows_sealed: Cell<bool>,
    /// Where the list's room ends, in window points.
    pub foot: f32,
    /// `@everyone` / `@here` were picked from the list for what is being
    /// written (`Pick.group`): typing the word does not count.
    pub picked_all: bool,
    pub picked_here: bool,
    /// When a bot's button was last pressed (`ui/commands.rs`).
    pub pressed: Option<Instant>,
    /// Which panel lies over the window (`app.drawer`).
    pub drawer: Drawer,
    /// How wide the window was when it was last drawn, in points of the
    /// web's pixels; 0 before that.
    pub width: Cell<f32>,
    /// Which layout the window was last drawn in: 0 wide, 1 and 2 as
    /// much of it folded away as the width says.
    pub layout: Cell<u8>,
    /// The names that are shared, as of the members and former names
    /// whose hash is the first.
    pub shared: RefCell<(u64, Rc<HashSet<String>>)>,
    /// What an ephemeral message that was sent held, until it is known
    /// to have gone: text, files and the channel, by its id.
    pub eph_sent: Vec<EphSent>,
    /// A file of a message that is being played, and how it stands.
    pub played: HashMap<String, Played>,
    /// The list of how long an ephemeral message is shown for is open.
    pub ttl_open: bool,
    /// How long the files of the next message are kept, in seconds; 0 for
    /// good. And whether the list of choices is open.
    pub keep: u32,
    pub keep_open: bool,
    /// Files being saved: the name they were asked to be saved under and
    /// the file of the list they are (`message:hash`).
    pub saving: Vec<(String, String)>,
    /// The GIFs that move: for each the frame it is at and when the next
    /// is due (Rune's clock), and when the wake asked for them is due.
    pub anim: HashMap<crate::fetch::Wanted, (usize, f64)>,
    pub anim_due: f64,
    /// That a GIF that moves was said so, once, to the trace.
    pub anim_said: bool,
}

/// What an ephemeral message held when it was sent: its id, channel, text
/// and files with their sizes.
pub type EphSent = (String, String, String, Vec<(crate::net::EphPick, u64)>);

/// A panel that lies over the window where it is narrow.
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Drawer {
    #[default]
    None,
    /// The rail and the sidebar.
    Nav,
    /// The members.
    Members,
}

/// What became of a request to play a file in the chat.
#[derive(Clone, PartialEq, Debug)]
pub enum Played {
    /// Fetched and checked, then decoded.
    Checking,
    /// Being played, held or at its end (`ui/film.rs`).
    Now(Box<super::film::Now>),
    /// Could not be played: why.
    Failed(String),
}

/// Why a file chosen to be sent is refused before it is tried, in words:
/// it is empty, or larger than the server takes (the web client's two
/// sentences).
fn file_refusal(path: &std::path::Path, name: &str, most: u64) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.is_file() && meta.len() == 0 {
        return Some(tp("chat.file.empty", &[("name", &cut(name, 80))]));
    }
    (meta.len() > most).then(|| {
        tp(
            "chat.file.tooLarge",
            &[("name", &cut(name, 80)), ("size", &size(most))],
        )
    })
}

impl Client {
    /// Opens or closes the panel that lies over a narrow window.
    pub(super) fn set_drawer(&mut self, drawer: Drawer) {
        if self.more.drawer != drawer {
            self.trace(|| {
                format!(
                    "drawer {}",
                    match drawer {
                        Drawer::None => "none",
                        Drawer::Nav => "nav",
                        Drawer::Members => "members",
                    }
                )
            });
            self.more.drawer = drawer;
        }
    }
}

/// The widths below which the web client's layout folds: the members
/// become a panel over the window, and then the navigation does too.
pub const NARROW_MEMBERS: f32 = 1040.0;
pub const NARROW_NAV: f32 = 760.0;

/// The author, time and day of the message before, to group by.
type Group<'a> = (&'a str, i64, Option<(i32, u32)>);

/// The most mentions picked that are kept for a server.
const MAX_PICKS: usize = 64;

/// `text` with each `@name` that was picked made the token of whom was
/// picked, the longest names first (so `@Ann` does not take the start of
/// `@Anna`). Names that were not picked stay as they are.
fn mentioned(text: &str, picks: &[(String, String)]) -> String {
    let mut picks: Vec<&(String, String)> = picks.iter().filter(|(n, _)| !n.is_empty()).collect();
    picks.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
    let mut out = text.to_owned();
    for (name, id) in picks {
        let label = format!("@{name}");
        if out.contains(&label) {
            out = out.replace(&label, &format!("<@{id}>"));
        }
    }
    out
}

/// The key of the room the messages scroll in, and of the line to write in.
const LIST: &str = "chat-scroll";
const COMPOSER: &str = "chat-composer";

/// Messages of one author closer than this are one group.
const GROUP_MS: i64 = 5 * 60 * 1000;
/// Names and quotes asked for are remembered up to this many for a server;
/// beyond that no more are asked for, whatever it goes on sending.
const ASKED_MOST: usize = 5000;
/// A message jumped to stays marked this long once its row is there, and is
/// waited for this long at most.
const MARK: Duration = Duration::from_millis(2500);
const MARK_WAIT: Duration = Duration::from_secs(30);
/// How far from the end of the list a reader is scrolled away from the
/// newest message (`Chat.svelte`: 64 pixels).
const AWAY: f32 = 64.0;
/// The GIFs that move at once in the list of messages, besides the one
/// in the viewer.
const ANIMATED: usize = 8;
/// How long after a read mark was told the next one waits.
const READ_EVERY: Duration = Duration::from_secs(1);
/// A message longer than this is folded until it is asked for.
const LONG_CHARS: usize = 1200;
const LONG_LINES: usize = 16;

/// Messages as parsed, by a key and the text that was parsed: a rebuild
/// parses only what is new or changed, not every message again. What a
/// rebuild did not ask for is forgotten, so it holds no more than the rows.
#[derive(Default)]
pub struct Parsed {
    kept: HashMap<String, (String, Rc<Vec<Block>>)>,
    used: HashMap<String, (String, Rc<Vec<Block>>)>,
    /// How many texts were parsed, for the tests.
    #[cfg(test)]
    parses: usize,
}

impl Parsed {
    pub fn get(&mut self, key: &str, text: &str) -> Rc<Vec<Block>> {
        if let Some((t, blocks)) = self.used.get(key)
            && t == text
        {
            return blocks.clone();
        }
        // What was kept is moved over as it is, key and text: a rebuild
        // copies neither for a message that did not change.
        let (key, entry) = match self.kept.remove_entry(key) {
            Some((key, entry)) if entry.0 == text => (key, entry),
            other => {
                #[cfg(test)]
                {
                    self.parses += 1;
                }
                (
                    other.map_or_else(|| key.to_owned(), |(key, _)| key),
                    (text.to_owned(), Rc::new(markup::parse(text))),
                )
            }
        };
        let blocks = entry.1.clone();
        self.used.insert(key, entry);
        blocks
    }

    /// How many texts are kept.
    pub fn len(&self) -> usize {
        self.kept.len() + self.used.len()
    }

    /// A rebuild is done: what it did not ask for goes.
    pub fn done(&mut self) {
        self.kept = std::mem::take(&mut self.used);
    }
}

/// The text of a long message as it is shown until it is opened: its first
/// lines, cut; and whether it is long at all.
fn shortened(content: String, expanded: bool) -> (String, bool) {
    let long = content.chars().count() > LONG_CHARS || content.lines().count() > LONG_LINES;
    if long && !expanded {
        let short: String = content
            .lines()
            .take(LONG_LINES)
            .collect::<Vec<_>>()
            .join("\n");
        (cut(&short, LONG_CHARS), true)
    } else {
        (content, long)
    }
}

/// What a chip shows: the server's count and whether one reacted so oneself,
/// until who reacted was checked; then those who signed, as the web client
/// counts them (`chip`), and no chip where nobody signed.
fn chip_count(n: u32, me: bool, by: Option<&[String]>, me_id: &str) -> Option<(u32, bool)> {
    match by {
        None => Some((n, me)),
        Some([]) => None,
        Some(by) => Some((
            u32::try_from(by.len()).unwrap_or(u32::MAX),
            by.iter().any(|u| u == me_id),
        )),
    }
}

/// For the tooltip of a reaction (`reactedBy` of `Chat.svelte`): who gave
/// it, the first [`super::reacted::NAMES`] by name and the rest counted,
/// or that the count is still the server's word. `by` is who signed such
/// a reaction, where the message was asked about.
fn reacted_by(by: Option<&[String]>, name_of: &dyn Fn(&str) -> String) -> String {
    use super::reacted::NAMES;
    let by = by.unwrap_or_default();
    if by.is_empty() {
        return t("chat.reactionUnchecked");
    }
    let names = by
        .iter()
        .take(NAMES)
        .map(|user| name_of(user))
        .collect::<Vec<_>>()
        .join(", ");
    match by.len().saturating_sub(NAMES) {
        0 => names,
        more => tn(
            "chat.reactionMore",
            i64::try_from(more).unwrap_or(i64::MAX),
            &[("names", &names)],
        ),
    }
}

/// From how many characters short of the longest a message may be the
/// line says how many are left (`Chat.svelte`).
const NEAR_LIMIT: usize = 400;

/// How many characters are left to write, once that is worth saying.
fn chars_left(written: usize, limit: usize) -> Option<usize> {
    (written.saturating_add(NEAR_LIMIT) > limit).then(|| limit.saturating_sub(written))
}

/// Files taken from one paste, what a pasted picture is called (as a
/// browser calls it), how long one is kept to be sent from, and how many
/// kept ones are looked at when the old ones are cleared away.
const MAX_PASTED: usize = 20;
const PASTED_NAME: &str = "image.png";
const PASTED_FOR: Duration = Duration::from_secs(24 * 60 * 60);
const PASTED_LOOKED_AT: usize = 256;

/// Writes a picture pasted from the clipboard where it can be sent from
/// like any file: `dir/<id>/image.png`. Those pasted more than a day ago
/// went with their message or never will, and are cleared away.
fn keep_pasted(
    dir: &std::path::Path,
    png: &[u8],
    now: std::time::SystemTime,
) -> std::io::Result<std::path::PathBuf> {
    std::fs::create_dir_all(dir)?;
    for entry in std::fs::read_dir(dir)?.flatten().take(PASTED_LOOKED_AT) {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|at| now.duration_since(at).is_ok_and(|age| age > PASTED_FOR));
        if old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
    let id: String = schatter_core::new_id()
        .map_err(|_| std::io::Error::other("no name for the picture"))?
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let own = dir.join(id);
    std::fs::create_dir(&own)?;
    let path = own.join(PASTED_NAME);
    std::fs::write(&path, png)?;
    Ok(path)
}

/// Whether a message at `at` is too long after the one at `before` to stand
/// in its group. The times are a server's: any two of them can be told apart.
fn apart(before: i64, at: i64) -> bool {
    at.saturating_sub(before) > GROUP_MS
}

/// Whether a message starts a group of its own, with its author's face and
/// name: after another author, after a pause, and (unlike the web, where a
/// reply inside a group shows no name) whenever it replies, so that who
/// replied is never left to be guessed.
fn starts_group(last: Option<(&str, i64)>, author: &str, at: i64, replies: bool) -> bool {
    replies || last.is_none_or(|(a, before)| a != author || apart(before, at))
}

/// Notes `ids` as asked for, and says whether to ask: not once `asked`
/// is full, so that it has an end.
fn ask_once(asked: &mut std::collections::HashSet<String>, ids: &[String]) -> bool {
    if asked.len() >= ASKED_MOST {
        return false;
    }
    asked.extend(ids.iter().cloned());
    true
}

/// A number for a text: the same text, the same number.
fn text_sig(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// What of `rows` stands as it is when `messages` are the ones the rows
/// were made of, with more after them and perhaps without the oldest (a
/// channel that is full lets one go for each that comes): from which row
/// on, and how many of `messages` the rows are then of. The row of the
/// first message is not among them: what stands before it, and whether it
/// leads its group, changes when the ones before it go. `None` where the
/// rows are of anything else (older messages came, one in between went,
/// one is still on its way, an ephemeral one stands among them, newer
/// ones are missing): then all are made anew.
fn kept_rows(rows: &[Row], messages: &[Message]) -> Option<(usize, usize)> {
    let first = &messages.first()?.id;
    let mut from = None;
    let mut of = 0usize;
    for (at, row) in rows.iter().enumerate() {
        match row {
            Row::Msg(m) if m.pending || m.failed.is_some() => return None,
            Row::Msg(m) if from.is_none() => {
                if m.id == *first {
                    from = Some(at + 1);
                    of = 1;
                }
            }
            Row::Msg(_) => of += 1,
            Row::Eph(_) | Row::Newer { .. } => return None,
            // Several messages in one row: it has no place to begin inside it.
            Row::Closed { id, .. } if from.is_none() && id == first => return None,
            Row::Closed { n, .. } if from.is_some() => of += n,
            Row::Closed { .. } => {}
            Row::Begin { .. } | Row::Happened { .. } => {}
            Row::Older { .. } | Row::Edge(_) | Row::Day(_) => {}
        }
    }
    // Nothing stands after the last message that a new one would have to
    // come before, and that message is where it was in the log.
    let Some(Row::Msg(last)) = rows.last() else {
        return None;
    };
    let same = messages.get(of.checked_sub(1)?).map(|m| &m.id) == Some(&last.id);
    // Nothing new and nothing gone is no reason to be here.
    (same && of < messages.len()).then_some((from?, of))
}

/// Whether the messages of an encrypted channel after the first `of` leave
/// every line where it stands ([`Row::Happened`]): each is read and no older
/// than the one before it, by its key and by its time. What else moves a line,
/// or opens a message, comes with news of its own, and then all rows are made.
/// That costs 7 to 8 ms for 2000 messages and 200 lines, this way 0.5 ms
/// (`a_message_that_comes_costs_this_much`).
fn keep_lines(messages: &[Message], of: usize) -> bool {
    let read = |m: &Message| m.verified && m.seal == Seal::Open && m.epoch.is_some();
    let Some(new) = of.checked_sub(1).and_then(|at| messages.get(at..)) else {
        return false;
    };
    new.iter().all(read)
        && new
            .windows(2)
            .all(|m| m[0].epoch <= m[1].epoch && m[0].at <= m[1].at)
}

/// Stands for the keys of `rows` (`Client::row_key`): the same number, the
/// same keys. A key is made of the kind of row and its message, which a
/// row's `sig` covers; a day's is its place or the message after it.
fn rows_version(rows: &[Row]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for row in rows {
        let of = |key: &str| text_sig(key);
        match row {
            Row::Begin { .. } => (1u8, 0),
            Row::Happened { key, .. } => (6, of(key)),
            Row::Closed { id, .. } => (7, of(id)),
            Row::Older { .. } => (0u8, 0),
            Row::Edge(_) => (1, 0),
            Row::Day(_) => (2, 0),
            Row::Newer { .. } => (3, 0),
            Row::Msg(m) => (4, m.sig),
            Row::Eph(e) => (5, e.sig),
        }
        .hash(&mut h);
    }
    h.finish()
}

impl Client {
    /// The keys whose name another person here bears, kept until a name
    /// changes.
    pub(super) fn shared_of(&self, state: &schatter_core::State) -> Rc<HashSet<String>> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for m in state.members.values() {
            (&m.id, &m.name).hash(&mut h);
        }
        for (id, name) in state.former_names() {
            (id, name).hash(&mut h);
        }
        let stamp = h.finish();
        let mut kept = self.more.shared.borrow_mut();
        if kept.0 != stamp {
            let people = state.former_names().chain(
                state
                    .members
                    .values()
                    .map(|m| (m.id.as_str(), m.name.as_str())),
            );
            *kept = (stamp, Rc::new(shared_names(people)));
            if !kept.1.is_empty() {
                self.trace(|| format!("namesakes {}", kept.1.len()));
            }
        }
        kept.1.clone()
    }

    /// Opens a channel or conversation of the server looked at.
    pub(super) fn open_channel(&mut self, channel: String, tx: &mut Tx) {
        // Only a channel written in: a voice channel where the server
        // lists `voice_text` (`hasChat`).
        let unwritten = self
            .active_server()
            .and_then(|s| s.state.as_ref())
            .is_some_and(|st| {
                st.channel(&channel)
                    .is_some_and(|c| !super::has_chat(st, c))
            });
        if unwritten {
            return;
        }
        self.menu = None;
        // A channel chosen from the panel of a narrow window closes it.
        self.set_drawer(Drawer::None);
        // A conversation shows in the direct messages, a channel in its
        // server's view.
        self.dm_view = self
            .active_server()
            .is_some_and(|s| s.dm_peer(&channel).is_some());
        // The one already open: nothing is left and nothing loaded, or a
        // draft would be put over what is being edited there.
        if self
            .active
            .as_ref()
            .zip(self.rows_for.as_ref())
            .is_some_and(|(key, (k, c))| k == key && *c == channel)
        {
            self.composer.focused = true;
            return;
        }
        self.stash_draft(tx);
        if let Some(key) = self.active.clone()
            && let Some(s) = self.server_mut(&key)
        {
            s.enc.picked();
        }
        self.select(channel, tx);
        self.load_draft(tx);
        self.composer.focused = true;
    }

    pub(super) fn select(&mut self, channel: String, tx: &mut Tx) {
        let Some(key) = self.active.clone() else {
            return;
        };
        let Some(s) = self.server_mut(&key) else {
            return;
        };
        // Its log is kept, and of the others those opened longest ago go
        // (the core's `MAX_LOGS`, the web client's `LOGS_MAX`).
        if let Some(st) = s.state.as_mut() {
            st.use_log(&channel);
        }
        let loaded = s
            .state
            .as_ref()
            .and_then(|st| st.log(&channel))
            .is_some_and(|log| log.loaded);
        let switched = s.selected.as_ref() != Some(&channel);
        // Of an encrypted one the history comes once the device is in it, and
        // is asked for again by whatever says so (`enc_looked_at`): once at
        // a time.
        let mut ask = !loaded && s.readable(&channel);
        if schatter_proto::is_enc_channel(&channel) {
            let name = s.state.as_ref().and_then(|st| st.channel(&channel));
            match name.map(|c| c.name.clone()) {
                Some(name) => s.enc.open_name = name,
                None if switched => s.enc.open_name.clear(),
                None => {}
            }
            let first = format!("first:{channel}:");
            let asked = |(p, since): &(String, Instant)| {
                *p == first && since.elapsed() < Duration::from_secs(5)
            };
            ask &= !s.paging.as_ref().is_some_and(asked);
            if ask {
                s.paging = Some((first, Instant::now()));
            }
        }
        s.selected = Some(channel.clone());
        // The direct messages follow the conversation in view; a channel
        // of the server's own is the one to come back to from there.
        if s.dm_peer(&channel).is_some() {
            self.dm_view = true;
            self.last_dm = Some((key.clone(), channel.clone()));
        } else if let Some(s) = self.server_mut(&key) {
            s.last_text = Some(channel.clone());
        }
        if switched {
            self.trace(|| format!("channel {channel}"));
        }
        if ask {
            self.send(Cmd::Request {
                server: key.clone(),
                request: Request::History {
                    channel: channel.clone(),
                    before: None,
                    after: None,
                    around: None,
                    limit: Some(50),
                },
            });
        }
        if switched || self.rows_for.as_ref() != Some(&(key.clone(), channel.clone())) {
            if switched {
                self.eph_off(tx);
            }
            // The rows of the channel that is left are let go of.
            self.hand_back_in = 3;
            self.rows = Rc::new(Vec::new());
            // The list of another channel begins at its foot.
            tx.scroll_to_bottom_instant(LIST);
            self.more.away = false;
            self.more.picked_all = false;
            self.more.picked_here = false;
            self.replying = None;
            self.editing = None;
            self.mention = None;
            self.rows_for = Some((key, channel));
        }
        self.rebuild();
    }

    /// A file was asked to be saved (`Download`): it is "Checking…" on its
    /// tile until it is there.
    pub(super) fn saving(&mut self, name: String, at: String) {
        if self.more.saving.len() >= 16 {
            self.more.saving.remove(0);
        }
        self.more.played.remove(&at);
        self.more.saving.push((name, at));
        self.rebuild();
    }

    /// A save ended: its tile says so if it failed, in words, under it.
    pub(super) fn saved(&mut self, name: &str, error: Option<String>) {
        let at = self
            .more
            .saving
            .iter()
            .position(|(n, _)| n == name)
            .map(|i| self.more.saving.remove(i).1);
        match (error, at) {
            (None, _) => {
                self.say_info(tp("native.saved", &[("name", &cut(name, 100))]));
            }
            (Some(e), Some(at)) => {
                let words = if e.starts_with("the server answered")
                    || e.starts_with("the file is not")
                    || e.starts_with("too many")
                {
                    t("native.file.failedFetch")
                } else {
                    cut(&e, 200)
                };
                if self.more.played.len() >= 32 {
                    self.more.played.clear();
                }
                self.more.played.insert(at, Played::Failed(words));
            }
            (Some(e), None) => self.say_notice(format!("{}: {e}", cut(name, 100))),
        }
        self.rebuild();
    }

    /// How a sound file of a message stands, as the net says: it is
    /// fetched, plays, ends or does not play.
    pub(super) fn file_play(&mut self, id: String, how: crate::net::Playing) {
        use crate::net::Playing;
        self.trace(|| {
            format!(
                "play {}",
                match &how {
                    Playing::Checking => "checking".to_owned(),
                    Playing::Sounding => "playing".to_owned(),
                    Playing::Done => "done".to_owned(),
                    Playing::Failed(why) => format!("failed {why}"),
                }
            )
        });
        match how {
            Playing::Done => {
                self.more.played.remove(&id);
            }
            // Only ever what was asked for, a few at a time
            // (`schatter_audio::FILES`), beside what plays: the map holds a
            // handful, and words of what failed make room first.
            Playing::Checking => {
                if self.more.played.len() >= 32 {
                    self.more
                        .played
                        .retain(|_, p| !matches!(p, Played::Failed(_)));
                }
                self.more.played.insert(id, Played::Checking);
            }
            // The player says how it stands from here on (`player_sync`). It
            // may have said so before `Checking` was read here, which then
            // stands over it: a file that is in memory starts at once. So
            // it is asked again, now that nothing older can follow; one
            // that was stopped meanwhile is no longer on its way.
            Playing::Sounding => {
                if self.players.of(&id).is_none()
                    && self.more.played.get(&id) == Some(&Played::Checking)
                {
                    self.more.played.remove(&id);
                    self.rebuild();
                }
                self.player_sync();
                return;
            }
            Playing::Failed(why) => {
                if self.more.played.len() >= 32 {
                    self.more.played.clear();
                }
                let words = match why.as_str() {
                    "not now" => t("native.film.notNow"),
                    "too large" => t("native.file.failedLarge"),
                    "too long" => t("native.file.failedLong"),
                    "not a sound" | "no sound in it" => t("native.file.failedSound"),
                    w if w.starts_with("a kind of sound") => t("native.file.failedSound"),
                    _ => t("native.file.failedFetch"),
                };
                self.more.played.insert(id, Played::Failed(words));
            }
        }
        self.rebuild();
    }

    /// The timer button, or the end of the mode: the other kind of message
    /// is written. What waited for the one kind is let go of, and what was
    /// being uploaded stops (`toggleEph`).
    pub(super) fn toggle_eph(&mut self) {
        self.eph = !self.eph;
        self.eph_picks.clear();
        self.replying = None;
        self.more.ttl_open = false;
        let gone: Vec<u64> = self
            .attachments
            .iter()
            .filter(|a| a.dir.is_none())
            .map(|a| a.local)
            .collect();
        for local in gone {
            self.attachments.retain(|a| a.local != local);
            self.send(Cmd::CancelUpload(local));
        }
        self.composer.focused = true;
    }

    /// Writing ephemerally ends other than by its own switch: what was
    /// written goes with it, or it would be sent as a message to be kept.
    pub(super) fn eph_off(&mut self, _tx: &mut Tx) {
        if std::mem::take(&mut self.eph) {
            self.composer.replace_text("");
        }
        self.eph_picks.clear();
    }

    /// The draft of the channel left is kept; the one of the channel come
    /// to is put back. What is written ephemerally is no draft.
    pub(super) fn stash_draft(&mut self, _tx: &mut Tx) {
        let text = self.composer.text.clone();
        if self.editing.is_some() || self.eph {
            return;
        }
        if let Some((key, channel)) = self.rows_for.clone()
            && let Some(s) = self.server_mut(&key)
        {
            if text.is_empty() {
                s.drafts.remove(&channel);
            } else if s.drafts.len() < 200 || s.drafts.contains_key(&channel) {
                s.drafts.insert(channel, text);
            }
        }
    }

    pub(super) fn load_draft(&mut self, _tx: &mut Tx) {
        let draft = self
            .active_server()
            .and_then(|s| s.selected.as_ref().and_then(|c| s.drafts.get(c)).cloned())
            .unwrap_or_default();
        self.composer.replace_text(draft);
    }

    pub(super) fn next_channel(&mut self, tx: &mut Tx) {
        let Some(s) = self.active_server() else {
            return;
        };
        let Some(state) = &s.state else { return };
        let ids: Vec<String> = state
            .channels_of(ChannelKind::Text)
            .map(|c| c.id.clone())
            .collect();
        let at = ids.iter().position(|id| Some(id) == s.selected.as_ref());
        if let Some(next) = ids.get(at.map_or(0, |at| (at + 1) % ids.len().max(1))) {
            self.open_channel(next.clone(), tx);
        }
    }

    /// What is on screen is read: the server keeps that for the other
    /// devices of this person.
    pub(super) fn mark_read(&mut self) {
        let Some((key, channel)) = self.rows_for.clone() else {
            return;
        };
        // Only what is shown: a channel kept open behind the direct
        // messages is not looked at.
        if !self.in_view(&key, &channel) {
            return;
        }
        let Some(s) = self.server(&key) else {
            return;
        };
        let newer_missing = s.newer_missing(&channel);
        let newest = s
            .state
            .as_ref()
            .and_then(|st| st.log(&channel))
            .and_then(|l| l.messages.last())
            .map(|m| m.seq);
        self.read_up_to(&key, &channel, newest, !newer_missing);
    }

    /// Channel `channel` of server `key` is read to its end, from its
    /// menu: what is there, whether it was ever opened or not.
    pub(super) fn channel_read(&mut self, key: &str, channel: &str) {
        let Some(s) = self.server(key) else {
            return;
        };
        let last = s.state.as_ref().and_then(|st| {
            st.channels
                .iter()
                .find(|c| c.id == channel)
                .map(|c| c.last_seq)
                .or_else(|| {
                    st.dms
                        .iter()
                        .find(|d| d.channel == channel)
                        .and_then(|_| st.log(channel)?.messages.last().map(|m| m.seq))
                })
        });
        self.trace(|| format!("read {channel}"));
        self.read_up_to(key, channel, last.filter(|&l| l > 0), true);
    }

    /// Marks channel `channel` of server `key` read up to `newest` (with
    /// nothing written, only its marks go), and tells the server where it
    /// keeps that and `tell` allows.
    fn read_up_to(&mut self, key: &str, channel: &str, newest: Option<i64>, tell: bool) {
        let key = key.to_owned();
        let channel = channel.to_owned();
        self.inbox.channel_read(&key, &channel);
        let store = self.store.clone();
        let Some(s) = self.server_mut(&key) else {
            return;
        };
        s.eph_unseen.remove(&channel);
        s.dm_mentions.remove(&channel);
        s.enc.was_read(&channel);
        let has_read = s.has("read");
        let Some(state) = &mut s.state else { return };
        let mut send = false;
        if let Some(c) = state.channels.iter_mut().find(|c| c.id == channel) {
            c.mentions = 0;
            if let Some(newest) = newest
                && c.read_seq.is_none_or(|r| r < newest)
            {
                c.read_seq = Some(newest);
                send = true;
            }
        }
        let Some(newest) = newest else {
            return;
        };
        if let Some(d) = state.dms.iter_mut().find(|d| d.channel == channel)
            && d.read_seq.is_none_or(|r| r < newest)
        {
            d.read_seq = Some(newest);
            send = true;
        }
        // A server that keeps no position of its own: kept here, or every
        // channel would be unread after each start (`readmarks.rs`).
        if send && !has_read {
            let marks = crate::readmarks::positions(&state.channels);
            let _ = store.save_read_marks(&state.server.id, &marks);
        }
        if send && has_read && tell {
            // A mark for another channel that still waits goes first.
            if self
                .read_owed
                .as_ref()
                .is_some_and(|(k, c, _)| (k, c) != (&key, &channel))
            {
                self.read_told = None;
                self.tell_read();
            }
            self.read_owed = Some((key, channel, newest));
            self.tell_read();
        }
    }

    /// Tells the server how far the channel is read, once a second at
    /// most ([`READ_EVERY`]): a mark that comes sooner waits, and the
    /// newest one is told when the second is over (`Client::second`). In a
    /// busy channel every message moves the mark; told each time, the
    /// server refuses most of them (it takes eight requests of this kind a
    /// second), and each refusal came back as an error to show.
    pub(super) fn tell_read(&mut self) {
        if self.read_told.is_some_and(|at| at.elapsed() < READ_EVERY) {
            return;
        }
        if let Some((server, channel, seq)) = self.read_owed.take() {
            self.read_told = Some(Instant::now());
            self.send(Cmd::Request {
                server,
                request: Request::Read { channel, seq },
            });
        }
    }

    /// Makes the rows of the channel on screen anew. A row keeps its key
    /// (its message), so whoever reads further up stays where they are; and
    /// where nothing changed, the rows stay the ones they were.
    pub(super) fn rebuild(&mut self) {
        self.rebuild_from(false);
    }

    /// As [`Client::rebuild`], after messages that came at the end of the
    /// channel on screen and nothing else: only their rows are made. In a
    /// busy channel that is one row for each message, not two thousand.
    pub(super) fn rebuild_appended(&mut self) {
        self.rebuild_from(true);
    }

    fn rebuild_from(&mut self, appended: bool) {
        let began = Instant::now();
        // Not while a picture came that the rows do not show yet; and all
        // of them once in a while, so that what was parsed of messages
        // long gone is let go of: it is kept while only the newest rows
        // are made, and a channel that never rests would keep it for good.
        let appended =
            appended && !self.rows_stale && self.parsed.borrow().len() <= 2 * self.rows.len() + 64;
        let (rows, whole) = self.make_rows(appended);
        if whole {
            // What was parsed and not asked for goes. Not after the newest
            // rows alone were made: the others were not asked for.
            self.parsed.borrow_mut().done();
            self.rows_stale = false;
        }
        // The tests (a debug build with `--trace`) make all of them as
        // well and compare: the rows kept are the rows that would have
        // been made.
        #[cfg(debug_assertions)]
        if !whole && self.trace {
            let (all, _) = self.make_rows(false);
            assert_eq!(rows.len(), all.len(), "as many rows kept as made");
            for (kept, made) in rows.iter().zip(&all) {
                let differs = match (kept, made) {
                    // One on its way says the time it is drawn at; a
                    // reply keeps what it quotes when that went from the
                    // log, where a row made anew has to ask for it; and a
                    // picture that did not come is asked for again a
                    // minute later, by a row made anew.
                    (Row::Msg(k), Row::Msg(m)) => {
                        k.sig != m.sig
                            && !(k.pending
                                || k.failed.is_some()
                                || k.quote.is_some()
                                || k.files.iter().any(|f| f.failed))
                    }
                    // A day's name changes at midnight.
                    (Row::Day(_), Row::Day(_)) => false,
                    _ => kept != made,
                };
                if differs {
                    let name = |row: &Row| match row {
                        Row::Msg(m) => format!("message {} head={}", m.id, m.head),
                        Row::Day(day) => format!("day {day}"),
                        Row::Older { before } => format!("older {before}"),
                        Row::Edge(_) | Row::Begin { .. } => "edge".to_owned(),
                        Row::Happened { words, .. } => format!("happened {words}"),
                        Row::Closed { n, .. } => format!("closed {n}"),
                        Row::Eph(_) => "ephemeral".to_owned(),
                        Row::Newer { after } => format!("newer {after}"),
                    };
                    panic!(
                        "a row kept is not the row a rebuild makes: {} / {}",
                        name(kept),
                        name(made)
                    );
                }
            }
        }
        super::COUNTS.rebuild(began.elapsed(), whole);
        if *self.rows != rows {
            self.rows = Rc::new(rows);
        }
        // What is on screen while the window is in front is read.
        if self.dialog.is_none() && self.window_active {
            self.mark_read();
        }
    }

    /// The rows of the channel on screen, and whether all of them were
    /// made: with `appended`, those there are stay where only messages
    /// were added after them ([`kept_rows`]).
    fn make_rows(&mut self, appended: bool) -> (Vec<Row>, bool) {
        let mut rows = Vec::new();
        let Some((key, channel)) = self.rows_for.clone() else {
            return (rows, true);
        };
        let me = self.me_on(&key);
        let Some(s) = self.server(&key) else {
            return (rows, true);
        };
        let Some(state) = &s.state else {
            return (rows, true);
        };
        let Some(log) = state.log(&channel) else {
            return (rows, true);
        };
        let dm = s.dm_peer(&channel).is_some();
        let sealed = state.seals(&channel) == Some(true);
        let c = state.channel(&channel);
        let my_role = state.me.role;
        let acl = s.has("acl");
        let can_write = s.writes_in(&channel);
        let encrypted = schatter_proto::is_enc_channel(&channel);
        let stands = s.standing(&channel);
        let can_react = s.has("react")
            && !s.timed_out()
            && (dm || c.is_some_and(|c| c.can("react")))
            && stands.as_ref().is_none_or(|s| s.writes);
        let can_reply = can_write && s.has("reply");
        let can_edit = can_write && s.has("edit");
        let manage = c.is_some_and(|c| c.can("manage_messages"));
        let has_mod = s.has("mod");
        let blocked = s.blocked.clone();
        let shared = self.shared_of(state);
        let marked = s.marked.as_ref().map(|(id, _)| id.clone());
        let newer = log
            .more_after
            .then(|| log.messages.last().map(|m| m.seq))
            .flatten();
        // The rows that stay ([`kept_rows`]): then a row is made for the
        // first message and for those after the ones the rows are of.
        let kept = appended
            .then(|| kept_rows(&self.rows, &log.messages))
            .flatten()
            .filter(|(_, of)| !encrypted || keep_lines(&log.messages, *of))
            .filter(|_| {
                // What came in the clear is marked from the moment the
                // conversation is sealed.
                self.more.rows_sealed.get() == sealed
                    && marked.is_none()
                    && !log.more_after
                    && !s.ephemeral.iter().any(|e| e.channel == channel)
            });
        self.more.rows_sealed.set(sealed);
        // What happened in it, each line before the message it came before.
        // (Where rows stay, so do the lines: see below for those at the top.)
        let happened = match &stands {
            Some(s) if kept.is_none() && s.is != super::encrypted::Is::Closed => {
                state.lines(&channel)
            }
            _ => Vec::new(),
        };
        let mut happened = happened
            .into_iter()
            .map(|l| {
                let words = super::encrypted::line_text(state, &l.what);
                let key = format!("{}-{:?}-{}", l.at, l.epoch, text_sig(&words));
                (l.after, Row::Happened { key, words })
            })
            .peekable();
        let mut closed: Option<(String, usize)> = None;
        // Something of an encrypted channel stands between a message and the one
        // before it: then it begins a group.
        let mut parted = false;
        if encrypted && !state.older(&channel) {
            let closed = stands
                .as_ref()
                .is_some_and(|s| s.is == super::encrypted::Is::Closed);
            if log.loaded && !closed {
                let e = state.encrypted(&channel);
                rows.push(Row::Begin {
                    alone: e.is_some_and(|e| e.keeper && e.readers.len() == 1),
                });
            }
        } else if log.more_before
            && let Some(oldest) = log.messages.first()
        {
            rows.push(Row::Older { before: oldest.seq });
        } else if log.loaded {
            let voice = c.is_some_and(|c| c.kind == ChannelKind::Voice);
            rows.push(Row::Edge(if sealed {
                t("chat.dm.sealed")
            } else if dm {
                format!("{} {}", t("chat.dm.notice"), s.clear_why(&channel))
            } else if state.is_guest() {
                // The channel may well begin earlier.
                t("native.guests.begins")
            } else {
                tp(
                    if voice {
                        "chat.startVoice"
                    } else {
                        "chat.start"
                    },
                    &[("name", &c.map(|c| cut(&c.name, 64)).unwrap_or_default())],
                )
            }));
        }
        // Those before the first message there is: gone with it where older ones
        // are missing, as of any other message that is not there.
        if let Some((from, _)) = kept.filter(|_| !log.more_before) {
            let top = self.rows[..from].iter();
            rows.extend(top.filter(|r| matches!(r, Row::Happened { .. })).cloned());
        }
        // Who the shown messages are from and mention, by name.
        let rank = |user: &str| state.members.get(user).map(|m| m.role);
        let mut wanted_previews: Vec<String> = Vec::new();
        let mut unknown: Vec<String> = Vec::new();
        let mut last: Option<Group<'_>> = None;
        let mut built: Vec<Row> = Vec::new();
        // Where the rows that stay go among the ones made: after the
        // first message's.
        let mut stay_at = None;
        let pending: Vec<Pending> = s
            .pending
            .iter()
            .filter(|p| p.channel == channel)
            .cloned()
            .collect();
        // The messages of the log as they are there, not copies of them.
        let all: Vec<(Cow<'_, Message>, Option<&Pending>)> = log
            .messages
            .iter()
            .enumerate()
            .filter(|(at, _)| kept.is_none_or(|(_, of)| *at == 0 || *at >= of))
            .map(|(_, m)| (Cow::Borrowed(m), None))
            .chain(pending.iter().map(|p| {
                (
                    Cow::Owned(pending_message(p, &channel, &me, sealed || encrypted)),
                    Some(p),
                )
            }))
            .collect();
        let now = Instant::now();
        let ephs: Vec<(i64, EphRow)> = s
            .ephemeral
            .iter()
            .filter(|e| e.channel == channel)
            .map(|e| (e.at, self.eph_row(&key, e, state, &me, now)))
            .collect();
        let mut ephs = ephs.into_iter().peekable();
        // What a message replies to, found by its id at once, not by a walk
        // through the log for every reply.
        // Made when the first reply asks, which in most rebuilds none does.
        let by_id: std::cell::OnceCell<HashMap<&str, &Message>> = std::cell::OnceCell::new();
        for (n, (m, pend)) in all.iter().enumerate() {
            let m: &Message = m;
            // After the first message come the rows that stay; the next
            // one made stands after the last message they are of.
            if n == 1
                && let Some((_, of)) = kept
            {
                stay_at = Some(built.len());
                last = of
                    .checked_sub(1)
                    .and_then(|at| log.messages.get(at))
                    .map(|m| (m.author.as_str(), m.at, time::day_key(m.at)));
            }
            if m.shut == Some(Shut::NoKey) {
                // One line stands for all of them in a row.
                if let Some((_, n)) = &mut closed {
                    *n += 1;
                    continue;
                }
                closed = Some((m.id.clone(), 1));
            } else if let Some((id, n)) = closed.take() {
                built.push(Row::Closed { id, n });
            }
            while happened.peek().is_some_and(|(after, _)| *after < m.seq) {
                if let Some((_, line)) = happened.next() {
                    built.push(line);
                    parted = true;
                }
            }
            // Ephemeral messages stand where they came, by the server's clock.
            while pend.is_none() && ephs.peek().is_some_and(|(at, _)| *at <= m.at) {
                if let Some((_, e)) = ephs.next() {
                    built.push(Row::Eph(Rc::new(e)));
                    last = None;
                }
            }
            let day = time::day_key(m.at);
            if last.is_none_or(|(_, _, d)| d != day) {
                built.push(Row::Day(time::day(m.at)));
                last = None;
            }
            if closed.is_some() {
                last = Some((&m.author, m.at, day));
                parted = true;
                continue;
            }
            let meta: Value = m
                .meta
                .as_deref()
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or(Value::Null);
            let replies = meta.get("re").and_then(Value::as_str).is_some();
            let head = std::mem::take(&mut parted)
                || starts_group(last.map(|(a, at, _)| (a, at)), &m.author, m.at, replies);
            last = Some((&m.author, m.at, day));
            if !state.members.contains_key(&m.author) && !s.asked_names.contains(&m.author) {
                unknown.push(m.author.clone());
            }
            let mine = m.author == me;
            let author_rank = rank(&m.author);
            let outranks = author_rank.is_none_or(|r| r < my_role);
            let can_delete = has_mod
                && pend.is_none()
                && (mine
                    || if acl {
                        manage
                            && (outranks
                                || (author_rank == Some(schatter_core::wire::Role::Member)
                                    && my_role == schatter_core::wire::Role::Member))
                    } else {
                        outranks
                    });
            // What it replies to.
            let quote = meta.get("re").and_then(Value::as_str).map(|re| {
                let found = by_id
                    .get_or_init(|| log.messages.iter().map(|m| (m.id.as_str(), m)).collect())
                    .get(re)
                    .map(|&o| Some(o.clone()))
                    .or_else(|| s.previews.get(re).cloned());
                let text = match found {
                    // What was not signed by whom it names is not quoted.
                    Some(Some(o)) if !o.verified => t("chat.preview.unsigned"),
                    Some(Some(o)) if o.seal == Seal::Shut => format!(
                        "{}: {}",
                        cut(&state.name_of(&o.author), 64),
                        super::encrypted::shut_text(o.shut)
                    ),
                    Some(Some(o)) => {
                        let blocks = self
                            .parsed
                            .borrow_mut()
                            .get(&format!("q:{}", o.id), &o.content);
                        let body = markup::preview_of(&blocks, &|id| state.name_of(id));
                        let body = if body.is_empty() && !o.files.is_empty() {
                            files_label(o.files.len(), &o.files[0].n)
                        } else {
                            body
                        };
                        format!(
                            "{}: {}",
                            cut(&state.name_of(&o.author), 64),
                            cut(&body, 140)
                        )
                    }
                    // To a guest one from before they came is not there.
                    Some(None) if state.is_guest() && !dm => t("chat.preview.unseen"),
                    Some(None) => t("chat.preview.deleted"),
                    None => {
                        if !s.asked_previews.contains(re) {
                            wanted_previews.push(re.to_owned());
                        }
                        "…".into()
                    }
                };
                Quote {
                    id: re.to_owned(),
                    text,
                }
            });
            let files = meta_files(&meta, m);
            let names: BTreeMap<String, String> = markup::mentions(&m.content)
                .into_iter()
                .take(50)
                .map(|id| {
                    let name = state.name_of(&id);
                    (id, cut(&name, 64))
                })
                .collect();
            let expanded = self.expanded.contains(&m.id);
            let (shown, long) = shortened(cut(&m.content, markup::MAX_TEXT), expanded);
            let face_hash = state
                .members
                .get(&m.author)
                .and_then(|mm| mm.avatar.clone());
            let revealed: Vec<String> = self
                .revealed
                .iter()
                .filter(|r| r.starts_with(&m.id))
                .cloned()
                .collect();
            let row = MsgRow {
                id: m.id.clone(),
                author: m.author.clone(),
                name: cut(&state.name_of(&m.author), 64),
                tag: shared.contains(&m.author).then(|| short_id(&m.author)),
                face: None,
                face_hash,
                head,
                time: time::clock(m.at),
                full: time::full(m.at),
                blocks: self.parsed.borrow_mut().get(&format!("m:{}", m.id), &shown),
                text: text_sig(&shown),
                verified: m.verified || pend.is_some(),
                clear: sealed && m.seal == Seal::Plain,
                shut: (m.seal == Seal::Shut).then(|| super::encrypted::shut_text(m.shut)),
                shut_why: m.shut.is_some(),
                waits: pend.is_some_and(|p| {
                    encrypted
                        && p.failed.is_none()
                        && (stands
                            .as_ref()
                            .is_none_or(|s| s.is != super::encrypted::Is::Open)
                            || p.at.elapsed() > super::SEND_WITHIN)
                }),
                edited: m
                    .edit
                    .as_ref()
                    .map(|e| tp("chat.editedAt", &[("time", &time::full(e.ts))])),
                pending: pend.is_some_and(|p| p.failed.is_none()),
                failed: pend.and_then(|p| p.failed.clone()),
                reactions: m
                    .reactions
                    .iter()
                    .take(schatter_core::state::MAX_REACTIONS)
                    .filter_map(|r| {
                        let by = s.reacted.of(&m.id, &r.e);
                        let (n, mine) = chip_count(r.n, r.me, by, &me)?;
                        // Whoever is named and is no member any more is
                        // asked for by name, like an author.
                        for user in by.unwrap_or_default().iter().take(super::reacted::NAMES) {
                            if !state.members.contains_key(user) && !s.asked_names.contains(user) {
                                unknown.push(user.clone());
                            }
                        }
                        let who = reacted_by(by, &|id| cut(&state.name_of(id), 32));
                        Some((cut(&r.e, 16), n, mine, who))
                    })
                    .collect(),
                reactions_checked: s.reacted.checked(&m.id),
                quote,
                files,
                ping: !mine && super::pings_in(m.ping, &meta, &me),
                marked: marked.as_deref() == Some(m.id.as_str()),
                editing: self.editing.as_deref() == Some(m.id.as_str()),
                mine,
                // What was not opened cannot be corrected here.
                can_edit: mine && can_edit && pend.is_none() && m.seal != Seal::Shut,
                can_delete,
                can_react: can_react && pend.is_none(),
                can_reply: can_reply && pend.is_none(),
                blocked: blocked.contains(&m.author)
                    && !self.revealed.contains(&format!("{}:blocked", m.id)),
                long,
                expanded,
                names,
                me: me.clone(),
                revealed,
                bot: state.is_bot(&m.author),
                cmds: if pend.is_none() {
                    state.commands_of(m)
                } else {
                    Vec::new()
                },
                can_say: can_write,
                game: if pend.is_none() {
                    self.row_game(&key, m, m.verified)
                } else {
                    None
                },
                sig: 0,
            };
            built.push(Row::Msg(Rc::new(row)));
        }
        if let Some((id, n)) = closed {
            built.push(Row::Closed { id, n });
        }
        built.extend(happened.map(|(_, line)| line));
        built.extend(ephs.map(|(_, e)| Row::Eph(Rc::new(e))));
        // The mark of a message jumped to fades from when its row is first
        // there, however long the server took to send it.
        if built.iter().any(|r| matches!(r, Row::Msg(m) if m.marked))
            && let Some((_, until)) = self.server_mut(&key).and_then(|s| s.marked.as_mut())
        {
            *until = (*until).min(Instant::now() + MARK);
        }
        // Names of authors no longer members, pictures and quotes that
        // are not here yet: asked for, a few at a time.
        if !unknown.is_empty() {
            unknown.sort();
            unknown.dedup();
            unknown.truncate(50);
            if self
                .server_mut(&key)
                .is_some_and(|s| ask_once(&mut s.asked_names, &unknown))
            {
                self.send(Cmd::Request {
                    server: key.clone(),
                    request: Request::MembersGet { ids: unknown },
                });
            }
        }
        if !wanted_previews.is_empty() && self.server(&key).is_some_and(|s| s.has("reply")) {
            wanted_previews.sort();
            wanted_previews.dedup();
            wanted_previews.truncate(50);
            if self
                .server_mut(&key)
                .is_some_and(|s| ask_once(&mut s.asked_previews, &wanted_previews))
            {
                self.send(Cmd::Request {
                    server: key.clone(),
                    request: Request::MessagesGet {
                        channel: channel.clone(),
                        ids: wanted_previews,
                    },
                });
            }
        }
        // Pictures: of authors, and of files. The newest first: where
        // there is no room for all, the rows at the bottom, which are on
        // screen when the channel is opened, have theirs.
        // A face is looked up once for each author, not for each row.
        let mut faces: HashMap<String, Option<Pixels>> = HashMap::new();
        let newest_first = self.newest_first();
        for (n, row) in built.iter_mut().enumerate().rev() {
            if kept.is_some() && stay_at.is_some_and(|at| n < at) {
                newest_first.as_they_are();
            }
            // The rows are this function's alone so far: changed where
            // they are, not copied.
            if let Row::Msg(m) = row
                && let Some(m) = Rc::get_mut(m)
            {
                if m.head {
                    m.face = match faces.get(&m.author) {
                        Some(face) => face.clone(),
                        None => {
                            let face = self.face(&key, &m.author);
                            faces.insert(m.author.clone(), face.clone());
                            face
                        }
                    };
                }
                for f in &mut m.files {
                    let at = format!("{}:{}", m.id, f.hash);
                    f.played = self.more.played.get(&at).cloned().or_else(|| {
                        // Being fetched to be saved: the same word as for a
                        // sound being fetched to be played.
                        self.more
                            .saving
                            .iter()
                            .any(|(_, k)| *k == at)
                            .then_some(Played::Checking)
                    });
                    // Not while one's own message waits for the server:
                    // it gives out a file only with a message it holds, so
                    // asked now, the thumbnail would not come, and would
                    // stay "not read" once the message is there.
                    if let Some(thumb) = &f.thumb
                        && !f.removed
                        && !m.pending
                    {
                        let wanted = Wanted::Thumb {
                            server: key.clone(),
                            hash: thumb.clone(),
                        };
                        f.picture = self.picture(wanted.clone());
                        f.failed = f.picture.is_none() && self.picture_failed(&wanted);
                    }
                }
                m.sig = m.signature();
            }
            if let Row::Eph(e) = row
                && let Some(e) = Rc::get_mut(e)
                && let Some(face) = self.face(&key, &e.m.author)
            {
                e.m.face = Some(face);
                e.sig = e.signature();
            }
        }
        if let Some((from, _)) = kept {
            let after = built.split_off(stay_at.unwrap_or(built.len()));
            rows.extend(built);
            rows.extend(self.rows.iter().skip(from).cloned());
            rows.extend(after);
        } else {
            rows.extend(built);
        }
        if let Some(after) = newer {
            rows.push(Row::Newer { after });
        }
        (rows, kept.is_none())
    }

    // ------------------------------------------------------- writing

    /// Enter in the line: sends what is written, or saves an edit. Says
    /// whether the line is to be emptied.
    pub(super) fn submit(&mut self, text: &str, tx: &mut Tx) -> bool {
        let Some((key, channel)) = self.rows_for.clone() else {
            return false;
        };
        // An encrypted channel that went or closed since the line was drawn:
        // what stands in it stays there.
        if schatter_proto::is_enc_channel(&channel)
            && !self.server(&key).is_some_and(|s| s.writes_in(&channel))
        {
            return false;
        }
        if let Some(id) = self.editing.clone() {
            let text = self.resolve_mentions(text.trim());
            if text.is_empty() {
                return false;
            }
            if let Some(s) = self.server_mut(&key) {
                s.enc.editing(&channel, &id, &text);
            }
            let meta = self
                .server(&key)
                .and_then(|s| s.state.as_ref())
                .and_then(|st| st.log(&channel))
                .and_then(|l| l.messages.iter().find(|m| m.id == id))
                .and_then(|m| m.meta.clone());
            self.send(Cmd::Edit {
                server: key,
                channel,
                id,
                text,
                meta,
            });
            // The line goes back to what stood in it before the edit, as
            // when an edit is given up: not emptied by the caller.
            self.stop_editing(tx);
            self.mention = None;
            return false;
        }
        if self.eph {
            return self.submit_eph(&key, &channel, text, tx);
        }
        let done: Vec<MetaFile> = self
            .attachments
            .iter()
            .filter(|a| a.server == key && a.channel == channel && a.dir.is_none())
            .filter_map(|a| match &a.progress {
                Progress::Done(f) => Some(MetaFile {
                    sp: a.spoiler,
                    ..f.clone()
                }),
                _ => None,
            })
            .collect();
        let waiting = self.attachments.iter().any(|a| {
            a.server == key
                && a.channel == channel
                && a.dir.is_none()
                && matches!(a.progress, Progress::Sending { .. })
        });
        if waiting {
            self.say_notice(t("chat.waitingFiles"));
            return false;
        }
        let text = self.resolve_mentions(text.trim());
        if text.is_empty() && done.is_empty() {
            return false;
        }
        if text.chars().count() > self.server(&key).map_or(0, |s| s.content_limit()) {
            self.say_notice(t("chat.message.tooLong"));
            return false;
        }
        let Some(s) = self.server(&key) else {
            return false;
        };
        let mut meta = serde_json::Map::new();
        if let Some((re, notify)) = &self.replying
            && s.has("reply")
        {
            meta.insert("re".into(), json!(re));
            if *notify
                && s.has("mention")
                && let Some(author) = s
                    .state
                    .as_ref()
                    .and_then(|st| st.log(&channel))
                    .and_then(|l| l.messages.iter().find(|m| m.id == *re))
                    .map(|m| m.author.clone())
                    .filter(|a| s.state.as_ref().is_some_and(|st| *a != st.me.id))
            {
                meta.insert("at".into(), json!([author]));
            }
        }
        if s.has("mention") {
            let mut at: Vec<String> = meta
                .get("at")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            for id in markup::mentions(&text) {
                if !at.contains(&id) {
                    at.push(id);
                }
            }
            at.truncate(20);
            if !at.is_empty() {
                meta.insert("at".into(), json!(at));
            }
            if self.more.picked_all && text.contains("@everyone") {
                meta.insert("all".into(), json!(true));
            }
            if self.more.picked_here && text.contains("@here") {
                meta.insert("here".into(), json!(true));
            }
        }
        if !done.is_empty() {
            let limit = s
                .state
                .as_ref()
                .map_or(10, |st| st.server.limits.files_per_msg);
            if done.len() > limit {
                self.say_notice(tn("chat.filesMost", limit as i64, &[]));
                return false;
            }
            meta.insert("files".into(), json!(done));
            if self.more.keep > 0 && s.has("files_ttl") {
                meta.insert("ttl".into(), json!(self.more.keep));
            }
        }
        let meta = (!meta.is_empty()).then(|| Value::Object(meta).to_string());
        if let Some(m) = &meta
            && s.state
                .as_ref()
                .is_some_and(|st| m.len() > st.server.limits.meta)
        {
            self.say_notice(t("core.msg.metaTooBig"));
            return false;
        }
        if !self.say_now(&key, &channel, text, meta, tx) {
            return false;
        }
        if let Some(s) = self.server_mut(&key) {
            s.drafts.remove(&channel);
        }
        self.attachments
            .retain(|a| !(a.server == key && a.channel == channel && a.dir.is_none()));
        self.replying = None;
        self.mention = None;
        self.more.picked_all = false;
        self.more.picked_here = false;
        // Asked for with each message: forgotten, it would take the next
        // one's files away as well.
        self.more.keep = 0;
        self.more.keep_open = false;
        self.rebuild();
        true
    }

    /// Sends `text` as a message of ours and shows it as on its way. What
    /// stands in the line is not touched. Says whether it went.
    pub(super) fn say_now(
        &mut self,
        key: &Key,
        channel: &str,
        text: String,
        meta: Option<String>,
        tx: &mut Tx,
    ) -> bool {
        let Ok(id) = schatter_core::new_id() else {
            return false;
        };
        // Back to the present, where the message will be.
        if self.server(key).is_some_and(|s| s.newer_missing(channel)) {
            self.jump_present(key, channel, tx);
        }
        let Some(s) = self.server_mut(key) else {
            return false;
        };
        let waits = Pending {
            id: id.clone(),
            channel: channel.to_owned(),
            text: text.clone(),
            meta: meta.clone(),
            at: Instant::now(),
            failed: None,
        };
        if !s.wait_for(waits) {
            return false;
        }
        self.send(Cmd::Say {
            server: key.clone(),
            channel: channel.to_owned(),
            id,
            text,
            meta,
        });
        true
    }

    /// `@Name` that was picked from the list becomes `<@key>` of whom was
    /// picked; a name typed and not picked stays text (as on the web).
    fn resolve_mentions(&self, text: &str) -> String {
        match self.active_server() {
            Some(s) => mentioned(text, &s.mention_picks),
            None => text.to_owned(),
        }
    }

    /// Keeps that `name` in the line stands for `id`.
    fn keep_pick(&mut self, name: String, id: String) {
        let Some(key) = self.active.clone() else {
            return;
        };
        let Some(s) = self.server_mut(&key) else {
            return;
        };
        let picks = &mut s.mention_picks;
        picks.retain(|(n, _)| *n != name);
        if picks.len() >= MAX_PICKS {
            picks.remove(0);
        }
        picks.push((name, id));
    }

    /// The line changed: offers whom to mention.
    pub(super) fn composer_changed(&mut self, _tx: &mut Tx) {
        let text = self.composer.text.clone();
        // What stands before the cursor; all of it, should the cursor ever
        // be told to be inside a character.
        let before = text.get(..self.composer.focus).unwrap_or(&text);
        self.mention = None;
        // Only for a caret, not for a selection of text.
        if self.composer.anchor != self.composer.focus {
            return;
        }
        let Some(s) = self.active_server() else {
            return;
        };
        if !s.has("mention") {
            return;
        }
        let Some(at) = before.rfind('@') else { return };
        let query = &before[at + 1..];
        let starts_word = before[..at]
            .chars()
            .next_back()
            .is_none_or(char::is_whitespace);
        if !starts_word || query.chars().count() > 32 || query.contains(char::is_whitespace) {
            return;
        }
        let Some(state) = &s.state else { return };
        let q = query.to_lowercase();
        let mut found: Vec<(bool, bool, String, String)> = state
            .members
            .values()
            .filter(|m| m.id != state.me.id && m.name.to_lowercase().contains(&q))
            .take(2000)
            .map(|m| {
                (
                    !m.name.to_lowercase().starts_with(&q),
                    !m.online,
                    cut(&m.name, 32),
                    m.id.clone(),
                )
            })
            .collect();
        found.sort();
        let mut candidates: Vec<(String, String)> = found
            .into_iter()
            .take(8)
            .map(|(_, _, n, id)| (id, n))
            .collect();
        // As the web client decides it: where the server has access lists
        // the channel's own `mention_everyone`, else whoever moderates.
        let encrypted = s
            .selected
            .as_deref()
            .filter(|c| schatter_proto::is_enc_channel(c));
        let everyone = if let Some(channel) = encrypted {
            // There the server cannot check it: each client does.
            s.calls_all(channel)
        } else if s.has("acl") {
            s.selected
                .as_ref()
                .and_then(|c| state.channel(c))
                .is_some_and(|c| c.can("mention_everyone"))
        } else {
            s.can_moderate()
        };
        if everyone {
            for word in ["everyone", "here"] {
                if word.starts_with(&q) {
                    candidates.push((format!("@{word}"), word.to_owned()));
                }
            }
        }
        if !candidates.is_empty() {
            self.mention = Some(Mention {
                at,
                candidates,
                index: 0,
            });
        }
    }

    /// Takes the mention chosen in the list. Says whether there was one.
    pub(super) fn mention_pick(&mut self, _tx: &mut Tx) -> bool {
        let Some(mention) = self.mention.take() else {
            return false;
        };
        let Some((id, name)) = mention.candidates.get(mention.index).cloned() else {
            return false;
        };
        // The one picked, by key: namesakes are not one person.
        if id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
            self.keep_pick(name.clone(), id);
        } else if id == "@everyone" {
            // Only a word picked from the list reaches everyone; the same
            // word typed is only a word (`Pick.group`).
            self.more.picked_all = true;
        } else if id == "@here" {
            self.more.picked_here = true;
        }
        let text = self.composer.text.clone();
        let at = mention.at.min(text.len());
        let cursor = self.composer.focus.clamp(at, text.len());
        let (Some(before), Some(after)) = (text.get(..at), text.get(cursor..)) else {
            return false;
        };
        self.composer
            .replace_text(format!("{before}@{name} {after}"));
        self.mention = None;
        true
    }

    /// Up in an empty line: edits the last message of one's own; or moves
    /// in the list of mentions.
    pub(super) fn edit_last(&mut self, tx: &mut Tx) {
        if let Some(m) = &mut self.mention {
            m.index = (m.index + m.candidates.len() - 1) % m.candidates.len().max(1);
            return;
        }
        if !self.composer.text.is_empty() || self.editing.is_some() {
            return;
        }
        let last = self.rows.iter().rev().find_map(|r| match r {
            Row::Msg(m) if m.can_edit => Some(m.id.clone()),
            _ => None,
        });
        if let Some(id) = last {
            self.start_editing(id, tx);
        }
    }

    /// Down in the line: the next one in the list of mentions.
    pub(super) fn mention_down(&mut self, _tx: &mut Tx) {
        if let Some(m) = &mut self.mention {
            m.index = (m.index + 1) % m.candidates.len().max(1);
        }
    }

    /// `<@key>` back to `@Name`, as it was written; each name is kept to
    /// go back to whom it was.
    fn names_for_edit(&mut self, key: &Key, content: &str) -> String {
        let Some(state) = self.server(key).and_then(|s| s.state.as_ref()) else {
            return content.to_owned();
        };
        let mut text = content.to_owned();
        let mut picks = Vec::new();
        for mentioned in markup::mentions(content).into_iter().take(MAX_PICKS) {
            let name = cut(&state.name_of(&mentioned), 32);
            text = text.replace(&format!("<@{mentioned}>"), &format!("@{name}"));
            picks.push((name, mentioned));
        }
        // Saved, each name goes back to whom it was.
        for (name, id) in picks {
            self.keep_pick(name, id);
        }
        text
    }

    pub(super) fn start_editing(&mut self, id: String, tx: &mut Tx) {
        let Some((key, channel)) = self.rows_for.clone() else {
            return;
        };
        let Some(content) = self
            .server(&key)
            .and_then(|s| s.state.as_ref())
            .and_then(|st| st.log(&channel))
            .and_then(|l| l.messages.iter().find(|m| m.id == id))
            .map(|m| m.content.clone())
        else {
            return;
        };
        let text = self.names_for_edit(&key, &content);
        self.stash_draft(tx);
        self.editing = Some(id);
        self.replying = None;
        self.eph_off(tx);
        self.composer.replace_text(text);
        self.composer.focused = true;
        // The message is lit while it is edited.
        self.rebuild();
    }

    /// The server refused an edit: the line comes back with what was
    /// typed, to be saved again or given up, and the server's word is said
    /// (`editRefused`). Only where it was written.
    pub(super) fn edit_refused(
        &mut self,
        server: &Key,
        channel: &str,
        id: &str,
        text: &str,
        why: String,
        tx: &mut Tx,
    ) {
        self.say_notice(why);
        if self.rows_for.as_ref() != Some(&(server.clone(), channel.to_owned())) {
            return;
        }
        self.start_editing(id.to_owned(), tx);
        // The message is not here any more: nothing to put it back to.
        if self.editing.as_deref() != Some(id) {
            return;
        }
        let shown = self.names_for_edit(server, text);
        self.composer.replace_text(shown);
    }

    /// Sets the next picture of the GIFs that move and are in view: the
    /// one in the viewer and those of ephemeral messages in the list, at
    /// most [`ANIMATED`] of them. They stand still (at the first picture)
    /// while the window is behind others and where the system asks for
    /// less motion. Says whether a picture was set.
    pub(super) fn animate(&mut self, tx: &mut Tx, clock: f64) -> bool {
        use crate::fetch::Wanted;
        if !self.window_active || self.system_calm.get() {
            return false;
        }
        let mut shown: Vec<Wanted> = Vec::new();
        if let Some(super::Dialog::Picture(v)) = &self.dialog
            && let Some(p) = v.shown()
        {
            shown.push(p.whole.clone());
        }
        if let Some((server, _)) = &self.rows_for {
            for row in self.rows.iter() {
                if let Row::Eph(e) = row {
                    for (file, f) in e.files.iter().enumerate() {
                        if f.picture.is_some() {
                            shown.push(Wanted::Eph {
                                server: server.clone(),
                                id: e.m.id.clone(),
                                author: e.m.author.clone(),
                                file,
                                whole: false,
                            });
                        }
                    }
                }
            }
        }
        shown.truncate(ANIMATED);
        let mut next: Option<f64> = None;
        let mut moved = false;
        let mut said = self.more.anim_said;
        let mut println_trace: Option<usize> = None;
        self.more.anim.retain(|w, _| shown.contains(w));
        let pictures = self.pictures.borrow();
        for w in shown {
            let Some(super::Pic::Ready(p)) = pictures.known.get(&w) else {
                continue;
            };
            let Some(frames) = &p.frames else { continue };
            let (frame, due) = self
                .more
                .anim
                .entry(w)
                .or_insert((0, clock + f64::from(frames.delays[0]) / 1000.0));
            if clock + 0.001 >= *due {
                if *frame == 0 && !said {
                    said = true;
                    println_trace = Some(frames.rgba.len());
                }
                *frame = (*frame + 1) % frames.rgba.len();
                p.pixels
                    .set(frames.width, frames.height, frames.rgba[*frame].clone());
                *due = clock + f64::from(frames.delays[*frame]) / 1000.0;
                moved = true;
            }
            next = Some(next.map_or(*due, |n: f64| n.min(*due)));
        }
        drop(pictures);
        self.more.anim_said = said;
        if let Some(n) = println_trace {
            self.trace(|| format!("gif moves {n} frames"));
        }
        // Woken once for the next picture, asked for when none is due
        // already (Rune keeps every wake asked for).
        if let Some(due) = next
            && (clock + 0.001 >= self.more.anim_due || due + 0.001 < self.more.anim_due)
        {
            tx.wake_after(Duration::from_secs_f64((due - clock).max(0.0)));
            self.more.anim_due = due;
        }
        moved
    }

    /// The files of an ephemeral message of ours, as they were read to be
    /// sent: kept like those that arrive (and held to the same room), so
    /// that a picture of ours is shown from them.
    pub(super) fn eph_own(&mut self, server: &Key, id: &str, files: Vec<std::sync::Arc<Vec<u8>>>) {
        let held: usize = self
            .servers
            .iter()
            .flat_map(|s| &s.ephemeral)
            .flat_map(|e| &e.files)
            .filter_map(|f| f.data.as_ref().map(|d| d.len()))
            .sum();
        let mut room = super::EPH_BYTES.saturating_sub(held);
        if let Some(e) = self
            .server_mut(server)
            .and_then(|s| s.eph_mut(id))
            .filter(|e| e.mine)
        {
            for (file, data) in e.files.iter_mut().zip(files) {
                // A photo that lost its location is smaller than it was.
                file.size = data.len() as u64;
                if data.len() > room {
                    room = 0;
                    continue;
                }
                room -= data.len();
                file.mime = crate::fetch::mime_of(&data, &file.name);
                file.data = Some(data);
            }
        }
        self.rebuild();
    }

    /// An ephemeral message was refused before it went anywhere: it is not
    /// shown as sent, and what was typed comes back, but only where it was
    /// typed and as ephemeral still, never into an ordinary message.
    pub(super) fn eph_refused(&mut self, server: &Key, id: &str, why: String) {
        self.say_notice(why);
        let sent = self
            .more
            .eph_sent
            .iter()
            .position(|(i, ..)| i == id)
            .map(|at| self.more.eph_sent.remove(at));
        if let Some(s) = self.server_mut(server) {
            s.ephemeral.retain(|e| !(e.mine && e.id == id));
        }
        if let Some((_, channel, text, picks)) = sent
            && self.eph
            && self.rows_for.as_ref() == Some(&(server.clone(), channel))
            && self.composer.text.is_empty()
            && self.eph_picks.is_empty()
        {
            let shown = self.names_for_edit(server, &text);
            self.composer.replace_text(shown);
            self.eph_picks = picks;
        }
        self.rebuild();
    }

    pub(super) fn stop_editing(&mut self, tx: &mut Tx) {
        self.editing = None;
        self.load_draft(tx);
        self.rebuild();
    }

    /// Jumps to a message: the log is read again around it.
    pub(super) fn jump(&mut self, key: &str, channel: &str, id: &str, tx: &mut Tx) {
        let in_log = self
            .server(key)
            .and_then(|s| s.state.as_ref())
            .and_then(|st| st.log(channel))
            .is_some_and(|l| l.messages.iter().any(|m| m.id == id));
        let here = self
            .rows_for
            .as_ref()
            .is_some_and(|(k, c)| k == key && c == channel);
        if let Some(s) = self.server_mut(key) {
            // Until its row is there (`make_rows`), and not for ever.
            s.marked = Some((id.to_owned(), Instant::now() + MARK_WAIT));
        }
        if in_log && here {
            // Already in the list: the list goes to it now. Its mark may
            // still be up from a jump before, and then nothing is mounted
            // anew to take the list there.
            self.rebuild();
            tx.scroll_center_in_instant(LIST, format!("chat-msg-{id}"));
            return;
        }
        // The list is made anew, and with it goes what was being edited:
        // its text is not left in the line to be sent as a new message.
        if here && self.editing.is_some() {
            self.stop_editing(tx);
        }
        if let Some(s) = self.server_mut(key) {
            s.selected = Some(channel.to_owned());
            if !in_log && let Some(state) = &mut s.state {
                state.clear_log(channel);
            }
        }
        // Of an encrypted channel that is gone, or not listed yet, nothing is
        // asked: what is open then says how it stands.
        let readable = self.server(key).is_some_and(|s| s.readable(channel));
        if !in_log && readable {
            if let Some(s) = self.server_mut(key) {
                s.jumping = Some((channel.to_owned(), id.to_owned()));
            }
            self.send(Cmd::Request {
                server: key.to_owned(),
                request: Request::History {
                    channel: channel.to_owned(),
                    before: None,
                    after: None,
                    around: Some(id.to_owned()),
                    limit: Some(50),
                },
            });
        }
        // What was being written stays with the channel left.
        if !here {
            self.stash_draft(tx);
        }
        // The list goes to the message when its row is there (`chat`).
        self.rows_for = None;
        self.select(channel.to_owned(), tx);
        if !here {
            self.eph_off(tx);
            self.load_draft(tx);
        }
    }

    pub(super) fn jump_present(&mut self, key: &str, channel: &str, tx: &mut Tx) {
        if let Some(s) = self.server_mut(key)
            && let Some(state) = &mut s.state
        {
            state.clear_log(channel);
        }
        if !self.server(key).is_some_and(|s| s.readable(channel)) {
            return self.select(channel.to_owned(), tx);
        }
        self.send(Cmd::Request {
            server: key.to_owned(),
            request: Request::History {
                channel: channel.to_owned(),
                before: None,
                after: None,
                around: None,
                limit: Some(50),
            },
        });
        self.rows_for = None;
        self.select(channel.to_owned(), tx);
    }

    /// Whether another file waiting for the same message has `hash`
    /// already: the same bytes make one attachment.
    pub(super) fn chat_duplicate(&self, local: u64, hash: &str) -> bool {
        let Some(me) = self
            .attachments
            .iter()
            .find(|a| a.local == local && a.dir.is_none())
        else {
            return false;
        };
        self.attachments.iter().any(|a| {
            a.local != local
                && a.dir.is_none()
                && a.server == me.server
                && a.channel == me.channel
                && matches!(&a.progress, Progress::Done(f) if f.h == hash)
        })
    }

    /// Files chosen to go with the next message: sent at once, put into
    /// the message when it is.
    pub(super) fn attach(&mut self, paths: Vec<std::path::PathBuf>, tx: &mut Tx) {
        let Some((key, channel)) = self.rows_for.clone() else {
            return;
        };
        // An identity's file never goes to a server: it holds the key.
        let paths = self.keep_identities_back(paths, tx);
        if paths.is_empty() {
            return;
        }
        if self.eph {
            self.attach_eph(&key, paths, tx);
            return;
        }
        let limit = self
            .server(&key)
            .and_then(|s| s.state.as_ref())
            .map_or(10, |st| st.server.limits.files_per_msg);
        let most = self
            .server(&key)
            .and_then(|s| s.state.as_ref())
            .map_or(u64::MAX, |st| st.server.limits.upload);
        for path in paths {
            let here = self
                .attachments
                .iter()
                .filter(|a| a.server == key && a.channel == channel && a.dir.is_none())
                .count();
            if here >= limit {
                self.say_notice(tn("chat.filesMost", limit as i64, &[]));
                break;
            }
            let name = crate::fetch::safe_name(
                &path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            );
            // Refused here, with a sentence and no chip, as the web client
            // does: an empty file, and one the server would not take.
            if let Some(why) = file_refusal(&path, &name, most) {
                self.say_notice(why);
                continue;
            }
            let local = self.next_local;
            self.next_local += 1;
            self.attachments.push(Attachment {
                local,
                server: key.clone(),
                channel: channel.clone(),
                name,
                progress: Progress::Sending { sent: 0, total: 0 },
                spoiler: false,
                dir: None,
            });
            self.send(Cmd::Upload(Upload {
                local,
                server: key.clone(),
                channel: channel.clone(),
                path,
                strip_location: self.prefs.strip_location,
            }));
        }
    }

    /// Files put into a folder from the file browser: sent at once, and
    /// announced by a message of their own when all of them are there.
    pub(super) fn upload_into(
        &mut self,
        server: Key,
        channel: String,
        dir: String,
        paths: Vec<std::path::PathBuf>,
        tx: &mut Tx,
    ) {
        // An identity's file never goes to a server: it holds the key.
        let paths = self.keep_identities_back(paths, tx);
        // As many as wait in a composer, at most, at a time.
        const MOST: usize = 50;
        let upload = self
            .server(&server)
            .and_then(|s| s.state.as_ref())
            .map_or(u64::MAX, |st| st.server.limits.upload);
        for path in paths {
            if self.attachments.iter().filter(|a| a.dir.is_some()).count() >= MOST {
                self.say_notice(tn("chat.filesMost", MOST as i64, &[]));
                break;
            }
            let name = crate::fetch::safe_name(
                &path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            );
            // An empty file, and one the server would not take, are said so
            // here as in the composer, not tried and failed.
            if let Some(why) = file_refusal(&path, &name, upload) {
                self.say_notice(why);
                continue;
            }
            let local = self.next_local;
            self.next_local += 1;
            self.attachments.push(Attachment {
                local,
                server: server.clone(),
                channel: channel.clone(),
                name,
                progress: Progress::Sending { sent: 0, total: 0 },
                spoiler: false,
                dir: Some(dir.clone()),
            });
            self.send(Cmd::Upload(Upload {
                local,
                server: server.clone(),
                channel: channel.clone(),
                path,
                strip_location: self.prefs.strip_location,
            }));
        }
    }

    /// When every file going into a folder is there or has failed: the
    /// messages that announce them, as many files each as the server takes.
    pub(super) fn folder_uploads_done(&mut self) {
        let mut groups: Vec<(Key, String, String)> = Vec::new();
        for a in &self.attachments {
            if let Some(dir) = &a.dir {
                let g = (a.server.clone(), a.channel.clone(), dir.clone());
                if !groups.contains(&g) {
                    groups.push(g);
                }
            }
        }
        for (server, channel, dir) in groups {
            let mine = |a: &Attachment| {
                a.server == server && a.channel == channel && a.dir.as_deref() == Some(dir.as_str())
            };
            if self
                .attachments
                .iter()
                .any(|a| mine(a) && matches!(a.progress, Progress::Sending { .. }))
            {
                continue;
            }
            let mut done: Vec<MetaFile> = Vec::new();
            let mut problems = Vec::new();
            for a in self.attachments.iter().filter(|a| mine(a)) {
                match &a.progress {
                    // One upload backs one attachment: the same bytes twice
                    // would fail the whole message.
                    Progress::Done(f) if done.iter().any(|d| d.h == f.h) => {
                        problems.push(t("files.duplicate"))
                    }
                    Progress::Done(f) => done.push(f.clone()),
                    Progress::Failed(why) => problems.push(format!("{}: {why}", cut(&a.name, 80))),
                    Progress::Sending { .. } => {}
                }
            }
            self.attachments.retain(|a| !mine(a));
            for p in problems {
                self.say_notice(p);
            }
            let Some(s) = self.server(&server) else {
                continue;
            };
            let most = s
                .state
                .as_ref()
                .map_or(10, |st| st.server.limits.files_per_msg)
                .max(1);
            for batch in done.chunks(most) {
                let meta = json!({ "files": batch, "dir": dir }).to_string();
                let Ok(id) = schatter_core::new_id() else {
                    continue;
                };
                self.send(Cmd::Say {
                    server: server.clone(),
                    channel: channel.clone(),
                    id,
                    text: String::new(),
                    meta: Some(meta),
                });
            }
        }
    }

    /// Whether files may go with what is written in the channel on screen:
    /// the server takes them, the channel lets this person attach, and the
    /// line is not one that edits.
    fn may_attach(&self) -> bool {
        let Some((key, channel)) = &self.rows_for else {
            return false;
        };
        let Some(s) = self.server(key) else {
            return false;
        };
        let Some(state) = &s.state else {
            return false;
        };
        let dm = s.dm_peer(channel).is_some();
        let c = state.channel(channel);
        let can_send = s.writes_in(channel);
        if schatter_proto::is_enc_channel(channel) {
            false
        } else if self.eph {
            state.server.limits.eph_files > 0
                && !state.is_guest()
                && (dm || c.is_some_and(|c| c.can("attach")))
                && can_send
        } else {
            !dm && self.editing.is_none()
                && state.server.limits.upload > 0
                && c.is_some_and(|c| c.can("attach"))
                && can_send
        }
    }

    /// Something was pasted into the line. Files on the clipboard, or a
    /// picture alone, are attached, as on the web (`onPaste`); anything
    /// else is the field's to take as text.
    fn pasted(&mut self, content: &rune::ClipboardContent, tx: &mut Tx) -> bool {
        let image = content.text().is_empty() && content.image().is_some();
        if self.in_encrypted() && (image || !content.files().is_empty()) {
            self.say_notice(t("encrypted.noFiles"));
            return true;
        }
        if !self.may_attach() {
            return false;
        }
        let files = content.files();
        if !files.is_empty() {
            self.trace(|| format!("pasted files {}", files.len()));
            self.attach(files.iter().take(MAX_PASTED).cloned().collect(), tx);
            return true;
        }
        // Where words came with a picture, the words are what is pasted.
        let Some(image) = content.image().filter(|_| content.text().is_empty()) else {
            return false;
        };
        let png = image.png();
        self.trace(|| format!("pasted picture {}", png.len()));
        let most = self
            .active_server()
            .and_then(|s| s.state.as_ref())
            .map_or(0, |st| st.server.limits.upload);
        if !self.eph && png.len() as u64 > most {
            self.say_notice(tp(
                "chat.file.tooLarge",
                &[("name", PASTED_NAME), ("size", &size(most))],
            ));
            return true;
        }
        let dir = self.store.dir().join("pasted");
        match keep_pasted(&dir, png, std::time::SystemTime::now()) {
            Ok(path) => self.attach(vec![path], tx),
            Err(e) => self.say_notice(cut(&e.to_string(), 200)),
        }
        true
    }

    /// Whether the channel on screen is an encrypted one, which takes no files
    /// yet.
    fn in_encrypted(&self) -> bool {
        let shown = self.rows_for.as_ref();
        shown.is_some_and(|(_, c)| schatter_proto::is_enc_channel(c))
    }

    fn pick_files(&mut self, tx: &mut Tx) {
        tx.open_files(
            rune::FileDialogOptions::default(),
            |s: &mut Client, picked, tx| {
                if let Some(paths) = s.file_picked(picked) {
                    s.attach(paths, tx);
                }
            },
        );
    }

    // ------------------------------------------------------- drawing

    pub(super) fn chat(&self, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let Some((key, channel)) = self.rows_for.clone() else {
            return el();
        };
        // A guest sits at no table: nothing is offered but a way back to
        // a game that is on.
        let guest = self.server(&key).is_some_and(|s| s.is_guest());
        let playing = self.play.is_some() || self.waiting.is_some();
        // Nor is there one in an encrypted channel yet.
        let encrypted = self.in_encrypted();
        let games = (!guest && !encrypted || playing).then(|| self.games_button(&key, cx));
        let Some(s) = self.server(&key) else {
            return el();
        };
        let Some(state) = &s.state else {
            return el();
        };
        let dm_peer = s.dm_peer(&channel);
        let c = state.channel(&channel);
        let (name, topic) = match (&dm_peer, c) {
            (Some(peer), _) => (format!("@{}", cut(&state.name_of(peer), 64)), String::new()),
            (None, Some(c)) => (cut(&c.name, 64), cut(&c.topic, 200)),
            _ => (String::new(), String::new()),
        };
        let can_send = s.writes_in(&channel);
        let can_attach = self.may_attach();
        let timed_out = state.me.muted_until.filter(|_| s.timed_out());
        let voice = c.is_some_and(|c| c.kind == ChannelKind::Voice);
        // A voice channel is called by its name alone, as on the web.
        let label = if dm_peer.is_some() || voice {
            name.clone()
        } else {
            format!("#{name}")
        };
        let header = row()
            .h(56.0)
            .center_y()
            .gap(S2)
            .pl(S5)
            .pr(S4)
            // Where the rail and the sidebar fold away, the way to them.
            .children((self.more.width.get() <= NARROW_NAV).then(|| {
                parts::icon_btn("chat-nav-toggle", "menu", false, th)
                    .named(t("chat.nav.open"))
                    .on_press(|s: &mut Client| s.set_drawer(Drawer::Nav))
            }))
            // `h1`: "#general" (or "@name"), the sign quiet and close.
            .child(
                row()
                    .center_y()
                    .child(if voice {
                        // `.voice-glyph`: the speaker, where "#" stands.
                        icon("speaker", 16.0, th.text_3).mr(S1)
                    } else if encrypted {
                        super::encrypted::lock(16.0, th).mr(S1)
                    } else {
                        text(if dm_peer.is_some() { "@" } else { "#" })
                            .font(weight(TEXT_M, MEDIUM))
                            .color(th.text_3)
                            .nowrap()
                            .mr(S1)
                    })
                    .child(
                        text(name.trim_start_matches('@').to_owned())
                            .font(weight(TEXT_M, MEDIUM))
                            .color(th.text)
                            .nowrap(),
                    )
                    // The server that carries a direct message, which the
                    // list of them mixes (native: the web's does not say).
                    .children(dm_peer.is_some().then(|| {
                        text(format!(" · {}", cut(&s.name(), 48)))
                            .key("chat-dm-server")
                            .font(TEXT_M)
                            .color(th.text_3)
                            .nowrap()
                    })),
            )
            .child(
                // Selectable, to be copied (`.selectable` on the web).
                parts::selection_with_menu(parts::small(topic, th.text_3), "chat-topic", th)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0)
                    .ml(S3),
            )
            // Whether what is written here can be read by the server, and the
            // way to the key to compare: on the card of the other one.
            .children(dm_peer.clone().map(|peer| {
                let on = state.seals(&channel) == Some(true);
                let (colour, name) = if on {
                    (th.accent, "lock")
                } else {
                    (th.text_2, "lock-open")
                };
                let label = t(if on {
                    "chat.sealed.on"
                } else {
                    "chat.sealed.off"
                });
                row()
                    .key("chat-dm-seal")
                    .center_y()
                    .gap(S1)
                    .px(S2)
                    .py(S1)
                    .radius(RADIUS_XS)
                    .hover_fill(th.fill_hover)
                    .cursor(Cursor::Pointer)
                    .has_popup(rune::HasPopup::Dialog)
                    .reachable()
                    .named(label.clone())
                    .help(if on {
                        let who = cut(&state.name_of(&peer), 64);
                        tp("chat.sealed.onWhy", &[("name", &who)])
                    } else {
                        s.clear_why(&channel)
                    })
                    .child(icon(name, 16.0, colour))
                    .child(parts::small(label, colour).nowrap())
                    .on_press_tx(move |s: &mut Client, tx| s.card_from_chat(&peer, tx))
            }))
            // What is written here is sealed, and the way to who can read it.
            .children(encrypted.then(|| {
                let (k, c) = (key.clone(), channel.clone());
                row()
                    .key("chat-enc-seal")
                    .center_y()
                    .gap(S1)
                    .px(S2)
                    .py(S1)
                    .radius(RADIUS_XS)
                    .hover_fill(th.fill_hover)
                    .cursor(Cursor::Pointer)
                    .has_popup(rune::HasPopup::Dialog)
                    .reachable()
                    .named(format!(
                        "{}. {}",
                        t("chat.sealed.on"),
                        t("encrypted.readers")
                    ))
                    .help(t("encrypted.readers"))
                    .child(icon("lock", 16.0, th.accent))
                    .child(parts::small(t("chat.sealed.on"), th.accent).nowrap())
                    .on_press_tx(move |s: &mut Client, tx| s.open_readers(&k, &c, tx))
            }))
            .child(self.inbox_button(cx))
            // No games in a voice channel, as on the web.
            .children(games.filter(|_| !voice))
            .children(dm_peer.is_none().then(|| {
                parts::icon_btn("chat-members-toggle", "users", false, th)
                    .named(t("chat.members.toggle"))
                    .help(t("chat.members"))
                    .on_press(|s: &mut Client| {
                        // Where the window is narrow the members are a
                        // panel over it; else they fold away, and stay so.
                        if s.more.width.get() <= NARROW_MEMBERS {
                            let to = if s.more.drawer == Drawer::Members {
                                Drawer::None
                            } else {
                                Drawer::Members
                            };
                            s.set_drawer(to);
                        } else {
                            s.prefs.members_open = !s.prefs.members_open;
                            s.save_prefs();
                        }
                    })
            }));
        // The messages stand at the foot of their room and stay there while
        // more come; only the rows near what is seen are built. Above a few
        // of them there is empty room, which the first child takes.
        let messages = col()
            .key(LIST)
            // The list is announced as a log, named by where it is.
            .role("log")
            .label(tp("chat.log", &[("label", &label)]))
            .grow(1.0)
            .min_h(0.0)
            .w_full()
            .scroll(ScrollSpec::stick_bottom())
            // Where the room ends: the end of the rows is measured from it
            // (`away`). Only the view's own business, no view is made.
            .on_layout_tx(|s: &mut Client, [_, y, _, h], tx| {
                s.more.foot = y + h;
                tx.live_only();
            })
            .child(el().grow(1.0))
            .child(
                col()
                    .key("chat-rows")
                    .w_full()
                    // One selection for all the messages: a drag runs from
                    // one into another, and a copy reads as the web's does
                    // (`rich::blocks`).
                    .selection_group(true)
                    .selection_copy({
                        let rows = self.rows.clone();
                        move |sel| super::copy::of_selection(&rows, sel)
                    })
                    .growth(GrowthSpec::default())
                    .virtual_rows(
                        self.rows.len(),
                        48.0,
                        |s: &Client, i| Cow::Owned(s.row_key(i)),
                        |s: &Client, i| s.chat_row(i),
                    )
                    // The keys are asked for again only when the rows changed.
                    .virtual_rows_version(rows_version(&self.rows))
                    .on_visible_rows(|s: &mut Client, seen| s.rows_seen(seen))
                    // The end of the rows: 64 points or more below the
                    // room's end is a reader who scrolled away from the
                    // newest message. Measured on the rows themselves:
                    // nothing may follow a growth stack in its viewport.
                    .on_layout_tx(|s: &mut Client, [_, y, _, h], tx| {
                        let away = y + h - s.more.foot >= AWAY;
                        if away == s.more.away {
                            tx.live_only();
                        } else {
                            s.more.away = away;
                            s.trace(|| format!("away {away}"));
                        }
                    }),
            );
        // Who is in a voice channel, around its fire (`VoiceStage`), then
        // watched screens and a game, under the header and above the
        // messages, as on the web (`ScreenStage`).
        let people = c
            .filter(|c| c.kind == ChannelKind::Voice)
            .and_then(|c| self.voice_stage(&key, c, cx));
        let stage = self.stage_view(cx);
        let game = self.game_panel(cx);
        let footer = self.footer(&key, &channel, &label, can_send, can_attach, timed_out, cx);
        // A message jumped to is marked for a while: when its row is there,
        // the list goes to it, once.
        let jumped = self.rows.iter().find_map(|r| match r {
            Row::Msg(m) if m.marked => Some(m.id.clone()),
            _ => None,
        });
        col()
            .grow(1.0)
            .min_h(0.0)
            .min_w(0.0)
            .on_drop_files(move |s: &mut Client, paths: &[std::path::PathBuf], tx| {
                if can_attach {
                    s.attach(paths.to_vec(), tx);
                } else if encrypted && !s.keep_identities_back(paths.to_vec(), tx).is_empty() {
                    s.say_notice(t("encrypted.noFiles"));
                }
            })
            .child(header)
            .children(people)
            .children(stage)
            .children(game)
            .children(jumped.map(|id| {
                el().key(format!("chat-jump-{id}"))
                    .on_mount(move |_: &mut Client, tx| {
                        tx.scroll_center_in_instant(LIST, format!("chat-msg-{id}"));
                    })
            }))
            .child(messages)
            .child(footer)
    }

    /// The key of a row of the list: its message's, so that a row keeps
    /// its place and its height while others come and go around it.
    fn row_key(&self, i: usize) -> String {
        match self.rows.get(i) {
            Some(Row::Older { .. }) => "chat-older".into(),
            Some(Row::Edge(_) | Row::Begin { .. }) => "chat-edge".into(),
            Some(Row::Happened { key, .. }) => format!("chat-happened-{key}"),
            Some(Row::Closed { id, .. }) => format!("chat-closed-{id}"),
            // A day can stand in the list twice (around an ephemeral
            // message): it is told by the message it stands above.
            Some(Row::Day(_)) => match self.rows.get(i + 1) {
                Some(Row::Msg(m)) => format!("chat-day-{}", m.id),
                _ => format!("chat-day-{i}"),
            },
            Some(Row::Msg(m)) => format!("chat-msg-{}", m.id),
            Some(Row::Eph(e)) => format!("chat-eph-{}", e.m.id),
            Some(Row::Newer { .. }) => "chat-newer".into(),
            None => format!("chat-none-{i}"),
        }
    }

    /// One row of the list, drawn.
    fn chat_row(&self, i: usize) -> El {
        let th = &self.th;
        let quiet = |label: String| parts::small(label, th.text_3);
        match self.rows.get(i) {
            // Asked for when it comes near what is seen (`rows_seen`). The
            // reader's place is not held by it: it goes when the page comes.
            Some(Row::Older { .. }) => row()
                .w_full()
                .py(S4)
                .justify_center()
                .no_scroll_anchor()
                .child(quiet(t("chat.loading"))),
            Some(Row::Edge(label)) => row().w_full().px(S5).pt(S5).pb(S4).justify_center().child(
                quiet(label.clone())
                    .wrap()
                    .shrink()
                    .align(rune::Align::Center),
            ),
            Some(Row::Begin { .. }) => match &self.rows_for {
                Some((key, channel)) => self.begin_view(key, channel),
                None => el(),
            },
            Some(Row::Happened { words, .. }) => {
                row().w_full().px(S5).py(S2).justify_center().child(
                    quiet(words.clone())
                        .wrap()
                        .shrink()
                        .align(rune::Align::Center),
                )
            }
            Some(Row::Closed { n, .. }) => row().w_full().px(S5).py(S2).justify_center().child(
                quiet(tn("encrypted.before", *n as i64, &[]))
                    .wrap()
                    .shrink()
                    .align(rune::Align::Center),
            ),
            Some(Row::Day(label)) => row()
                .w_full()
                .px(S5)
                .pt(S5)
                .pb(S2)
                .justify_center()
                .child(quiet(label.clone())),
            // The message the emoji picker is open for stays lit, as if
            // it were pointed at.
            Some(Row::Msg(m)) => match &self.dialog {
                Some(super::Dialog::Emoji(p))
                    if p.message == m.id && !m.ping && !m.marked && !m.editing =>
                {
                    message(m.clone(), th).fill(th.surface_side)
                }
                _ => message(m.clone(), th),
            },
            Some(Row::Eph(e)) => eph_message(e.clone(), th),
            Some(Row::Newer { .. }) => row()
                .w_full()
                .py(S4)
                .justify_center()
                .child(quiet(t("chat.loading"))),
            None => el(),
        }
    }

    /// The rows in view changed: where they come near an end of the list
    /// that has more behind it, the next page is asked for.
    fn rows_seen(&mut self, seen: std::ops::Range<usize>) -> bool {
        const NEAR: usize = 3;
        let rows = self.rows.clone();
        if seen.start <= NEAR
            && let Some(Row::Older { before }) = rows.first()
        {
            self.load_older(*before);
        }
        if seen.end.saturating_add(NEAR) >= rows.len()
            && let Some(Row::Newer { after }) = rows.last()
        {
            self.load_newer(*after);
        }
        self.seen_rows = seen;
        self.watch_reactions();
        // Asking changes nothing that is drawn.
        false
    }

    /// The card of whoever a message is from or mentions (`use:person` on
    /// the web), in the channel on screen: beside the mention, the name or
    /// the picture that was pressed.
    pub(super) fn card_from_chat(&mut self, user: &str, tx: &Tx) {
        let Some((key, _)) = self.rows_for.clone() else {
            return;
        };
        let at = tx.link_rect().or_else(|| {
            tx.press_point()
                .map(|p| [p.window_x - p.x, p.window_y - p.y, p.w, p.h])
        });
        if let Some(at) = at {
            self.open_card(&key, user, super::members::CardAnchor::Rect(at));
        } else if let Some(focused) = tx.focused() {
            // Pressed from the keyboard: beside the name that has focus.
            self.open_card(
                &key,
                user,
                super::members::CardAnchor::Key(focused.to_owned()),
            );
        }
    }

    /// The menu of whoever a message is from or mentions, at a right
    /// click.
    pub(super) fn menu_from_chat(&mut self, user: &str, at: (f32, f32)) {
        if let Some((key, _)) = self.rows_for.clone() {
            self.open_person_menu(&key, user, at, None);
        }
    }

    /// Who reacted to the messages on screen is asked for, one message
    /// after the other, the newest first (that is where a reader of a chat
    /// looks): each is a request, and the server gives every member a
    /// budget. What is not on screen is not asked for.
    pub(super) fn watch_reactions(&mut self) {
        let Some((key, _)) = self.rows_for.clone() else {
            return;
        };
        let end = self.seen_rows.end.min(self.rows.len());
        let start = self.seen_rows.start.min(end);
        let ids: Vec<String> = self.rows[start..end]
            .iter()
            .rev()
            .filter_map(|row| match row {
                Row::Msg(m) if !m.reactions.is_empty() && !m.pending => Some(m.id.clone()),
                _ => None,
            })
            .take(super::reacted::WANTED)
            .collect();
        let Some(s) = self.server_mut(&key) else {
            return;
        };
        if s.status != crate::net::ConnStatus::Online || !s.has("react") {
            s.reacted.want(Vec::new());
            return;
        }
        s.reacted.want(ids);
        if let Some(id) = s.reacted.next(Instant::now()) {
            self.send(Cmd::Request {
                server: key,
                request: Request::ReactionsGet { id },
            });
        }
    }

    fn load_older(&mut self, before: i64) {
        let Some((key, channel)) = self.rows_for.clone() else {
            return;
        };
        let asked = format!("older:{channel}:{before}");
        let Some(s) = self.server_mut(&key) else {
            return;
        };
        if s.paging
            .as_ref()
            .is_some_and(|(p, since)| *p == asked && since.elapsed() < Duration::from_secs(5))
        {
            return;
        }
        s.paging = Some((asked, Instant::now()));
        self.send(Cmd::Request {
            server: key,
            request: Request::History {
                channel,
                before: Some(before),
                after: None,
                around: None,
                limit: Some(50),
            },
        });
    }

    fn load_newer(&mut self, after: i64) {
        let Some((key, channel)) = self.rows_for.clone() else {
            return;
        };
        let asked = format!("newer:{channel}:{after}");
        let Some(s) = self.server_mut(&key) else {
            return;
        };
        if s.paging
            .as_ref()
            .is_some_and(|(p, since)| *p == asked && since.elapsed() < Duration::from_secs(5))
        {
            return;
        }
        s.paging = Some((asked, Instant::now()));
        self.send(Cmd::Request {
            server: key,
            request: Request::History {
                channel,
                before: None,
                after: Some(after),
                around: None,
                limit: Some(50),
            },
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn footer(
        &self,
        key: &str,
        channel: &str,
        label: &str,
        can_send: bool,
        can_attach: bool,
        timed_out: Option<i64>,
        _cx: &mut Cx<Client>,
    ) -> El {
        let th = &self.th;
        let mut footer = col().px(S5).pt(S2).pb(S5);
        // What one looks at is old, or scrolled away from the newest: the
        // way back. Said where one may only read as well.
        let newer = self.server(key).is_some_and(|s| s.newer_missing(channel));
        if newer || self.more.away {
            let (k, c) = (key.to_owned(), channel.to_owned());
            footer = footer.child(
                row()
                    .key("chat-present")
                    .reachable()
                    .w_full()
                    .pb(S2)
                    .justify_center()
                    .gap(S1)
                    .cursor(Cursor::Pointer)
                    .children(super::i18n::parts(&t("chat.jumpPresent")).into_iter().map(
                        |(tag, words)| {
                            if tag.is_some() {
                                underlined(words, th.text_2)
                            } else {
                                parts::small(words, th.text_3)
                            }
                        },
                    ))
                    .on_press_tx(move |s: &mut Client, tx| {
                        if newer {
                            s.jump_present(&k, &c, tx);
                        } else {
                            // All of it is loaded: the list goes to its end.
                            s.more.away = false;
                            s.trace(|| "away false".into());
                            tx.scroll_to_bottom(LIST);
                        }
                    }),
            );
        }
        if let Some(notice) = self.notice() {
            footer = footer.child(
                row()
                    .px(S3)
                    .pb(S2)
                    .child(parts::notice_text(notice, th).grow(1.0).shrink()),
            );
        }
        // Said and offered also where one may only read.
        // Where the line to write in is not drawn, it cannot keep the keys:
        // a field that is not in the window has none, and the window's own
        // keys (`Client::on_key`) go on working.
        if let Some(until) = timed_out {
            return footer.child(parts::hint(
                tp("chat.timedOut", &[("until", &time::full(until))]),
                th,
            ));
        }
        let stands = self.server(key).and_then(|s| s.standing(channel));
        footer = footer.children(
            stands
                .as_ref()
                .and_then(|stands| self.standing_view(key, channel, stands)),
        );
        if !can_send {
            // Why an encrypted one cannot be written in was just said.
            let said = stands.as_ref().is_some_and(|s| !s.writes);
            return footer.children((!said).then(|| parts::hint(t("chat.readOnly"), th)));
        }
        // "Message #general", as the web client says it.
        let placeholder = if self.eph {
            tp("chat.eph.placeholder", &[("label", label)])
        } else {
            tp("chat.composer.placeholder", &[("label", label)])
        };
        // Ephemeral, replying or editing: a line that says so, with a way out.
        let mode: Option<El> = if self.eph {
            let s = self.server(key);
            let dm = s.and_then(|s| s.dm_peer(channel)).is_some();
            let seals = s.and_then(|s| s.state.as_ref()?.seals(channel));
            let ttl = self.eph_ttl;
            let shown = EPH_TTLS
                .iter()
                .find(|(s, _)| *s == ttl)
                .map_or_else(String::new, |(_, k)| t(k));
            Some(
                mode_bar(
                    t(if stands.is_some() {
                        "encrypted.eph"
                    } else if seals == Some(true) {
                        "chat.eph.modeSealed"
                    } else if dm {
                        "chat.eph.modeDm"
                    } else {
                        "chat.eph.mode"
                    }),
                    Some(
                        row()
                            .center_y()
                            .gap(S2)
                            .child(parts::small(t("chat.eph.ttl"), th.text_2).nowrap())
                            .child(
                                parts::select("chat-eph-ttl", shown, th)
                                    .w(150.0)
                                    .min_h(28.0)
                                    .on_press(|s: &mut Client| {
                                        s.more.ttl_open = !s.more.ttl_open;
                                    }),
                            ),
                    ),
                    th,
                )
                .child(
                    parts::icon_btn("chat-stop-eph", "x", false, th)
                        .size(24.0, 24.0)
                        .named(t("common.cancel"))
                        .on_press(|s: &mut Client| s.toggle_eph()),
                ),
            )
        } else if self.editing.is_some() {
            Some(
                mode_bar(t("chat.editing"), None, th).child(
                    cancel_link("chat-stop-edit", th)
                        .on_press_tx(|s: &mut Client, tx| s.stop_editing(tx)),
                ),
            )
        } else if let Some((re, notify)) = self.replying.clone() {
            let state = self.server(key).and_then(|s| s.state.as_ref());
            let author = state
                .and_then(|st| st.log(channel))
                .and_then(|l| l.messages.iter().find(|m| m.id == re))
                .map(|m| m.author.clone());
            let name = author
                .as_ref()
                .and_then(|a| state.map(|st| cut(&st.name_of(a), 64)))
                .unwrap_or_default();
            let offer_notify = author
                .as_ref()
                .is_some_and(|a| state.is_some_and(|st| *a != st.me.id))
                && self.server(key).is_some_and(|s| s.has("mention"));
            Some(
                mode_bar(
                    tp("chat.replying", &[("name", &name)]),
                    offer_notify.then(|| {
                        parts::check_with(
                            "chat-reply-notify",
                            parts::small(t("chat.notify"), th.text_2),
                            notify,
                            th,
                        )
                        // As tall as the line it stands in (`.mode`).
                        .min_h(0.0)
                        .gap(S2)
                        .on_press(|s: &mut Client| {
                            if let Some((_, n)) = &mut s.replying {
                                *n = !*n;
                            }
                        })
                    }),
                    th,
                )
                .child(
                    cancel_link("chat-stop-reply", th).on_press(|s: &mut Client| s.replying = None),
                ),
            )
        } else {
            None
        };
        footer = footer.children(mode);
        // The choices of how long an ephemeral message is shown for.
        if self.eph && self.more.ttl_open {
            let options = EPH_TTLS
                .iter()
                .map(|(seconds, key)| {
                    let seconds = *seconds;
                    parts::select_option(
                        format!("chat-eph-ttl-{seconds}"),
                        t(key),
                        seconds == self.eph_ttl,
                        th,
                    )
                    .on_press(move |s: &mut Client| {
                        s.eph_ttl = seconds;
                        s.more.ttl_open = false;
                        s.composer.focused = true;
                    })
                })
                .collect();
            footer = footer.child(
                parts::select_list("chat-eph-ttl", options, th)
                    .modal(true, |s: &mut Client| s.more.ttl_open = false),
            );
        }
        // A file waiting to go: its name, how it stands, whether it is
        // covered, and the way to take it back.
        let chip = |name: &str, state: String, failed: bool, cover: El, remove: El| {
            row()
                .center_y()
                .gap(S2)
                .child(icon("file", 14.0, th.text_3))
                .child(parts::small(cut(name, 80), th.text).truncate().max_w(220.0))
                .child(parts::small(state, if failed { th.danger } else { th.text_3 }).nowrap())
                .child(cover)
                .child(remove.size(22.0, 22.0))
        };
        // Files picked for an ephemeral message: read when it is sent.
        if self.eph && !self.eph_picks.is_empty() {
            let mut chips = col().gap(S1).px(S4).pb(S2);
            for (i, (pick, size)) in self.eph_picks.iter().enumerate() {
                chips = chips.child(chip(
                    &pick.name,
                    self::size(*size),
                    false,
                    parts::check(
                        format!("chat-eph-sp-{i}"),
                        t("chat.spoiler"),
                        pick.spoiler,
                        th,
                    )
                    .on_press(move |s: &mut Client| {
                        if let Some((p, _)) = s.eph_picks.get_mut(i) {
                            p.spoiler = !p.spoiler;
                        }
                    }),
                    parts::icon_btn(format!("chat-eph-rm-{i}"), "x", false, th)
                        .named(tp("chat.file.remove", &[("name", &pick.name)]))
                        .on_press(move |s: &mut Client| {
                            if i < s.eph_picks.len() {
                                s.eph_picks.remove(i);
                            }
                        }),
                ));
            }
            footer = footer.child(chips);
        }
        // Files on their way.
        let here: Vec<&Attachment> = self
            .attachments
            .iter()
            .filter(|a| a.server == key && a.channel == channel && a.dir.is_none())
            .collect();
        if !here.is_empty() && self.server(key).is_some_and(|s| s.has("files_ttl")) {
            let keep = self.more.keep;
            let shown = KEEPS
                .iter()
                .find(|(s, _)| *s == keep)
                .map_or_else(String::new, |(_, k)| t(k));
            footer = footer.child(
                row()
                    .center_y()
                    .gap(S2)
                    .px(S4)
                    .pb(S2)
                    .child(parts::small(t("chat.file.keep"), th.text_2).nowrap())
                    .child(
                        parts::select("chat-keep", shown, th)
                            .label(t("chat.file.keep"))
                            .w(150.0)
                            .min_h(28.0)
                            .on_press(|s: &mut Client| s.more.keep_open = !s.more.keep_open),
                    ),
            );
            if self.more.keep_open {
                let options = KEEPS
                    .iter()
                    .map(|(seconds, key)| {
                        let seconds = *seconds;
                        parts::select_option(
                            format!("chat-keep-{seconds}"),
                            t(key),
                            seconds == keep,
                            th,
                        )
                        .on_press(move |s: &mut Client| {
                            s.more.keep = seconds;
                            s.more.keep_open = false;
                            s.composer.focused = true;
                            s.trace(|| format!("keep files {seconds}"));
                        })
                    })
                    .collect();
                footer = footer.child(
                    parts::select_list("chat-keep", options, th)
                        .modal(true, |s: &mut Client| s.more.keep_open = false),
                );
            }
        }
        if !here.is_empty() {
            let mut chips = col().gap(S1).px(S4).pb(S2);
            for a in here {
                let local = a.local;
                let state = match &a.progress {
                    Progress::Sending { sent, total } if *total > 0 => {
                        format!("{} %", sent.saturating_mul(100) / total)
                    }
                    Progress::Sending { .. } => "…".into(),
                    Progress::Done(_) => "✓".into(),
                    Progress::Failed(why) => cut(why, 80),
                };
                chips = chips.child(chip(
                    &a.name,
                    state,
                    matches!(a.progress, Progress::Failed(_)),
                    parts::check(format!("chat-sp-{local}"), t("chat.spoiler"), a.spoiler, th)
                        .on_press(move |s: &mut Client| {
                            if let Some(a) = s.attachments.iter_mut().find(|a| a.local == local) {
                                a.spoiler = !a.spoiler;
                            }
                        }),
                    parts::icon_btn(format!("chat-rm-{local}"), "x", false, th)
                        .named(tp("chat.file.remove", &[("name", &a.name)]))
                        .on_press(move |s: &mut Client| {
                            s.attachments.retain(|a| a.local != local);
                            s.send(Cmd::CancelUpload(local));
                        }),
                ));
            }
            footer = footer.child(chips);
        }
        // Whom to mention.
        if let Some(mention) = &self.mention {
            // A list of options the line chooses from, as the web's is: a
            // press on one leaves the keys in the line, and the entries
            // are not reached by Tab (Tab takes the one that is lit).
            let mut pop = parts::popover(th)
                .role("listbox")
                .label(t("chat.mention.label"))
                .preserve_focus_on_press(true)
                .pin(Some(S5), None, Some(S5), Some(80.0));
            for (i, (id, name)) in mention.candidates.iter().enumerate() {
                // As the web's list: a person with the start of their key,
                // which also tells namesakes apart; `@everyone` and `@here`
                // with whom they reach.
                let hint = match id.as_str() {
                    "@everyone" => text(t("chat.mention.all")).font(TEXT_S),
                    "@here" => text(t("chat.mention.here")).font(TEXT_S),
                    _ => text(id.chars().take(6).collect::<String>()).font(TEXT_S.mono()),
                };
                let mut item = parts::menu_item(
                    format!("chat-mention-{i}"),
                    None,
                    format!("@{name}"),
                    false,
                    th,
                )
                .role("option")
                .focusable(false)
                .child(row().grow(1.0))
                .child(hint.color(th.text_3));
                if i == mention.index {
                    item = item.fill(th.fill_hover);
                }
                pop = pop.child(item.on_press_tx(move |s: &mut Client, tx| {
                    if let Some(m) = &mut s.mention {
                        m.index = i;
                    }
                    s.mention_pick(tx);
                    // The press took the keys; the line has them back.
                    s.composer.focused = true;
                }));
            }
            footer = footer.child(pop);
        }
        let has_files = if self.eph {
            !self.eph_picks.is_empty()
        } else {
            self.attachments
                .iter()
                .any(|a| a.server == key && a.channel == channel && a.dir.is_none())
        };
        let can_eph = self.editing.is_none() && self.server(key).is_some_and(|s| s.has("eph"));
        // The line itself: up to eight lines tall, then it scrolls. Enter
        // sends, Shift+Enter breaks the line (the field's own doing).
        let field = text_input(&self.composer, TEXT_M)
            .key(COMPOSER)
            .color(th.text)
            .selection_color(th.accent_soft)
            .placeholder(placeholder.trim(), th.text_3)
            // Named by what it asks for, as the web's `aria-label` does.
            .label(placeholder.trim())
            .on_edit(|s: &mut Client| &mut s.composer)
            .on_input_change(|s: &mut Client, tx| {
                // As long as the server takes a message, and no longer.
                let limit = s.active_server().map_or(0, |sv| sv.content_limit());
                parts::cap(&mut s.composer, limit);
                s.composer_changed(tx);
            })
            // The list follows the caret: a click, the arrows, Home and
            // End ask again whom it is for.
            .on_input_selection(|s: &mut Client, tx| s.composer_changed(tx))
            // Files and a picture on the clipboard are attached.
            .on_input_paste(|s: &mut Client, content, tx| s.pasted(content, tx))
            .on_submit(|s: &mut Client, tx| {
                if !s.mention_pick(tx) {
                    s.send_line(tx);
                }
            })
            .on_input_key(|s: &mut Client, e: &KeyEvent, tx| match e.key {
                // Up in an empty line edits the last message; with the
                // list of mentions open, Up and Down move in it and Tab
                // takes from it.
                rune::Key::Up if s.mention.is_some() || s.composer.text.is_empty() => {
                    s.edit_last(tx);
                    true
                }
                rune::Key::Down if s.mention.is_some() => {
                    s.mention_down(tx);
                    true
                }
                rune::Key::Tab => s.mention_pick(tx),
                _ => false,
            })
            // The list is for as long as the line has the keys
            // (`onblur` in `Chat.svelte`).
            .on_focus_change(|s: &mut Client, focused, _tx| {
                if !focused {
                    s.mention = None;
                }
            });
        // The entry that is lit is the one the line's keys are on, for
        // whoever listens (`aria-selected` there).
        let field = match &self.mention {
            Some(m) => field.active_descendant(format!("chat-mention-{}", m.index)),
            None => field,
        };
        let field = rune::auto_grow(field, 1, 8)
            // `auto_grow` names its room "scroll"; keys are the window's.
            .key("chat-composer-scroll");
        let mut bar = row()
            .key("chat-composer-bar")
            .items_end()
            .gap(S2)
            .pl(S4)
            .pr(S2)
            .py(S2)
            .min_h(48.0)
            .radius(RADIUS)
            .fill(th.fill)
            .border_layout()
            .on_press(|s: &mut Client| s.composer.focused = true);
        // Writing that will not stay looks unlike writing that will: a
        // thin dashed line (`.composer.eph`), whether the line has the keys
        // or not; else the ring the keys make.
        // The ring is outside the box, over the page (`outline`), so the
        // field's ground does not show through it: two points out from the
        // padding box, past the border of two.
        let ring = !self.eph && self.composer.focused;
        bar = if self.eph {
            bar.border(1.0, th.text_3).border_dash(4.0, 3.0)
        } else {
            bar.border(2.0, transparent())
        };
        if can_attach {
            bar = bar.child(
                parts::icon_btn("chat-attach", "clip", false, th)
                    .named(t("chat.attach"))
                    .on_press_tx(|s: &mut Client, tx| s.pick_files(tx)),
            );
        }
        if can_eph {
            bar = bar.child(
                parts::icon_btn_c(
                    "chat-eph-toggle",
                    "timer",
                    if self.eph { th.accent } else { th.text_3 },
                    th,
                )
                .named(t("chat.eph.toggle"))
                .on_press(|s: &mut Client| s.toggle_eph()),
            );
        }
        // One line stands in the middle of a button's height beside it.
        bar = bar.child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .min_h(H_ICON)
                .center_y()
                .child(field),
        );
        // Close to as long as a message may be: how many characters are left.
        let limit = self.server(key).map_or(0, |s| s.content_limit());
        if let Some(left) = chars_left(self.composer.text.chars().count(), limit) {
            bar = bar.child(
                row().min_h(H_ICON).center_y().child(
                    parts::small(left.to_string(), th.text_3)
                        .key("chat-left")
                        .nowrap(),
                ),
            );
        }
        if !self.composer.text.is_empty() || has_files {
            bar = bar.child(
                parts::icon_btn_c("chat-send", "send", th.accent, th)
                    .named(t("chat.send"))
                    .on_press_tx(|s: &mut Client, tx| s.send_line(tx)),
            );
        }
        // With a line of commands above it the two are one box, as the
        // web's composer is with its line of formats.
        let commands = self.command_line(key, channel);
        if commands.is_some() {
            bar = bar.corners([0.0, 0.0, RADIUS, RADIUS]);
        }
        // It has a key, or a list that opens above it would make it another
        // box, and the line in it would lose the keys.
        let mut whole = col()
            .key("chat-composer-box")
            .w_full()
            .children(commands)
            .child(bar);
        if ring {
            whole = whole.child(
                el().pin(Some(-2.0), Some(-2.0), Some(-2.0), Some(-2.0))
                    .radius(RADIUS + 2.0)
                    .border(2.0, th.accent_soft),
            );
        }
        footer.child(whole)
    }

    /// Sends what stands in the line, and empties it if it went.
    fn send_line(&mut self, tx: &mut Tx) {
        let text = self.composer.text.clone();
        if self.submit(&text, tx) {
            self.composer.clear();
            self.mention = None;
        }
    }
}

impl MsgRow {
    /// A number that changes when anything drawn of the row does.
    fn signature(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.id.hash(&mut h);
        self.name.hash(&mut h);
        self.tag.hash(&mut h);
        self.face.is_some().hash(&mut h);
        self.face_hash.hash(&mut h);
        self.head.hash(&mut h);
        self.time.hash(&mut h);
        // The blocks are what the text reads as: its number stands for
        // them, where writing them all out for every row took longer than
        // everything else about it.
        self.text.hash(&mut h);
        (self.verified, self.clear, self.waits).hash(&mut h);
        self.shut.hash(&mut h);
        self.edited.hash(&mut h);
        self.pending.hash(&mut h);
        self.failed.hash(&mut h);
        self.reactions.hash(&mut h);
        self.reactions_checked.hash(&mut h);
        self.quote.as_ref().map(|q| &q.text).hash(&mut h);
        for f in &self.files {
            f.hash.hash(&mut h);
            f.removed.hash(&mut h);
            f.picture.is_some().hash(&mut h);
            f.failed.hash(&mut h);
            f.filed.hash(&mut h);
            format!("{:?}", f.played).hash(&mut h);
        }
        self.ping.hash(&mut h);
        self.marked.hash(&mut h);
        self.editing.hash(&mut h);
        (
            self.can_edit,
            self.can_delete,
            self.can_react,
            self.can_reply,
        )
            .hash(&mut h);
        self.blocked.hash(&mut h);
        self.expanded.hash(&mut h);
        self.names.hash(&mut h);
        self.revealed.hash(&mut h);
        self.game.hash(&mut h);
        (self.bot, self.can_say).hash(&mut h);
        self.cmds.hash(&mut h);
        h.finish()
    }
}

impl EphRow {
    fn signature(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.m.signature().hash(&mut h);
        self.left.hash(&mut h);
        for f in &self.files {
            (&f.name, f.got, f.data.is_some(), &f.error, f.covered).hash(&mut h);
            f.picture.as_ref().map(|(_, w, h)| (*w, *h)).hash(&mut h);
            (f.film, format!("{:?}", f.played)).hash(&mut h);
        }
        (&self.status, &self.failed, self.sending).hash(&mut h);
        h.finish()
    }
}

/// `m:ss`, or `h:mm:ss` from an hour on.
fn countdown(left: Duration) -> String {
    let s = left.as_secs() + u64::from(left.subsec_nanos() > 0);
    let (h, m, s) = (s / 3600, s % 3600 / 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

impl Client {
    fn eph_row(
        &self,
        key: &str,
        e: &EphItem,
        state: &schatter_core::State,
        me: &str,
        now: Instant,
    ) -> EphRow {
        let content = cut(&e.content, markup::MAX_TEXT);
        // Cut as an ordinary message is, with the same "show more".
        let expanded = self.expanded.contains(&e.id);
        let (shown, long) = shortened(content.clone(), expanded);
        let names: BTreeMap<String, String> = markup::mentions(&content)
            .into_iter()
            .take(50)
            .map(|id| {
                let name = state.name_of(&id);
                (id, cut(&name, 64))
            })
            .collect();
        let m = MsgRow {
            id: e.id.clone(),
            author: e.author.clone(),
            name: cut(&state.name_of(&e.author), 64),
            tag: self
                .shared_of(state)
                .contains(&e.author)
                .then(|| short_id(&e.author)),
            bot: state.is_bot(&e.author),
            cmds: Vec::new(),
            can_say: false,
            face: None,
            face_hash: state.members.get(&e.author).and_then(|m| m.avatar.clone()),
            head: true,
            // Only for a copy: "Name (time): text".
            time: time::clock(e.at),
            full: String::new(),
            blocks: self.parsed.borrow_mut().get(&format!("e:{}", e.id), &shown),
            text: text_sig(&shown),
            verified: true,
            clear: state.seals(&e.channel) == Some(true) && e.seal == Seal::Plain,
            shut: (e.seal == Seal::Shut).then(|| t("chat.sealed.shut")),
            shut_why: schatter_proto::is_enc_channel(&e.channel),
            waits: false,
            edited: None,
            pending: false,
            failed: None,
            reactions: Vec::new(),
            reactions_checked: false,
            quote: None,
            files: Vec::new(),
            ping: false,
            marked: false,
            editing: false,
            mine: e.author == me,
            can_edit: false,
            can_delete: false,
            can_react: false,
            can_reply: false,
            blocked: false,
            long,
            expanded,
            names,
            me: me.to_owned(),
            revealed: self
                .revealed
                .iter()
                .filter(|r| r.starts_with(&e.id))
                .cloned()
                .collect(),
            game: None,
            sig: 0,
        };
        let files: Vec<EphFileRow> = e
            .files
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let covered = f.spoiler && !self.revealed.contains(&format!("{}:eph{i}", e.id));
                // A picture, by its type and its first bytes, once it is
                // whole: decoded off this thread, as small as it is drawn.
                let picture = (!covered
                    && f.mime.starts_with("image/")
                    && f.data.as_ref().is_some_and(|d| crate::fetch::is_picture(d)))
                .then(|| {
                    let wanted = Wanted::Eph {
                        server: key.to_owned(),
                        id: e.id.clone(),
                        author: e.author.clone(),
                        file: i,
                        whole: false,
                    };
                    let pixels = self.picture(wanted.clone())?;
                    let (w, h) = self.picture_source(&wanted)?;
                    Some((pixels, w, h))
                })
                .flatten();
                // By what its sender signed, as in any message.
                let film = (!covered && f.data.is_some())
                    .then(|| crate::fetch::played_type(&f.mime, &f.name))
                    .flatten()
                    .map(|m| m.starts_with("video/"));
                let play = eph_key(key, &e.author, &e.id, i);
                EphFileRow {
                    film,
                    played: film.and_then(|_| self.more.played.get(&play).cloned()),
                    key: play,
                    name: f.name.clone(),
                    size: f.size,
                    got: f.got,
                    data: f.data.clone(),
                    error: f.error.clone(),
                    covered,
                    picture,
                }
            })
            .collect();
        let status = e.mine.then(|| match e.to {
            None => t("chat.eph.sending"),
            Some(to) if e.sending => {
                let total = e.files.iter().fold(0u64, |n, f| n.saturating_add(f.size));
                let sent = e.files.iter().fold(0u64, |n, f| n.saturating_add(f.got));
                tn(
                    "chat.eph.sendingFiles",
                    to as i64,
                    &[("done", &size(sent)), ("size", &size(total))],
                )
            }
            Some(0) => t("chat.eph.reachedNobody"),
            Some(to) => tn("chat.eph.reached", to as i64, &[]),
        });
        let mut row = EphRow {
            m,
            server: key.to_owned(),
            left: countdown(e.until.saturating_duration_since(now)),
            files,
            status,
            failed: e.failed.clone(),
            sending: e.mine && e.sending && !e.files.is_empty(),
            sig: 0,
        };
        row.sig = row.signature();
        row
    }

    /// Files picked while writing an ephemeral message: kept where they
    /// are until it is sent, and held to what the server takes.
    fn attach_eph(&mut self, key: &Key, paths: Vec<std::path::PathBuf>, _tx: &mut Tx) {
        let limits = self
            .server(key)
            .and_then(|s| s.state.as_ref())
            .map(|st| st.server.limits)
            .unwrap_or_default();
        let most = limits.eph_files.min(schatter_core::ephemeral::MAX_BYTES);
        let count = limits
            .files_per_msg
            .min(schatter_core::ephemeral::MAX_FILES);
        for path in paths {
            if self.eph_picks.len() >= count {
                self.say_notice(tn("chat.filesMost", count as i64, &[]));
                break;
            }
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let size = std::fs::metadata(&path).map_or(0, |m| m.len());
            if size == 0 {
                self.say_notice(tp("chat.file.empty", &[("name", &cut(&name, 80))]));
                continue;
            }
            let total: u64 = self.eph_picks.iter().map(|(_, s)| *s).sum();
            if total.saturating_add(size) > most {
                self.say_notice(tp("chat.eph.tooLarge", &[("size", &self::size(most))]));
                continue;
            }
            if self.eph_picks.iter().any(|(p, _)| p.path == path) {
                self.say_notice(t("chat.file.duplicate"));
                continue;
            }
            self.eph_picks.push((
                crate::net::EphPick {
                    path,
                    name: schatter_core::ephemeral::file_name(&name),
                    spoiler: false,
                },
                size,
            ));
        }
    }

    /// Enter while writing an ephemeral message: it goes, and stands here
    /// as ours until its time is up.
    fn submit_eph(&mut self, key: &Key, channel: &str, text: &str, _tx: &mut Tx) -> bool {
        let text = self.resolve_mentions(text.trim());
        if text.is_empty() && self.eph_picks.is_empty() {
            return false;
        }
        if text.chars().count() > self.server(key).map_or(0, |s| s.content_limit()) {
            self.say_notice(t("chat.message.tooLong"));
            return false;
        }
        let Ok(id) = schatter_core::new_id() else {
            return false;
        };
        let ttl = self.eph_ttl;
        let picks: Vec<(crate::net::EphPick, u64)> = std::mem::take(&mut self.eph_picks);
        // Until it is known to have gone: should it be refused, it comes
        // back into the line.
        self.more.eph_sent.truncate(7);
        self.more.eph_sent.insert(
            0,
            (id.clone(), channel.to_owned(), text.clone(), picks.clone()),
        );
        let me = self.me_on(key);
        let Some(s) = self.server_mut(key) else {
            return false;
        };
        if s.ephemeral.len() >= 200 {
            s.ephemeral.remove(0);
        }
        let seal = match s.state.as_ref().and_then(|st| st.seals(channel)) {
            _ if schatter_proto::is_enc_channel(channel) => Seal::Open,
            Some(true) => Seal::Open,
            _ => Seal::Plain,
        };
        s.ephemeral.push(EphItem {
            id: id.clone(),
            channel: channel.to_owned(),
            author: me,
            content: text.clone(),
            at: time::now_ms(),
            until: Instant::now() + Duration::from_secs(u64::from(ttl)),
            files: picks
                .iter()
                .map(|(p, size)| super::EphFile {
                    name: p.name.clone(),
                    size: *size,
                    // Ours are not kept here, and not shown as pictures.
                    mime: String::new(),
                    spoiler: p.spoiler,
                    got: 0,
                    data: None,
                    error: None,
                })
                .collect(),
            mine: true,
            to: None,
            // Until the server answers, a message without files is only
            // waited for: there is nothing of it to stop.
            sending: !picks.is_empty(),
            failed: None,
            seal,
        });
        s.drafts.remove(channel);
        self.send(Cmd::Ephemeral {
            server: key.clone(),
            channel: channel.to_owned(),
            id,
            text,
            files: picks.into_iter().map(|(p, _)| p).collect(),
            strip_location: self.prefs.strip_location,
            ttl,
        });
        self.mention = None;
        self.rebuild();
        true
    }

    /// Forgets an ephemeral message here and now; one of ours that is
    /// still sending stops.
    fn dismiss_eph(&mut self, id: &str) {
        let Some((key, _)) = self.rows_for.clone() else {
            return;
        };
        let stop = self
            .server(&key)
            .and_then(|s| s.ephemeral.iter().find(|e| e.id == id))
            .is_some_and(|e| e.mine && e.sending);
        if stop {
            self.send(Cmd::EphCancel {
                server: key.clone(),
                id: id.to_owned(),
            });
        }
        if let Some(s) = self.server_mut(&key) {
            s.ephemeral.retain(|e| e.id != id);
        }
        self.forget_gone_eph();
        self.rebuild();
    }

    fn stop_eph(&mut self, id: &str) {
        let Some((key, _)) = self.rows_for.clone() else {
            return;
        };
        if let Some(e) = self
            .server_mut(&key)
            .and_then(|s| s.eph_mut(id))
            .filter(|e| e.mine && e.sending)
        {
            e.sending = false;
            e.failed = Some(t("chat.eph.stopped"));
        } else {
            return;
        }
        self.send(Cmd::EphCancel {
            server: key,
            id: id.to_owned(),
        });
        self.rebuild();
    }

    /// Asks where to keep a file of an ephemeral message, and writes it
    /// there: the only way any of it reaches the disk.
    pub(super) fn save_eph(&mut self, name: String, data: std::sync::Arc<Vec<u8>>, tx: &mut Tx) {
        let dir = crate::fetch::downloads();
        let suggested = crate::fetch::safe_name(&name);
        let options = rune::FileDialogOptions {
            directory: Some(dir),
            file_name: Some(suggested),
            ..Default::default()
        };
        tx.save_file(options, move |s: &mut Client, picked, _| {
            if let Some(to) = s.file_picked(picked) {
                s.send(Cmd::SaveBytes { name, data, to });
            }
        });
    }
}

fn eph_message(e: Rc<EphRow>, th: &Theme) -> El {
    let id = e.m.id.clone();
    // The person's card on a press of face or name, their menu on a right
    // click, as under a message.
    let (by_card, by_menu) = (e.m.author.clone(), e.m.author.clone());
    let gutter = row().w(36.0).justify_center().pt(2.0).child(
        el().key(format!("chat-eph-face-{id}"))
            .cursor(Cursor::Pointer)
            .child(parts::avatar(
                Face {
                    user: &e.m.author,
                    name: &e.m.name,
                    picture: e.m.face.clone(),
                    size: 36.0,
                    online: true,
                    speaking: false,
                    bot: e.m.bot,
                },
                th,
            ))
            .has_popup(rune::HasPopup::Dialog)
            .on_background_press_tx({
                let author = by_card.clone();
                move |s: &mut Client, tx| s.card_from_chat(&author, tx)
            })
            .on_secondary_press({
                let author = by_menu.clone();
                move |s: &mut Client, p, _tx| s.menu_from_chat(&author, (p.x, p.y))
            }),
    );
    let mut head = row()
        .center_y()
        .gap(S2)
        .min_h(28.0)
        .child(
            text(e.m.name.clone())
                .key(format!("chat-eph-author-{id}"))
                .font(weight(TEXT_M, MEDIUM))
                .color(th.text)
                .nowrap()
                .cursor(Cursor::Pointer)
                .has_popup(rune::HasPopup::Dialog)
                .reachable()
                .on_press_tx(move |s: &mut Client, tx| s.card_from_chat(&by_card, tx))
                .on_secondary_press(move |s: &mut Client, p, _tx| {
                    s.menu_from_chat(&by_menu, (p.x, p.y))
                }),
        )
        .children(e.m.tag.clone().map(|tag| name_tag(tag, th)))
        .children(e.m.bot.then(|| bot_tag(th.text_3)))
        .child(
            row()
                .key(format!("chat-eph-tag-{id}"))
                .center_y()
                .gap(S1)
                .help(t("chat.eph.explain"))
                .child(icon("timer", 14.0, th.text_3))
                .child(parts::small(t("chat.eph.label"), th.text_3).nowrap())
                .child(parts::small(e.left.clone(), th.text_3).nowrap()),
        )
        .children(e.m.clear.then(|| {
            parts::small(t("chat.sealed.clear"), th.text_3)
                .key(format!("chat-eph-clear-{id}"))
                .nowrap()
                .help(t("chat.sealed.clearWhy"))
        }))
        .child(el().grow(1.0));
    if e.sending {
        let id = id.clone();
        head = head.child(
            underlined(t("chat.eph.stop"), th.text_2)
                .key(format!("chat-eph-stop-{id}"))
                .reachable()
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut Client| s.stop_eph(&id)),
        );
    }
    {
        let id = id.clone();
        head = head.child(
            parts::icon_btn(format!("chat-eph-x-{id}"), "x", false, th)
                .size(24.0, 24.0)
                .named(t("chat.eph.dismiss"))
                .on_press(move |s: &mut Client| s.dismiss_eph(&id)),
        );
    }
    let mut body = col().grow(1.0).min_w(0.0).child(head);
    if let Some(words) = &e.m.shut {
        body = body.child(shut_line(&e.m, words, th.text_3));
    } else if !e.m.blocks.is_empty() {
        body = body.child(super::rich::blocks(&e.m, th));
    }
    if e.m.long {
        body = body.child(more_toggle(&e.m, th));
    }
    if !e.files.is_empty() {
        let mut files = row().flex_wrap().gap(S2).pt(S1);
        // The pictures that came, for the viewer.
        let shown: Rc<Vec<(usize, String, u64)>> = Rc::new(
            e.files
                .iter()
                .enumerate()
                .filter(|(_, f)| f.picture.is_some())
                .map(|(i, f)| (i, f.name.clone(), f.size))
                .collect(),
        );
        for (i, f) in e.files.iter().enumerate() {
            if let Some((pixels, w, h)) = &f.picture {
                // As large as it is, in a box of at most 400 × 300.
                let (w, h) = (*w as f32, *h as f32);
                let scale = (400.0 / w).min(300.0 / h).min(1.0);
                let (bw, bh) = ((w * scale).max(16.0), (h * scale).max(16.0));
                let (shown, author) = (shown.clone(), e.m.author.clone());
                let id = id.clone();
                files = files.child(
                    el().key(format!("chat-eph-pic-{id}-{i}"))
                        .role("button")
                        .focusable(true)
                        .press_on_return()
                        .size(bw, bh)
                        .radius(RADIUS_S)
                        .clip_rounded(RADIUS_S)
                        .cursor(Cursor::Pointer)
                        .named(tp("chat.file.open", &[("name", &f.name)]))
                        .child(el().size(bw, bh).pixels_fit(pixels, rune::SurfaceFit::Fill))
                        .on_press_tx(move |s: &mut Client, tx| {
                            let Some((server, _)) = s.rows_for.clone() else {
                                return;
                            };
                            let at = shown.iter().position(|(n, _, _)| *n == i).unwrap_or(0);
                            let pictures = shown
                                .iter()
                                .map(|(n, name, size)| {
                                    let eph = |whole| Wanted::Eph {
                                        server: server.clone(),
                                        id: id.clone(),
                                        author: author.clone(),
                                        file: *n,
                                        whole,
                                    };
                                    super::viewer::ViewPic {
                                        whole: eph(true),
                                        preview: Some(eph(false)),
                                        name: name.clone(),
                                        size: *size,
                                        given: None,
                                        save: super::viewer::Save::Eph {
                                            server: server.clone(),
                                            id: id.clone(),
                                            author: author.clone(),
                                            file: *n,
                                        },
                                    }
                                })
                                .collect();
                            if let Some(v) = super::viewer::Viewer::new(pictures, at) {
                                let opener = format!("chat-eph-pic-{id}-{i}");
                                s.open(super::Dialog::Picture(v.from(opener)), tx);
                            }
                        }),
                );
            }
            let state = match (&f.error, &f.data) {
                (Some(why), _) => cut(why, 80),
                // Ours, on its way: how much of it is.
                (None, _) if e.m.mine && e.sending => {
                    format!("{} %", f.got.saturating_mul(100) / f.size.max(1))
                }
                (None, Some(_)) => size(f.size),
                (None, None) if e.m.mine && !e.sending => size(f.size),
                (None, None) => format!("{} %", f.got.saturating_mul(100) / f.size.max(1)),
            };
            let mut tile = row()
                .key(format!("chat-eph-file-{id}-{i}"))
                .center_y()
                .gap(S2)
                .px(S3)
                .py(S2)
                .max_w(360.0)
                .radius(RADIUS_S)
                .fill(th.surface)
                .child(icon(
                    if f.film == Some(false) {
                        "music"
                    } else {
                        "file"
                    },
                    20.0,
                    th.text_3,
                ))
                .child(parts::small(f.name.clone(), th.text).truncate())
                .child(
                    parts::small(
                        state,
                        if f.error.is_some() {
                            th.danger
                        } else {
                            th.text_3
                        },
                    )
                    .nowrap(),
                );
            if f.covered {
                let id = id.clone();
                tile = tile.child(
                    underlined(t("chat.spoiler.reveal"), th.text_2)
                        .key(format!("chat-eph-sp-{id}-{i}"))
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut Client| {
                            s.revealed.insert(format!("{id}:eph{i}"));
                            s.rebuild();
                        }),
                );
            } else if let Some(data) = &f.data {
                if let Some(film) = f.film {
                    let (key, held) = (f.key.clone(), data.clone());
                    tile = tile.children(super::rich::play_button(
                        &format!("eph-{id}-{i}"),
                        &f.key,
                        &f.name,
                        f.played.as_ref(),
                        th,
                        move |s| {
                            s.send(Cmd::PlayHeld {
                                id: key.clone(),
                                film,
                                data: held.clone(),
                            })
                        },
                    ));
                }
                let (name, data) = (f.name.clone(), data.clone());
                tile = tile.child(
                    parts::icon_btn(format!("chat-eph-save-{id}-{i}"), "download", false, th)
                        .named(tp("chat.file.download", &[("name", &f.name)]))
                        .on_press_tx(move |s: &mut Client, tx| {
                            s.save_eph(name.clone(), data.clone(), tx)
                        }),
                );
            }
            let film = f.film == Some(true);
            let player = match &f.played {
                Some(Played::Now(now)) => Some(super::rich::player_box(
                    &format!("eph-{id}-{i}"),
                    now,
                    film.then(|| super::film::FilmView {
                        id: f.key.clone(),
                        name: f.name.clone(),
                        size: f.size,
                        save: super::viewer::Save::Eph {
                            server: e.server.clone(),
                            id: id.clone(),
                            author: e.m.author.clone(),
                            file: i,
                        },
                    }),
                    th,
                )),
                _ => None,
            };
            files = files.child(super::rich::with_player(
                player,
                film,
                tile,
                f.played.as_ref(),
                th,
            ));
        }
        body = body.child(files);
    }
    if let Some(why) = &e.failed {
        body = body.child(
            row()
                .center_y()
                .gap(S2)
                .child(icon("warning", 14.0, th.danger))
                .child(parts::small(why.clone(), th.danger).wrap().shrink()),
        );
    } else if let Some(status) = &e.status {
        body = body.child(parts::small(status.clone(), th.text_3).wrap());
    }
    // The bar at the start takes its two pixels of the row, as it did.
    col().w_full().pt(S4).child(
        row()
            .key(format!("chat-eph-row-{id}"))
            .w_full()
            .gap(S4)
            .px(S5)
            .py(S1)
            .fill(th.surface_side)
            .border_sides([0.0, 0.0, 0.0, 2.0], th.text_3)
            .border_layout()
            .child(gutter)
            .child(body),
    )
}

/// A message written here, as it stands in the log until the server has it.
fn pending_message(p: &Pending, channel: &str, me: &str, sealed: bool) -> Message {
    let now = time::now_ms();
    Message {
        seq: i64::MAX,
        id: p.id.clone(),
        channel: channel.to_owned(),
        author: me.to_owned(),
        content: p.text.clone(),
        meta: p.meta.clone(),
        ts: now,
        at: now,
        sig: String::new(),
        edit: None,
        reactions: Vec::new(),
        ping: false,
        files: Vec::new(),
        verified: true,
        seal: if sealed { Seal::Open } else { Seal::Plain },
        shut: None,
        epoch: None,
    }
}

/// The files a message names, and whether the server still has each.
fn meta_files(meta: &Value, m: &Message) -> Vec<FileView> {
    let Some(files) = meta.get("files").and_then(Value::as_array) else {
        return Vec::new();
    };
    // Counted by the server from when the message reached it (`parseTtl`);
    // ours has not yet.
    let ends = meta
        .get("ttl")
        .and_then(Value::as_i64)
        .filter(|s| (60..=30 * 86_400).contains(s) && m.seq != i64::MAX)
        .map(|s| m.at.saturating_add(s * 1000));
    files
        .iter()
        .take(20)
        .filter_map(|f| serde_json::from_value::<MetaFile>(f.clone()).ok())
        .filter(|f| f.h.len() == 64 && f.h.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(|f| {
            // Another name than the signed one, for a file that was
            // renamed in the file browser: shown only where it can be
            // written as it is (`filedAs`).
            let filed = m
                .files
                .iter()
                .find(|r| r.h == f.h)
                .map(|r| r.n.as_str())
                .filter(|n| {
                    *n != f.n && !n.is_empty() && n.len() <= 255 && crate::fetch::safe_name(n) == *n
                })
                .map(|n| cut(n, 120));
            FileView {
                removed: !m.files.iter().any(|r| r.h == f.h) && m.seq != i64::MAX,
                hash: f.h,
                // As it would be saved: a name that reads one way and is
                // written another is not shown as it came.
                name: cut(&crate::fetch::safe_name(&f.n), 120),
                size: f.s,
                // Of the whole name: its ending may be past the cut.
                mime: crate::fetch::played_type(&f.m, &f.n).unwrap_or_else(|| cut(&f.m, 100)),
                thumb: f
                    .t
                    .filter(|t| t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit())),
                width: f.w,
                height: f.ht,
                spoiler: f.sp,
                picture: None,
                failed: false,
                filed,
                ends,
                played: None,
            }
        })
        .collect()
}

/// `📎 name` or `📎 3 files`.
fn files_label(n: usize, first: &str) -> String {
    if n == 1 {
        format!("📎 {}", cut(first, 60))
    } else {
        format!(
            "📎 {n} {}",
            if super::i18n::language() == "de" {
                "Dateien"
            } else {
                "files"
            }
        )
    }
}

/// The start of a key beside a name that another person here bears too.
pub(super) fn name_tag(tag: String, th: &Theme) -> El {
    text(tag)
        .font(TEXT_S.mono())
        .color(th.text_3)
        .nowrap()
        .pb(1.0)
        .help(t("people.sameName"))
}

/// "bot", beside the name of one.
fn bot_tag(colour: Color) -> El {
    parts::small(t("people.bot"), colour).nowrap().pb(1.0)
}

fn mode_bar(label: String, extra: Option<El>, th: &Theme) -> El {
    row()
        .center_y()
        .gap(S2)
        .w_full()
        .px(S3)
        .pb(S2)
        .child(parts::small(label, th.text_2).wrap().grow(1.0).shrink())
        .children(extra)
}

/// Bytes as people read them: as the web's `formatBytes`, with one
/// decimal past a kilobyte.
pub fn size(n: u64) -> String {
    match n {
        0..1024 => format!("{n} B"),
        1024..1_048_576 => format!("{} KB", super::one_decimal(n as f32 / 1024.0)),
        _ => format!("{} MB", super::one_decimal(n as f32 / 1_048_576.0)),
    }
}

/// `size`, and past a thousand million bytes in GB, as the web's file
/// browser says how much is used of how much.
pub fn size_gb(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{} GB", super::one_decimal(n as f32 / 1e9))
    } else {
        size(n)
    }
}

/// What stands in the place of a message that does not open here: never
/// what came instead of its text.
fn shut_line(m: &MsgRow, words: &str, colour: Color) -> El {
    let line = row()
        .key(format!("chat-shut-{}", m.id))
        .center_y()
        .gap(S1)
        .child(icon("lock", 14.0, colour))
        .child(parts::small(words.to_owned(), colour).wrap().shrink());
    match m.shut_why {
        true => line,
        false => line.help(t("chat.sealed.shutWhy")),
    }
}

/// What the time in the gutter says when the pointer rests on it: the
/// whole time, and below it when the message was edited.
fn gutter_help(full: &str, edited: Option<&str>) -> String {
    match edited {
        Some(at) => format!("{full}\n{at}"),
        None => full.to_owned(),
    }
}

/// The time as the gutter of a row without a name shows it: the clock,
/// without "AM" or "PM", which would not fit there.
fn gutter_time(time: &str) -> &str {
    time.split(' ').next().unwrap_or(time)
}

/// Words with a line under them: something to press, said in the text.
/// The web's `.link` "Cancel" at the end of a line that says one replies
/// or edits.
fn cancel_link(key: &'static str, th: &Theme) -> El {
    underlined(t("common.cancel"), th.text_2)
        .key(key)
        .reachable()
        .cursor(Cursor::Pointer)
}

fn underlined(label: impl Into<String>, colour: Color) -> El {
    let label = label.into();
    let line = Span::new(0, label.len()).underline(colour);
    text(label).font(TEXT_S).color(colour).spans([line])
}

/// One message, drawn.
fn message(m: Rc<MsgRow>, th: &Theme) -> El {
    // The row is a hover group: the toolbar and the time in the gutter
    // show while it is pointed at.
    let menu_id = m.id.clone();
    let mut line = row()
        .key(format!("chat-row-{}", m.id))
        // Its menu, at the pointer: what the toolbar does, and more.
        .on_secondary_press(move |s: &mut Client, p, tx| {
            s.open_message_menu(
                MessageMenu {
                    id: menu_id.clone(),
                    ..MessageMenu::default()
                },
                (p.x, p.y),
                tx,
            )
        })
        .hover_group()
        .w_full()
        .gap(S4)
        .px(S5)
        .py(2.0)
        .hover_fill(th.surface_side);
    if m.ping {
        // The bar at the start is drawn inside the row and takes no room.
        line = line
            .fill(th.accent_soft)
            .border_sides([0.0, 0.0, 0.0, 3.0], th.accent);
    }
    if m.marked || m.editing {
        line = line.fill(th.accent_soft);
    }
    // Small words beside the message: fainter, but not too faint on a lit row.
    let quiet = super::rich::quiet(&m, th);
    let edited = m.beside_help();
    let edited = edited
        .as_ref()
        .map(|at| (at, super::rich::edited_at(m.head, m.blocked, &m.blocks)));
    let edited_el = |at: &String| {
        parts::small(m.beside().unwrap_or_default(), quiet)
            .key(format!("chat-edited-{}", m.id))
            .nowrap()
            .help(at.clone())
    };
    // The gutter: the picture, or the time when pointed at.
    let gutter = row().w(36.0).justify_center().pt(2.0);
    let gutter = if m.head {
        // The picture is a second way to the author's card, for the
        // pointer; the name is the first.
        let author = m.author.clone();
        gutter.child(
            el().key(format!("chat-face-{}", m.id))
                .cursor(Cursor::Pointer)
                .child(parts::avatar(
                    Face {
                        user: &m.author,
                        name: &m.name,
                        picture: m.face.clone(),
                        size: 36.0,
                        online: true,
                        speaking: false,
                        bot: m.bot,
                    },
                    th,
                ))
                .has_popup(rune::HasPopup::Dialog)
                .on_background_press_tx({
                    let author = author.clone();
                    move |s: &mut Client, tx| s.card_from_chat(&author, tx)
                })
                .on_secondary_press(move |s: &mut Client, p, _tx| {
                    s.menu_from_chat(&author, (p.x, p.y))
                }),
        )
    } else {
        // On the first line of the words, its baseline on theirs: the
        // text's line is 24 pixels high and holds 15-pixel letters, the
        // time's 19 and 12, so it stands half the difference of the lines
        // lower, and a pixel for the smaller letters. Only the clock, in
        // digits of one width: "00:00" fits the 36 pixels, " AM" would
        // not (the tooltip says it all).
        gutter
            .pt((super::rich::LINE_M - line_of(12.0)) / 2.0 + 1.0)
            .child(
                text(gutter_time(&m.time).to_owned())
                    .key(format!("chat-time-{}", m.id))
                    .font(text_of(12.0).features("'tnum' 1"))
                    .color(quiet)
                    .nowrap()
                    .group_opacity(0.0, 1.0)
                    // The day too, as the first row of the group says it,
                    // and when it was edited: the "(edited)" at the end of
                    // its words has no tooltip of its own, which would make
                    // it a stop of the keys.
                    .help(gutter_help(&m.full, m.beside_help().as_deref())),
            )
    };
    let mut body = col().grow(1.0).min_w(0.0);
    if m.head {
        // The name and the time stand on one line of writing: the smaller
        // one is lifted by what its line is shorter below.
        body = body.child(
            row()
                .items_end()
                .gap(S2)
                .child({
                    let author = m.author.clone();
                    text(m.name.clone())
                        .key(format!("chat-author-{}", m.id))
                        .font(weight(TEXT_M, MEDIUM))
                        .color(th.text)
                        .nowrap()
                        .cursor(Cursor::Pointer)
                        .has_popup(rune::HasPopup::Dialog)
                        .reachable()
                        .on_press_tx({
                            let author = author.clone();
                            move |s: &mut Client, tx| s.card_from_chat(&author, tx)
                        })
                        .on_secondary_press(move |s: &mut Client, p, _tx| {
                            s.menu_from_chat(&author, (p.x, p.y))
                        })
                })
                .children(m.tag.clone().map(|tag| name_tag(tag, th)))
                .children(m.bot.then(|| bot_tag(quiet)))
                .child(
                    parts::small(m.time.clone(), quiet)
                        .key(format!("chat-time-{}", m.id))
                        .nowrap()
                        .pb(1.0)
                        .help(m.full.clone()),
                )
                // "(edited)" with the time, as the time is said.
                .children(
                    edited
                        .filter(|(_, at)| *at == super::rich::Edited::Head)
                        .map(|(at, _)| edited_el(at).pb(1.0)),
                ),
        );
    }
    // What it replies to, under the name as on the web: pressed, the
    // list goes there, and pointed at it says so by its colour.
    if let Some(q) = &m.quote {
        let id = q.id.clone();
        body = body.child(
            row()
                .key(format!("chat-quote-{}", m.id))
                .reachable()
                .hover_group()
                .center_y()
                .gap(S1)
                .cursor(Cursor::Pointer)
                .child(icon("reply", 14.0, quiet).group_color(th.text_2))
                .child(
                    parts::small(q.text.clone(), quiet)
                        .group_color(th.text_2)
                        .truncate(),
                )
                .on_press_tx(move |s: &mut Client, tx| {
                    if let Some((key, channel)) = s.rows_for.clone() {
                        s.jump(&key, &channel, &id, tx);
                    }
                }),
        );
    }
    if m.blocked {
        let id = m.id.clone();
        body = body.child(
            parts::small(t("chat.blocked"), th.text_3)
                .key(format!("chat-blocked-{}", m.id))
                .reachable()
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut Client| {
                    s.revealed.insert(format!("{id}:blocked"));
                    s.rebuild();
                }),
        );
    } else {
        let mut said = col().child(if let Some(words) = &m.shut {
            shut_line(&m, words, quiet)
        } else {
            super::rich::blocks(&m, th)
        });
        if m.pending {
            said = said.opacity(0.55);
        }
        body = body.child(said);
        if m.long {
            body = body.child(more_toggle(&m, th));
        }
        if !m.files.is_empty() {
            body = body.child(super::rich::files(&m, th));
        }
        if let Some(game) = &m.game {
            body = body.child(super::game::invitation(&m.id, game, th));
        }
        if !m.cmds.is_empty() {
            body = body.child(super::commands::under(&m, th));
        }
    }
    // On a line of its own only where it has no words to follow: after
    // a block of code, under files alone. Inline, `rich::blocks` puts it.
    if let Some((at, super::rich::Edited::Line)) = edited {
        body = body.child(edited_el(at));
    }
    // Reactions, at the foot of the message.
    if !m.reactions.is_empty() {
        let mut chips = row().flex_wrap().gap(S1).pt(S1);
        for (emoji, n, mine, who) in &m.reactions {
            let (id, e, mine) = (m.id.clone(), emoji.clone(), *mine);
            let can = m.can_react;
            let checked = m.reactions_checked;
            let chip = parts::chip(format!("chat-r-{}-{emoji}", m.id), mine, th);
            // A count that is still the server's word has a broken edge and
            // a fainter number, until it is checked.
            let chip = if checked {
                chip
            } else {
                chip.border(1.0, th.text_3).border_dash(4.0, 3.0)
            };
            chips = chips.child(
                chip
                    // Named by its count; who gave it shows when pointed at.
                    .label(tn("chat.reactionCount", i64::from(*n), &[("emoji", emoji)]))
                    .help(who.clone())
                    .child(parts::words(emoji.clone(), th.text).nowrap())
                    // Its digits of one width: a chip keeps its size as
                    // the count changes.
                    .child(text(n.to_string()).font(TEXT_S.features("'tnum' 1")).color(
                        if !checked {
                            th.text_3
                        } else if mine {
                            th.text
                        } else {
                            th.text_2
                        },
                    ))
                    .on_press(move |s: &mut Client| {
                        if can {
                            s.react(&id, &e, !mine);
                        }
                    }),
            );
        }
        if m.can_react {
            let id = m.id.clone();
            let opener = format!("chat-radd-{}", m.id);
            chips = chips.child(
                parts::chip(opener.clone(), false, th)
                    .help(t("chat.reactionAdd"))
                    .label(t("chat.reactionAdd"))
                    .child(icon("smile", 14.0, th.text_3))
                    .on_press_tx(move |s: &mut Client, tx| {
                        s.pick_reaction(id.clone(), opener.clone(), tx)
                    }),
            );
        }
        body = body.child(chips);
    }
    if m.waits {
        body = body.child(
            parts::small(t("encrypted.sendWait"), th.text_3)
                .wrap()
                .role("status")
                .key(format!("chat-waits-{}", m.id)),
        );
    }
    // A message whose signature failed, or that was not sent, says so last.
    if !m.verified {
        body = body.child(
            row()
                .key(format!("chat-unsigned-{}", m.id))
                .center_y()
                .gap(S2)
                .help(t("chat.signature.badTitle"))
                .child(icon("warning", 14.0, th.danger))
                .child(parts::small(t("chat.signature.bad"), th.danger)),
        );
    }
    if let Some(why) = &m.failed {
        let (again, discard) = (m.id.clone(), m.id.clone());
        body = body.child(
            row()
                .flex_wrap()
                .center_y()
                .gap(S2)
                .child(icon("warning", 14.0, th.danger))
                .child(parts::small(why.clone(), th.danger).wrap().shrink())
                .child(
                    underlined(t("chat.sendAgain"), th.danger)
                        .key(format!("chat-again-{}", m.id))
                        .reachable()
                        .cursor(Cursor::Pointer)
                        .on_press_tx(move |s: &mut Client, tx| s.send_again(&again, tx)),
                )
                .child(
                    underlined(t("chat.discard"), th.danger)
                        .key(format!("chat-discard-{}", m.id))
                        .reachable()
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut Client| {
                            if let Some((key, _)) = s.rows_for.clone()
                                && let Some(server) = s.server_mut(&key)
                            {
                                server.pending.retain(|p| p.id != discard);
                            }
                            s.rebuild();
                        }),
                ),
        );
    }
    // The toolbar rides the top edge of the row, at the end of the line,
    // when it is pointed at (L5, L6).
    let mut tools = parts::toolbar(th)
        .pin(None, Some(-16.0), Some(S5), None)
        .group_opacity(0.0, 1.0);
    let mut any = false;
    if m.can_react {
        any = true;
        let id = m.id.clone();
        let opener = format!("chat-t-react-{}", m.id);
        tools = tools.child(
            parts::icon_btn(opener.clone(), "smile", false, th)
                .named(t("chat.reactionAdd"))
                .on_press_tx(move |s: &mut Client, tx| {
                    s.pick_reaction(id.clone(), opener.clone(), tx)
                }),
        );
    }
    if m.can_reply {
        any = true;
        let id = m.id.clone();
        tools = tools.child(
            parts::icon_btn(format!("chat-t-reply-{}", m.id), "reply", false, th)
                .named(t("chat.reply"))
                .on_press_tx(move |s: &mut Client, tx| s.reply_to(id.clone(), tx)),
        );
    }
    if m.can_edit {
        any = true;
        let id = m.id.clone();
        tools = tools.child(
            parts::icon_btn(format!("chat-t-edit-{}", m.id), "pencil", false, th)
                .named(t("chat.editMessage"))
                .on_press_tx(move |s: &mut Client, tx| s.start_editing(id.clone(), tx)),
        );
    }
    if m.can_delete {
        any = true;
        let (id, mine, name) = (m.id.clone(), m.mine, m.name.clone());
        tools = tools.child(
            parts::icon_btn(format!("chat-t-del-{}", m.id), "trash", false, th)
                .named(t("chat.deleteMessage"))
                .on_press_tx(move |s: &mut Client, tx| {
                    s.ask_delete_message(id.clone(), mine, &name, tx)
                }),
        );
    }
    line = line.child(gutter).child(body);
    if any {
        line = line.child(tools);
    }
    // `.msg.head`: 16 pixels above the first message of an author. A row of
    // the list keeps no margin of its own, so it is space in a row around it.
    let mut around = col().w_full();
    if m.head {
        around = around.pt(S4);
    }
    around.child(line)
}

/// What a message's menu is about: the message, and what it was opened
/// on besides: the text that was selected (as copying takes it), a link
/// in its text, or one of its pictures (its place among the files).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MessageMenu {
    pub id: String,
    pub selection: Option<String>,
    pub link: Option<String>,
    pub picture: Option<usize>,
}

impl Client {
    /// Answers message `id`: what was being edited is let go of, not
    /// sent as new.
    pub(super) fn reply_to(&mut self, id: String, tx: &mut Tx) {
        if self.editing.is_some() {
            self.stop_editing(tx);
        }
        self.replying = Some((id, true));
        self.eph_off(tx);
        self.composer.focused = true;
    }

    /// Asks whether message `id` (one's own, or `name`'s) is to go.
    pub(super) fn ask_delete_message(&mut self, id: String, mine: bool, name: &str, tx: &mut Tx) {
        let Some((key, channel)) = self.rows_for.clone() else {
            return;
        };
        let confirm = super::dialogs::Confirm {
            title: t("chat.delete.title"),
            body: if mine {
                t("chat.delete.own")
            } else {
                tp("chat.delete.other", &[("name", name)])
            },
            action: t("common.delete"),
            danger: true,
            then: super::dialogs::Then::DeleteMessage {
                server: key,
                channel,
                id,
            },
        };
        self.open(super::Dialog::Confirm(confirm), tx);
    }

    /// The message of the list with id `id`.
    pub(super) fn row_msg(&self, id: &str) -> Option<Rc<MsgRow>> {
        self.rows.iter().find_map(|r| match r {
            Row::Msg(m) if m.id == id => Some(m.clone()),
            _ => None,
        })
    }

    /// Opens the menu of a message at `at`, with what is selected in the
    /// list, as copying takes it, if anything is.
    pub(super) fn open_message_menu(&mut self, mut menu: MessageMenu, at: (f32, f32), tx: &Tx) {
        let Some(m) = self.row_msg(&menu.id) else {
            return;
        };
        if m.pending {
            return;
        }
        menu.selection = tx
            .text_selection()
            .and_then(|sel| {
                super::copy::of_selection(&self.rows, sel).or_else(|| Some(sel.text().to_owned()))
            })
            .filter(|t| !t.is_empty());
        self.trace(|| {
            format!(
                "message menu {}{}{}{}",
                menu.id,
                if menu.selection.is_some() {
                    " selection"
                } else {
                    ""
                },
                if menu.link.is_some() { " link" } else { "" },
                if menu.picture.is_some() {
                    " picture"
                } else {
                    ""
                },
            )
        });
        self.card = None;
        self.rest.stop();
        self.menu = Some(Menu {
            at: Some(at),
            kind: MenuKind::Message(Box::new(menu)),
        });
    }

    /// The entries of a message's menu (`MenuKind::Message`).
    pub(super) fn message_menu(&self, menu: &MessageMenu) -> Vec<El> {
        let th = &self.th;
        let Some(m) = self.row_msg(&menu.id) else {
            return Vec::new();
        };
        let item = |key: &str, label: String, danger: bool| {
            parts::menu_item(format!("mm-{key}"), None, label, danger, th).px(S2)
        };
        // Groups of entries, with a line between two.
        let mut groups: Vec<Vec<El>> = Vec::new();
        let mut out = Vec::new();
        // First what copying is asked for most: what is selected, as
        // Ctrl+C takes it, else what the message says.
        let name_of = |id: &str| {
            m.names
                .get(id)
                .cloned()
                .unwrap_or_else(|| id.chars().take(8).collect())
        };
        let (text, what) = match &menu.selection {
            Some(sel) => (sel.clone(), "selection"),
            None => (super::copy::blocks_text(&m.blocks, &name_of), "message"),
        };
        if !text.trim().is_empty() {
            out.push(
                item("copy-text", t("native.menu.copyText"), false).on_press_tx(
                    move |s: &mut Client, tx| {
                        s.trace(|| format!("copied {what}"));
                        tx.copy(text.clone());
                        s.menu = None;
                    },
                ),
            );
            out.push(
                item("select-all", t("native.menu.selectAll"), false).on_press_tx(
                    |s: &mut Client, tx| {
                        tx.select_all_text("chat-rows");
                        s.menu = None;
                    },
                ),
            );
            groups.push(std::mem::take(&mut out));
        }
        if let Some(url) = &menu.link {
            let (open, copy) = (url.clone(), url.clone());
            out.push(
                item("open-link", t("native.menu.openLink"), false).on_press_tx(
                    move |s: &mut Client, tx| {
                        let _ = tx.open_url(&open);
                        s.menu = None;
                    },
                ),
            );
            out.push(
                item("copy-link", t("native.menu.copyLink"), false).on_press_tx(
                    move |s: &mut Client, tx| {
                        tx.copy(copy.clone());
                        s.menu = None;
                    },
                ),
            );
            groups.push(std::mem::take(&mut out));
        }
        if let Some(f) = menu.picture.and_then(|i| m.files.get(i).map(|f| (i, f))) {
            let (i, f) = f;
            let (id, hash) = (m.id.clone(), f.hash.clone());
            out.push(
                item("open-pic", t("native.menu.openPicture"), false).on_press_tx(
                    move |s: &mut Client, tx| {
                        s.menu = None;
                        if let Some(m) = s.row_msg(&id) {
                            s.view_picture(&m, &hash, format!("pic-{id}-{i}"), tx);
                        }
                    },
                ),
            );
            let (id, hash, name, size) = (m.id.clone(), f.hash.clone(), f.name.clone(), f.size);
            out.push(
                item("save-pic", t("native.menu.savePicture"), false).on_press_tx(
                    move |s: &mut Client, tx| {
                        s.menu = None;
                        let Some((server, _)) = s.rows_for.clone() else {
                            return;
                        };
                        let at = format!("{id}:{hash}");
                        s.save_file_of(server, hash.clone(), name.clone(), size, at, tx);
                    },
                ),
            );
            groups.push(std::mem::take(&mut out));
        }
        if m.can_reply {
            let id = m.id.clone();
            out.push(item("reply", t("chat.reply"), false).on_press_tx(
                move |s: &mut Client, tx| {
                    s.menu = None;
                    s.reply_to(id.clone(), tx);
                },
            ));
        }
        if m.can_react {
            let id = m.id.clone();
            out.push(item("react", t("chat.reactionAdd"), false).on_press_tx(
                move |s: &mut Client, tx| {
                    s.menu = None;
                    // Beside its row, where its own button is.
                    let opener = format!("chat-t-react-{id}");
                    s.pick_reaction(id.clone(), opener, tx);
                },
            ));
        }
        if m.can_edit {
            let id = m.id.clone();
            out.push(item("edit", t("chat.editMessage"), false).on_press_tx(
                move |s: &mut Client, tx| {
                    s.menu = None;
                    s.start_editing(id.clone(), tx);
                },
            ));
        }
        if m.can_delete {
            let (id, mine, name) = (m.id.clone(), m.mine, m.name.clone());
            out.push(item("delete", t("chat.deleteMessage"), true).on_press_tx(
                move |s: &mut Client, tx| s.ask_delete_message(id.clone(), mine, &name, tx),
            ));
        }
        groups.push(out);
        let mut out = Vec::new();
        for group in groups.into_iter().filter(|g| !g.is_empty()) {
            if !out.is_empty() {
                out.push(parts::menu_line(th));
            }
            out.extend(group);
        }
        out
    }

    pub(super) fn react(&mut self, id: &str, emoji: &str, on: bool) {
        self.trace(|| format!("react {id} {emoji} {on}"));
        let Some((key, channel)) = self.rows_for.clone() else {
            return;
        };
        self.send(Cmd::React {
            server: key,
            channel,
            id: id.to_owned(),
            emoji: emoji.to_owned(),
            on,
        });
    }

    /// Opens the emoji picker for message `id` beside `opener`, the
    /// button it was asked for with.
    pub(super) fn pick_reaction(&mut self, id: String, opener: String, tx: &mut Tx) {
        let Some((key, channel)) = self.rows_for.clone() else {
            return;
        };
        let picker = super::emoji::Picker::new(key, channel, id, opener);
        self.open(super::Dialog::Emoji(picker), tx);
    }

    fn send_again(&mut self, id: &str, _tx: &mut Tx) {
        let Some((key, _)) = self.rows_for.clone() else {
            return;
        };
        let Some(s) = self.server_mut(&key) else {
            return;
        };
        let Some(at) = s.pending.iter().position(|p| p.id == id) else {
            return;
        };
        let Ok(id) = schatter_core::new_id() else {
            return;
        };
        let old = s.pending.remove(at);
        s.pending.push(Pending {
            id: id.clone(),
            at: Instant::now(),
            failed: None,
            ..old.clone()
        });
        self.send(Cmd::Say {
            server: key,
            channel: old.channel,
            id,
            text: old.text,
            meta: old.meta,
        });
        self.rebuild();
    }
}

/// "Show more" under a long message, or "show less" once it is open.
fn more_toggle(m: &MsgRow, th: &Theme) -> El {
    let id = m.id.clone();
    parts::small(
        if m.expanded {
            t("chat.showLess")
        } else {
            t("chat.showMore")
        },
        th.accent,
    )
    .key(format!("chat-more-{}", m.id))
    .reachable()
    .cursor(Cursor::Pointer)
    .on_press(move |s: &mut Client| {
        if !s.expanded.remove(&id) {
            s.expanded.insert(id.clone());
        }
        s.rebuild();
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    /// A chip counts the server's word until who reacted was checked, then
    /// those who signed, as the web client counts; where nobody signed, it
    /// is gone.
    #[test]
    fn a_chip_counts_who_signed_once_that_is_known() {
        let by = |users: &[&str]| users.iter().map(|u| u.to_string()).collect::<Vec<_>>();
        assert_eq!(chip_count(7, true, None, "me"), Some((7, true)));
        assert_eq!(
            chip_count(7, false, Some(&by(&["a", "me"])), "me"),
            Some((2, true))
        );
        assert_eq!(
            chip_count(7, true, Some(&by(&["a"])), "me"),
            Some((1, false))
        );
        assert_eq!(chip_count(7, true, Some(&[]), "me"), None);
    }

    #[test]
    fn a_file_that_is_empty_or_too_large_is_refused_before_it_is_tried() {
        let dir = std::env::temp_dir().join(format!("schatter-refuse-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (empty, some) = (dir.join("empty.txt"), dir.join("some.txt"));
        std::fs::write(&empty, b"").unwrap();
        std::fs::write(&some, b"twelve bytes").unwrap();
        assert!(file_refusal(&empty, "empty.txt", 100).is_some());
        assert!(file_refusal(&some, "some.txt", 100).is_none());
        assert!(file_refusal(&some, "some.txt", 5).is_some());
        // A folder is no empty file; one that is not there is left to the upload.
        assert!(file_refusal(&dir, "dir", 1_000_000).is_none());
        assert!(file_refusal(&dir.join("gone"), "gone", 5).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn who_reacted_is_named_up_to_a_dozen_and_counted_beyond() {
        let name = |id: &str| id.to_uppercase();
        let unchecked = t("chat.reactionUnchecked");
        // Not asked about yet, or nobody signed: the count is the server's word.
        assert_eq!(reacted_by(None, &name), unchecked);
        assert_eq!(reacted_by(Some(&[]), &name), unchecked);
        let by: Vec<String> = (0..15).map(|i| format!("u{i}")).collect();
        assert_eq!(reacted_by(Some(&by[..2]), &name), "U0, U1");
        assert_eq!(
            reacted_by(Some(&by[..13]), &name),
            "U0, U1, U2, U3, U4, U5, U6, U7, U8, U9, U10, U11 and 1 more"
        );
        assert_eq!(
            reacted_by(Some(&by), &name),
            "U0, U1, U2, U3, U4, U5, U6, U7, U8, U9, U10, U11 and 3 more"
        );
    }

    #[test]
    fn the_line_says_how_much_is_left_only_near_the_end() {
        assert_eq!(chars_left(0, 4000), None);
        assert_eq!(chars_left(3600, 4000), None);
        assert_eq!(chars_left(3601, 4000), Some(399));
        assert_eq!(chars_left(4000, 4000), Some(0));
        // Past the end (a limit that got smaller): nothing left, no panic.
        assert_eq!(chars_left(5000, 4000), Some(0));
        // A server that takes short messages only says so from the start.
        assert_eq!(chars_left(0, 300), Some(300));
        assert_eq!(chars_left(usize::MAX, 4000), Some(0));
    }

    #[test]
    fn a_pasted_picture_is_kept_to_be_sent_and_cleared_after_a_day() {
        let dir = std::env::temp_dir().join(format!(
            "schatter-pasted-{}",
            schatter_core::new_id().unwrap()
        ));
        let now = std::time::SystemTime::now();
        let first = keep_pasted(&dir, b"one", now).unwrap();
        let second = keep_pasted(&dir, b"two", now).unwrap();
        assert_ne!(first, second);
        assert_eq!(first.file_name().unwrap(), "image.png");
        assert!(first.starts_with(&dir));
        assert_eq!(std::fs::read(&first).unwrap(), b"one");
        assert_eq!(std::fs::read(&second).unwrap(), b"two");
        // Two days on, the next paste clears them away, and is kept itself.
        let later = now + 2 * PASTED_FOR;
        let third = keep_pasted(&dir, b"three", later).unwrap();
        assert!(!first.exists() && !second.exists());
        assert_eq!(std::fs::read(&third).unwrap(), b"three");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // fix-09: R15-3, R15-7, what a rebuild parses, and long ephemeral
    // messages.
    // fix-09: R15-2, a mention goes to whom was picked.
    #[test]
    fn a_mention_goes_to_whom_was_picked_not_to_a_namesake() {
        let (low, high) = ("1".repeat(64), "f".repeat(64));
        // Two named Alice; the one with the larger key was picked.
        let picks = vec![("Alice".to_owned(), high.clone())];
        assert_eq!(mentioned("hi @Alice!", &picks), format!("hi <@{high}>!"));
        assert!(!mentioned("hi @Alice!", &picks).contains(&low));
        // A name typed and not picked stays text.
        assert_eq!(mentioned("hi @Bob", &picks), "hi @Bob");
        // The longer name first.
        let picks = vec![
            ("Ann".to_owned(), low.clone()),
            ("Anna".to_owned(), high.clone()),
        ];
        assert_eq!(
            mentioned("@Anna and @Ann", &picks),
            format!("<@{high}> and <@{low}>")
        );
    }

    #[test]
    fn a_rebuild_parses_only_what_is_new_or_changed() {
        let mut parsed = Parsed::default();
        let rows: Vec<(String, String)> = (0..2000)
            .map(|i| (format!("m:{i}"), format!("*a {i} ").repeat(50)))
            .collect();
        for _ in 0..3 {
            for (key, text) in &rows {
                let _ = parsed.get(key, text);
            }
            parsed.done();
        }
        assert_eq!(parsed.parses, 2000);
        // An edit is parsed again; the same text under the same key not.
        let a = parsed.get("m:1", "edited");
        let b = parsed.get("m:1", "edited");
        assert!(Rc::ptr_eq(&a, &b));
        assert_eq!(parsed.parses, 2001);
        parsed.done();
        // What the last rebuild did not ask for is gone.
        assert_eq!(parsed.kept.len(), 1);
    }

    #[test]
    fn a_long_message_is_cut_until_it_is_opened_ephemeral_or_not() {
        let lines = (0..100)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let (shown, long) = shortened(lines.clone(), false);
        assert!(long);
        assert_eq!(shown.lines().count(), LONG_LINES);
        let (shown, long) = shortened(lines.clone(), true);
        assert!(long);
        assert_eq!(shown, lines);
        let (shown, long) = shortened("x".repeat(LONG_CHARS * 3), false);
        assert!(long && shown.chars().count() <= LONG_CHARS + 1);
        assert_eq!(shortened("short".into(), false), ("short".into(), false));
    }

    // "(edited)" goes with the time on a row with the name; at the end of
    // the last words on one without; on a line of its own after code, or
    // where there are no words (files alone, a hidden message).
    #[test]
    fn edited_stands_where_it_reads() {
        use super::super::rich::{Edited, edited_at};
        let words = |s: &str| markup::parse(s);
        assert_eq!(edited_at(true, false, &words("hi")), Edited::Head);
        assert_eq!(edited_at(true, false, &[]), Edited::Head);
        assert_eq!(edited_at(false, false, &words("hi")), Edited::Inline);
        assert_eq!(edited_at(false, false, &words("> quoted")), Edited::Inline);
        assert_eq!(
            edited_at(false, false, &words("```\ncode\n```")),
            Edited::Line
        );
        assert_eq!(
            edited_at(false, false, &words("a\n```\ncode\n```\nb")),
            Edited::Inline
        );
        assert_eq!(edited_at(false, false, &[]), Edited::Line);
        assert_eq!(edited_at(false, true, &words("hi")), Edited::Line);
    }

    #[test]
    fn the_gutters_time_says_when_it_was_edited_too() {
        assert_eq!(super::gutter_help("Thursday 03:15", None), "Thursday 03:15");
        assert_eq!(
            super::gutter_help("Thursday 03:15", Some("Edited 03:20")),
            "Thursday 03:15\nEdited 03:20"
        );
    }

    #[test]
    fn the_gutter_shows_the_clock_alone() {
        assert_eq!(gutter_time("02:33 AM"), "02:33");
        assert_eq!(gutter_time("14:33"), "14:33");
        assert_eq!(gutter_time(""), "");
    }

    #[test]
    fn a_reply_starts_a_group() {
        assert!(starts_group(None, "a", 0, false));
        assert!(!starts_group(Some(("a", 0)), "a", 1, false));
        assert!(starts_group(Some(("b", 0)), "a", 1, false));
        assert!(starts_group(Some(("a", 0)), "a", GROUP_MS + 1, false));
        // Within a group, by the same author, a moment later: still a head.
        assert!(starts_group(Some(("a", 0)), "a", 1, true));
    }

    #[test]
    fn messages_are_grouped_whatever_times_a_server_gives() {
        assert!(!apart(0, GROUP_MS));
        assert!(apart(0, GROUP_MS + 1));
        // Out of order: one group, as before.
        assert!(!apart(GROUP_MS + 1, 0));
        // No two times overflow.
        assert!(apart(i64::MIN, i64::MAX));
        assert!(!apart(i64::MAX, i64::MIN));
        assert!(apart(-2, i64::MAX));
    }

    #[test]
    fn what_was_asked_for_is_remembered_up_to_an_end() {
        let mut asked: HashSet<String> = (0..ASKED_MOST - 1).map(|n| n.to_string()).collect();
        assert!(ask_once(&mut asked, &["a".into(), "b".into()]));
        assert!(asked.contains("b"));
        let full = asked.len();
        assert!(!ask_once(&mut asked, &["c".into()]));
        assert_eq!(asked.len(), full);
    }

    #[test]
    fn rows_are_kept_only_where_messages_came_after_them_or_the_oldest_went() {
        let message = |id: &str| -> Message {
            serde_json::from_value(serde_json::json!({
                "seq": 1, "id": id, "channel": "c", "author": "a", "content": "",
                "ts": 0, "at": 0, "sig": "",
            }))
            .unwrap()
        };
        let row = |id: &str| {
            Row::Msg(Rc::new(MsgRow {
                id: id.into(),
                ..MsgRow::default()
            }))
        };
        let log: Vec<Message> = ["a", "b", "c", "d", "e"].map(message).into();
        let day = || Row::Day("Today".into());
        let rows = vec![
            Row::Edge("start".into()),
            day(),
            row("a"),
            row("b"),
            day(),
            row("c"),
        ];
        // Two more at the end: the rows after the first message's stay
        // (from the fourth on), and all are of three messages.
        assert_eq!(kept_rows(&rows, &log), Some((3, 3)));
        // The oldest went as the new ones came: what stands after the
        // second message's row stays, and is of two with it.
        assert_eq!(kept_rows(&rows, &log[1..]), Some((4, 2)));
        assert_eq!(kept_rows(&rows, &log[2..]), Some((6, 1)));
        // Nothing new, or fewer than there were: all anew.
        assert_eq!(kept_rows(&rows, &log[..3]), None);
        assert_eq!(kept_rows(&rows, &log[..2]), None);
        assert_eq!(kept_rows(&rows, &[]), None);
        assert_eq!(kept_rows(&[], &log), None);
        // All that there were went, or older ones came before them.
        assert_eq!(kept_rows(&rows, &log[3..]), None);
        let mut before = vec![message("z")];
        before.extend(log.iter().cloned());
        assert_eq!(kept_rows(&rows, &before), None);
        // One was deleted in between: the last row is not where it was.
        let without: Vec<Message> = ["a", "c", "d", "e"].map(message).into();
        assert_eq!(kept_rows(&rows, &without), None);
        // One still on its way, or not sent, stands after the log's.
        for (pending, failed) in [(true, None), (false, Some("no".to_owned()))] {
            let mut waiting = rows.clone();
            waiting.push(Row::Msg(Rc::new(MsgRow {
                id: "p".into(),
                pending,
                failed,
                ..MsgRow::default()
            })));
            assert_eq!(kept_rows(&waiting, &log), None);
        }
        // In an encrypted channel: lines and closed messages in between.
        let line = |key: &str| Row::Happened {
            key: key.into(),
            words: String::new(),
        };
        let closed = |id: &str, n| Row::Closed { id: id.into(), n };
        let begin = Row::Begin { alone: false };
        let mixed = vec![
            begin,
            line("1"),
            row("a"),
            closed("b", 2),
            line("2"),
            row("d"),
        ];
        assert_eq!(kept_rows(&mixed, &log), Some((3, 4)));
        assert_eq!(kept_rows(&mixed, &log[1..]), None);
        assert_eq!(kept_rows(&mixed, &log[2..]), None);
        assert_eq!(kept_rows(&mixed, &log[3..]), Some((6, 1)));
        // Newer ones are missing, or the rows end in something else.
        let mut newer = rows.clone();
        newer.push(Row::Newer { after: 2 });
        assert_eq!(kept_rows(&newer, &log), None);
        let mut ends_in_a_day = rows.clone();
        ends_in_a_day.push(day());
        assert_eq!(kept_rows(&ends_in_a_day, &log), None);
    }

    #[test]
    fn what_was_parsed_is_kept_while_only_the_newest_rows_are_made() {
        let mut parsed = Parsed::default();
        for id in ["m:1", "m:2", "m:3"] {
            parsed.get(id, "one **two**");
        }
        parsed.done();
        // A message came: only its row is made, and nothing is let go of.
        parsed.get("m:4", "three");
        // Then all of them again (a reaction, an edit): only the edited
        // one is read again.
        for (id, text) in [
            ("m:1", "one **two**"),
            ("m:2", "other"),
            ("m:3", "one **two**"),
        ] {
            parsed.get(id, text);
        }
        parsed.get("m:4", "three");
        // Both are counted meanwhile, so that they have an end.
        assert_eq!(parsed.len(), 4);
        parsed.done();
        assert_eq!(parsed.parses, 5);
        assert_eq!(parsed.len(), 4);
    }

    #[test]
    fn the_number_of_a_row_follows_its_text() {
        let row = |text: &str| MsgRow {
            id: "m".into(),
            text: text_sig(text),
            ..MsgRow::default()
        };
        assert_eq!(row("hello").signature(), row("hello").signature());
        assert_ne!(row("hello").signature(), row("hello!").signature());
    }

    #[test]
    fn rows_with_other_keys_have_another_version() {
        let day = || Row::Day("today".into());
        let a = [Row::Older { before: 7 }, day()];
        // What a row says is not its key.
        let same = [Row::Older { before: 9 }, Row::Day("1 May".into())];
        assert_eq!(rows_version(&a), rows_version(&same));
        assert_ne!(
            rows_version(&a),
            rows_version(&[Row::Edge("start".into()), day()])
        );
        assert_ne!(
            rows_version(&a),
            rows_version(&[day(), Row::Older { before: 7 }])
        );
    }

    #[test]
    fn a_file_is_shown_under_the_name_it_would_be_saved_under() {
        // Signed by its author, passed on by the server: a name that reads
        // `photoexe.jpg` and ends in `.exe`, and one with a path in it.
        let message: Message = serde_json::from_value(serde_json::json!({
            "seq": 1, "id": "m", "channel": "c", "author": "a", "content": "",
            "ts": 0, "at": 0, "sig": "",
        }))
        .unwrap();
        let meta = serde_json::json!({ "files": [
            { "h": "a".repeat(64), "n": "photo\u{202E}gpj.exe", "s": 1, "m": "image/jpeg" },
            { "h": "b".repeat(64), "n": "../../.profile\u{2066}\n", "s": 1, "m": "text/plain" },
        ] });
        let names: Vec<String> = meta_files(&meta, &message)
            .into_iter()
            .map(|f| f.name)
            .collect();
        assert_eq!(names, ["photo_gpj.exe", "_.._.profile__"]);
        for name in &names {
            assert_eq!(*name, crate::fetch::safe_name(name));
        }
    }

    #[test]
    fn people_of_one_name_are_told_apart() {
        let (a, b, c, d) = ("a1", "b2", "c3", "d4");
        // Case and the space between words do not make another name; a
        // person who left counts as the name they had.
        let shared = shared_names([(a, "Mo"), (b, "  mo "), (c, "Ines"), (d, "Anna  Maria")]);
        assert!(shared.contains(a) && shared.contains(b));
        assert!(!shared.contains(c) && !shared.contains(d));
        let shared = shared_names([(c, "Anna Maria"), (d, "anna maria"), (a, "Mo")]);
        assert_eq!(shared.len(), 2);
        // The same key twice is one person, not two of one name.
        assert!(shared_names([(a, "Mo"), (a, "Mo")]).is_empty());
        // The last name given to a key is its name.
        assert!(shared_names([(a, "Mo"), (a, "Zed"), (b, "Mo")]).is_empty());
        assert_eq!(name_key("  Äb  Cd "), "äb cd");
    }

    #[test]
    fn a_key_is_shown_by_its_start() {
        assert_eq!(short_id("0123456789abcdef"), "0123·4567");
        // Never a panic, whatever a server calls a key.
        assert_eq!(short_id("ab"), "ab·");
        assert_eq!(short_id(""), "·");
        assert_eq!(short_id("üüüüüüüüüü"), "üüüü·üüüü");
    }

    #[test]
    fn a_file_is_filed_under_another_name_only_where_that_can_be_written() {
        let message = |served: &str| -> Message {
            serde_json::from_value(serde_json::json!({
                "seq": 1, "id": "m", "channel": "c", "author": "a", "content": "",
                "ts": 0, "at": 0, "sig": "",
                "files": [{ "id": "f", "h": "a".repeat(64), "n": served }],
            }))
            .unwrap()
        };
        let meta = serde_json::json!({ "files": [
            { "h": "a".repeat(64), "n": "map.png", "s": 1, "m": "image/png" },
        ] });
        let filed = |served: &str| meta_files(&meta, &message(served))[0].filed.clone();
        // The same name: nothing to say.
        assert_eq!(filed("map.png"), None);
        // Renamed in the file browser.
        assert_eq!(filed("harbour.png").as_deref(), Some("harbour.png"));
        // A name that would not be written as it is: not shown.
        assert_eq!(filed("../harbour.png"), None);
        assert_eq!(filed("harbour\u{202E}gpj.exe"), None);
        assert_eq!(filed(""), None);
    }

    #[test]
    fn files_say_when_they_go_by_themselves() {
        let message = |seq: i64, at: i64| -> Message {
            serde_json::from_value(serde_json::json!({
                "seq": seq, "id": "m", "channel": "c", "author": "a", "content": "",
                "ts": 0, "at": at, "sig": "",
            }))
            .unwrap()
        };
        let ends = |ttl: Value, m: &Message| {
            let meta = serde_json::json!({ "ttl": ttl, "files": [
                { "h": "a".repeat(64), "n": "map.png", "s": 1, "m": "image/png" },
            ] });
            meta_files(&meta, m)[0].ends
        };
        let sent = message(1, 5000);
        assert_eq!(ends(json!(3600), &sent), Some(3_605_000));
        // What no server takes says nothing, and a time without an end
        // breaks nothing.
        for bad in [
            json!(59),
            json!(-1),
            json!(2_592_001),
            json!(1.5),
            json!("60"),
            json!(null),
            json!(u64::MAX),
        ] {
            assert_eq!(ends(bad.clone(), &sent), None, "{bad}");
        }
        assert_eq!(ends(json!(3600), &message(1, i64::MAX)), Some(i64::MAX));
        // Not sent yet, its time has not begun.
        assert_eq!(ends(json!(3600), &message(i64::MAX, 5000)), None);
    }

    #[test]
    fn a_countdown_is_minutes_or_hours() {
        assert_eq!(countdown(Duration::from_millis(59_001)), "1:00");
        assert_eq!(countdown(Duration::from_secs(3723)), "1:02:03");
    }
}
