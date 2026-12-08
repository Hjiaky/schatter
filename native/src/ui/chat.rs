//! A channel (`Chat.svelte`): its header, its messages grouped by author
//! and day, with formatting, replies, reactions, files, edits and
//! deletions, and the line to write in with mentions, replies, edits and
//! attachments.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::time::{Duration, Instant};

use rune::{
    Color, Cursor, Cx, El, GrowthSpec, KeyEvent, Pixels, ScrollSpec, Span, Tx, col, el, row, text,
    text_input,
};
use schatter_core::wire::{ChannelKind, Message, Request};
use serde_json::{Value, json};

use super::i18n::{t, tn, tp};
use super::icons::icon;
use super::markup::{self, Block};
use super::parts::{self, Face, Named};
use super::theme::*;
use super::{Attachment, Client, EphItem, Pending, cut, pings, time};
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
}

#[derive(Clone)]
pub struct Quote {
    pub id: String,
    pub text: String,
}

pub struct MsgRow {
    pub id: String,
    pub author: String,
    pub name: String,
    pub face: Option<Pixels>,
    /// A program, as an admin of the server stated.
    pub bot: bool,
    /// Which picture `face` is: another one is another row.
    pub face_hash: Option<String>,
    /// The first of a group: with picture and name.
    pub head: bool,
    pub time: String,
    pub full: String,
    pub blocks: Rc<Vec<Block>>,
    pub verified: bool,
    pub edited: Option<String>,
    pub pending: bool,
    pub failed: Option<String>,
    pub reactions: Vec<(String, u32, bool)>,
    pub quote: Option<Quote>,
    pub files: Vec<FileView>,
    pub ping: bool,
    pub marked: bool,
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
    /// An invitation to a game, and what can be done about it here.
    pub game: Option<super::game::RowGame>,
    /// What a bot shows beyond the text: only of a signed message whose
    /// author is marked a bot now, and not while the message is folded
    /// away (`State::panel`, [`panel_of`]).
    pub panel: Option<Rc<schatter_core::Panel>>,
    /// Whether its panel can be pressed here: the server lists `press`,
    /// and the message is someone else's and arrived.
    pub pressable: bool,
    /// The button or option of one's own press waiting on it.
    pub pressed: Option<String>,
    /// How the last press of it ended without an answer, in words.
    pub said: Option<String>,
    /// The second its panel's progress shows, by the window's clock.
    pub progress_at: Option<u32>,
    /// Whether one may keep its panel at the top of the channel, or let
    /// it go (feature `kept`; the server decides again), and whether it is
    /// kept now.
    pub can_keep: bool,
    pub kept: bool,
    /// A command someone ran in a channel, drawn as one quiet line: its
    /// words (the command's name and values) and the bot's name.
    pub ran: Option<(Vec<String>, String)>,
    /// Stands for all of the above, to tell rows that changed.
    pub sig: u64,
}

/// An ephemeral message, ready to draw. Its text is drawn as a message's.
pub struct EphRow {
    pub m: MsgRow,
    /// Its time left, `m:ss` or `h:mm:ss`.
    pub left: String,
    pub files: Vec<EphFileRow>,
    /// Ours: how it went out.
    pub status: Option<String>,
    pub failed: Option<String>,
    pub sending: bool,
    pub sig: u64,
}

pub struct EphFileRow {
    pub name: String,
    pub size: u64,
    pub got: u64,
    pub data: Option<std::sync::Arc<Vec<u8>>>,
    pub error: Option<String>,
    /// A spoiler not uncovered yet.
    pub covered: bool,
}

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
        let blocks = match self.kept.remove(key) {
            Some((t, blocks)) if t == text => blocks,
            _ => {
                #[cfg(test)]
                {
                    self.parses += 1;
                }
                Rc::new(markup::parse(text))
            }
        };
        self.used
            .insert(key.to_owned(), (text.to_owned(), blocks.clone()));
        blocks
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

/// Whether a message at `at` is too long after the one at `before` to stand
/// in its group. The times are a server's: any two of them can be told apart.
fn apart(before: i64, at: i64) -> bool {
    at.saturating_sub(before) > GROUP_MS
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

/// Stands for the keys of `rows` (`Client::row_key`): the same number, the
/// same keys. A key is made of the kind of row and its message, which a
/// row's `sig` covers; a day's is its place or the message after it.
fn rows_version(rows: &[Row]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for row in rows {
        match row {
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

/// The fold of what is kept: a chevron that points down while folded and
/// up while open.
fn icon_btn_turned(folded: bool, th: &Theme) -> El {
    let chevron = icon("chevron", 16.0, th.text_3);
    let chevron = if folded {
        chevron
    } else {
        chevron.rotate(std::f32::consts::PI)
    };
    el().role("button")
        .focusable(true)
        .center()
        .size(H_ICON, H_ICON)
        .radius(RADIUS_S)
        .hover_fill(th.fill)
        .cursor(Cursor::Pointer)
        .child(chevron)
}

impl Client {
    /// Opens a channel or conversation of the server looked at.
    pub(super) fn open_channel(&mut self, channel: String, tx: &mut Tx) {
        self.menu = None;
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
        let loaded = s
            .state
            .as_ref()
            .and_then(|st| st.log(&channel))
            .is_some_and(|log| log.loaded);
        let switched = s.selected.as_ref() != Some(&channel);
        s.selected = Some(channel.clone());
        if !loaded {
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
            self.rows = Rc::new(Vec::new());
            // The list of another channel begins at its foot.
            tx.scroll_to_bottom_instant(LIST);
            self.replying = None;
            self.editing = None;
            self.mention = None;
            self.ask_kept(&key, &channel);
            self.command_form = None;
            self.palette_shut = None;
            self.palette_asked = false;
            self.rows_for = Some((key, channel));
        }
        self.rebuild();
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
        let Some(s) = self.server_mut(&key) else {
            return;
        };
        s.eph_unseen.remove(&channel);
        let has_read = s.has("read");
        let newer_missing = s.newer_missing(&channel);
        let Some(state) = &mut s.state else { return };
        let Some(newest) = state
            .log(&channel)
            .and_then(|l| l.messages.last())
            .map(|m| m.seq)
        else {
            return;
        };
        let mut send = false;
        if let Some(c) = state.channels.iter_mut().find(|c| c.id == channel) {
            if c.read_seq.is_none_or(|r| r < newest) {
                c.read_seq = Some(newest);
                send = true;
            }
            c.mentions = 0;
        }
        if let Some(d) = state.dms.iter_mut().find(|d| d.channel == channel)
            && d.read_seq.is_none_or(|r| r < newest)
        {
            d.read_seq = Some(newest);
            send = true;
        }
        if send && has_read && !newer_missing {
            self.send(Cmd::Request {
                server: key,
                request: Request::Read {
                    channel,
                    seq: newest,
                },
            });
        }
    }

    /// Makes the rows of the channel on screen anew. A row keeps its key
    /// (its message), so whoever reads further up stays where they are; and
    /// where nothing changed, the rows stay the ones they were.
    pub(super) fn rebuild(&mut self) {
        let rows = self.make_rows();
        self.parsed.borrow_mut().done();
        if *self.rows != rows {
            self.rows = Rc::new(rows);
        }
        // What is on screen while the window is in front is read.
        if self.dialog.is_none() && self.window_active {
            self.mark_read();
        }
    }

    fn make_rows(&mut self) -> Vec<Row> {
        let mut rows = Vec::new();
        let Some((key, channel)) = self.rows_for.clone() else {
            return rows;
        };
        let me = self.me.clone();
        let Some(s) = self.server(&key) else {
            return rows;
        };
        let Some(state) = &s.state else { return rows };
        let Some(log) = state.log(&channel) else {
            return rows;
        };
        let dm = s.dm_peer(&channel).is_some();
        let c = state.channel(&channel);
        let my_role = state.me.role;
        let acl = s.has("acl");
        let can_write = !s.timed_out() && (dm || c.is_some_and(|c| c.can("send")));
        let can_react =
            s.has("react") && !s.timed_out() && (dm || c.is_some_and(|c| c.can("react")));
        let can_reply = can_write && s.has("reply");
        let can_edit = can_write && s.has("edit");
        let manage = c.is_some_and(|c| c.can("manage_messages"));
        let has_mod = s.has("mod");
        let press = s.has("press");
        let now_ms = time::now_ms();
        // Keeping a bot's panel at the top: in a channel, by someone who
        // may manage messages there and is no bot, not timed out.
        let can_keep =
            s.has("kept") && !dm && manage && !s.timed_out() && !state.is_bot(&state.me.id);
        let kept: Vec<String> = state
            .kept(&channel)
            .iter()
            .map(|(m, _)| m.id.clone())
            .collect();
        // The lists of commands of this place, where they were asked for:
        // to name options by label, and to leave out a run that fits none.
        let lists = self
            .commands
            .as_ref()
            .filter(|l| l.server == key && l.channel == channel)
            .map(|l| l.bots.as_deref());
        let mut ask_lists = false;
        let blocked = s.blocked.clone();
        let marked = s.marked.as_ref().map(|(id, _)| id.clone());
        let newer = log
            .more_after
            .then(|| log.messages.last().map(|m| m.seq))
            .flatten();
        if log.more_before
            && let Some(oldest) = log.messages.first()
        {
            rows.push(Row::Older { before: oldest.seq });
        } else if log.loaded {
            rows.push(Row::Edge(if dm {
                t("chat.dm.notice")
            } else {
                tp(
                    "chat.start",
                    &[("name", &c.map(|c| cut(&c.name, 64)).unwrap_or_default())],
                )
            }));
        }
        // Who the shown messages are from and mention, by name.
        let rank = |user: &str| state.members.get(user).map(|m| m.role);
        let mut wanted_previews: Vec<String> = Vec::new();
        let mut unknown: Vec<String> = Vec::new();
        let mut last: Option<Group<'_>> = None;
        let mut built: Vec<Row> = Vec::new();
        let pending: Vec<Pending> = s
            .pending
            .iter()
            .filter(|p| p.channel == channel)
            .cloned()
            .collect();
        let all: Vec<(Message, Option<&Pending>)> = log
            .messages
            .iter()
            .map(|m| (m.clone(), None))
            .chain(
                pending
                    .iter()
                    .map(|p| (pending_message(p, &channel, &me), Some(p))),
            )
            .collect();
        let now = Instant::now();
        let ephs: Vec<(i64, EphRow)> = s
            .ephemeral
            .iter()
            .filter(|e| e.channel == channel)
            .map(|e| (e.at, self.eph_row(e, state, &me, now)))
            .collect();
        let mut ephs = ephs.into_iter().peekable();
        // What a message replies to, found by its id at once, not by a walk
        // through the log for every reply.
        let by_id: HashMap<&str, &Message> =
            log.messages.iter().map(|m| (m.id.as_str(), m)).collect();
        for (m, pend) in &all {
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
            let head = last.is_none_or(|(a, at, _)| a != m.author || apart(at, m.at));
            last = Some((&m.author, m.at, day));
            if !state.members.contains_key(&m.author) && !s.asked_names.contains(&m.author) {
                unknown.push(m.author.clone());
            }
            let meta: Value = m
                .meta
                .as_deref()
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or(Value::Null);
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
                    .get(re)
                    .map(|&o| Some(o.clone()))
                    .or_else(|| s.previews.get(re).cloned());
                let text = match found {
                    Some(Some(o)) => {
                        let blocks = self
                            .parsed
                            .borrow_mut()
                            .get(&format!("q:{}", o.id), &o.content);
                        let body = markup::plain_of(&blocks, &|id| state.name_of(id));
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
            let folded = blocked.contains(&m.author)
                && !self.revealed.contains(&format!("{}:blocked", m.id));
            let panel = panel_of(state, m, pend.is_some(), folded);
            let ran = if dm || pend.is_some() || blocked.contains(&m.author) {
                None
            } else {
                state.command(m).and_then(|run| {
                    let list = lists
                        .flatten()
                        .and_then(|bots| bots.iter().find(|b| b.bot == run.bot))
                        .map(|b| b.list.as_slice());
                    if let Some(list) = list
                        && !list.iter().any(|c| c.name == run.name && run.fits(c))
                    {
                        return None;
                    }
                    ask_lists |= lists.is_none();
                    let member = |id: &str| state.members.get(id).map(|m| m.name.clone());
                    let channel_name = |id: &str| {
                        state
                            .channel(id)
                            .filter(|c| c.kind != ChannelKind::Dm)
                            .map(|c| c.name.clone())
                    };
                    let words = super::command::run_words(&run, &member, &channel_name, list);
                    Some((words, cut(&state.name_of(&run.bot), 64)))
                })
            };
            let pressable = panel.is_some() && press && !mine;
            let said = s.presses.ended_on(&m.id).map(|(bot, why)| {
                let name = cut(&state.name_of(bot), 32);
                let key = match why {
                    super::panel::Why::Offline => "chat.panel.offline",
                    super::panel::Why::Silent => "chat.panel.silent",
                };
                tp(key, &[("name", &name)])
            });
            let row = MsgRow {
                id: m.id.clone(),
                author: m.author.clone(),
                name: cut(&state.name_of(&m.author), 64),
                face: None,
                bot: state.is_bot(&m.author),
                face_hash,
                head,
                time: time::clock(m.at),
                full: time::full(m.at),
                blocks: self.parsed.borrow_mut().get(&format!("m:{}", m.id), &shown),
                verified: m.verified || pend.is_some(),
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
                    .map(|r| (cut(&r.e, 16), r.n, r.me))
                    .collect(),
                quote,
                files,
                ping: !mine && pings(m, &me),
                marked: marked.as_deref() == Some(m.id.as_str()),
                mine,
                can_edit: mine && can_edit && pend.is_none(),
                can_delete,
                can_react: can_react && pend.is_none(),
                can_reply: can_reply && pend.is_none(),
                blocked: folded,
                long,
                expanded,
                names,
                me: me.clone(),
                revealed,
                game: if pend.is_none() {
                    self.row_game(&key, m, m.verified)
                } else {
                    None
                },
                pressed: panel
                    .as_ref()
                    .and_then(|_| s.presses.waiting_on(&m.id))
                    .map(str::to_owned),
                said: panel.as_ref().and(said),
                progress_at: panel
                    .as_deref()
                    .and_then(|p| super::panel::shown_at(p, now_ms)),
                can_keep: can_keep && panel.is_some() && pend.is_none(),
                kept: kept.contains(&m.id),
                ran,
                panel,
                pressable,
                sig: 0,
            };
            built.push(Row::Msg(Rc::new(row)));
        }
        built.extend(ephs.map(|(_, e)| Row::Eph(Rc::new(e))));
        // A quiet line where this place's lists are not known: asked for
        // once, to name its options by label.
        if ask_lists {
            self.ask_commands(&key, &channel);
        }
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
        for row in built.iter_mut().rev() {
            if let Row::Msg(m) = row {
                let mut owned = MsgRow::clone_of(m);
                if owned.head {
                    owned.face = self.face(&key, &owned.author);
                }
                for f in &mut owned.files {
                    if let Some(thumb) = &f.thumb
                        && !f.removed
                    {
                        f.picture = self.picture(Wanted::Thumb {
                            server: key.clone(),
                            hash: thumb.clone(),
                        });
                    }
                }
                owned.sig = owned.signature();
                *m = Rc::new(owned);
            }
            if let Row::Eph(e) = row
                && let Some(face) = self.face(&key, &e.m.author)
            {
                let mut owned = EphRow {
                    m: MsgRow::clone_of(&e.m),
                    left: e.left.clone(),
                    files: e
                        .files
                        .iter()
                        .map(|f| EphFileRow {
                            name: f.name.clone(),
                            size: f.size,
                            got: f.got,
                            data: f.data.clone(),
                            error: f.error.clone(),
                            covered: f.covered,
                        })
                        .collect(),
                    status: e.status.clone(),
                    failed: e.failed.clone(),
                    sending: e.sending,
                    sig: 0,
                };
                owned.m.face = Some(face);
                owned.sig = owned.signature();
                *e = Rc::new(owned);
            }
        }
        rows.extend(built);
        if let Some(after) = newer {
            rows.push(Row::Newer { after });
        }
        rows
    }

    // ------------------------------------------------------- writing

    /// Enter in the line: sends what is written, or saves an edit. Says
    /// whether the line is to be emptied.
    pub(super) fn submit(&mut self, text: &str, tx: &mut Tx) -> bool {
        let Some((key, channel)) = self.rows_for.clone() else {
            return false;
        };
        if let Some(id) = self.editing.clone() {
            let text = self.resolve_mentions(text.trim());
            if text.is_empty() {
                return false;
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
        if text.chars().count() > 4000 {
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
                    .filter(|a| *a != self.me)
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
            if text.contains("@everyone") {
                meta.insert("all".into(), json!(true));
            }
            if text.contains("@here") {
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
        let Ok(id) = schatter_core::new_id() else {
            return false;
        };
        // Back to the present, where the message will be.
        if s.newer_missing(&channel) {
            self.jump_present(&key, &channel, tx);
        }
        if let Some(s) = self.server_mut(&key) {
            s.pending.push(Pending {
                id: id.clone(),
                channel: channel.clone(),
                text: text.clone(),
                meta: meta.clone(),
                at: Instant::now(),
                failed: None,
            });
            s.drafts.remove(&channel);
        }
        self.send(Cmd::Say {
            server: key.clone(),
            channel: channel.clone(),
            id,
            text,
            meta,
        });
        self.attachments
            .retain(|a| !(a.server == key && a.channel == channel && a.dir.is_none()));
        self.replying = None;
        self.mention = None;
        self.rebuild();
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
            .filter(|m| m.id != self.me && m.name.to_lowercase().contains(&q))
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
        let everyone = s
            .selected
            .as_ref()
            .and_then(|c| state.channel(c))
            .is_some_and(|c| c.can("mention_everyone"))
            || (!s.has("acl") && s.can_moderate());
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

    pub(super) fn start_editing(&mut self, id: String, tx: &mut Tx) {
        let Some((key, channel)) = self.rows_for.clone() else {
            return;
        };
        let Some(state) = self.server(&key).and_then(|s| s.state.as_ref()) else {
            return;
        };
        let Some(m) = state
            .log(&channel)
            .and_then(|l| l.messages.iter().find(|m| m.id == id))
        else {
            return;
        };
        // `<@key>` back to `@Name`, as it was written.
        let mut text = m.content.clone();
        let mut picks = Vec::new();
        for mentioned in markup::mentions(&m.content).into_iter().take(MAX_PICKS) {
            let name = cut(&state.name_of(&mentioned), 32);
            text = text.replace(&format!("<@{mentioned}>"), &format!("@{name}"));
            picks.push((name, mentioned));
        }
        // Saved, each name goes back to whom it was.
        for (name, id) in picks {
            self.keep_pick(name, id);
        }
        self.stash_draft(tx);
        self.editing = Some(id);
        self.replying = None;
        self.eph_off(tx);
        self.composer.replace_text(text);
        self.composer.focused = true;
    }

    pub(super) fn stop_editing(&mut self, tx: &mut Tx) {
        self.editing = None;
        self.load_draft(tx);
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
        if !in_log {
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

    /// Files chosen to go with the next message: sent at once, put into
    /// the message when it is.
    pub(super) fn attach(&mut self, paths: Vec<std::path::PathBuf>, tx: &mut Tx) {
        let Some((key, channel)) = self.rows_for.clone() else {
            return;
        };
        if self.eph {
            self.attach_eph(&key, paths, tx);
            return;
        }
        let limit = self
            .server(&key)
            .and_then(|s| s.state.as_ref())
            .map_or(10, |st| st.server.limits.files_per_msg);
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
            let local = self.next_local;
            self.next_local += 1;
            let name = crate::fetch::safe_name(
                &path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            );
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
        _tx: &mut Tx,
    ) {
        // As many as wait in a composer, at most, at a time.
        const MOST: usize = 50;
        for path in paths {
            if self.attachments.iter().filter(|a| a.dir.is_some()).count() >= MOST {
                self.say_notice(tn("chat.filesMost", MOST as i64, &[]));
                break;
            }
            let local = self.next_local;
            self.next_local += 1;
            let name = crate::fetch::safe_name(
                &path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            );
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

    fn pick_files(&mut self, tx: &mut Tx) {
        tx.open_files(
            rune::FileDialogOptions::default(),
            |s: &mut Client, picked, tx| {
                if let Ok(Some(paths)) = picked {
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
        let games = self.games_button(&key, cx);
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
        let can_send = !s.timed_out() && (dm_peer.is_some() || c.is_some_and(|c| c.can("send")));
        let can_attach = if self.eph {
            state.server.limits.eph_files > 0
                && (dm_peer.is_some() || c.is_some_and(|c| c.can("attach")))
                && can_send
        } else {
            dm_peer.is_none()
                && self.editing.is_none()
                && state.server.limits.upload > 0
                && c.is_some_and(|c| c.can("attach"))
                && can_send
        };
        let timed_out = state.me.muted_until.filter(|_| s.timed_out());
        let label = if dm_peer.is_some() {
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
            // `h1`: "#general" (or "@name"), the sign quiet and close.
            .child(
                row()
                    .child(
                        text(if dm_peer.is_some() { "@" } else { "#" })
                            .font(weight(TEXT_M, MEDIUM))
                            .color(th.text_3)
                            .nowrap()
                            .mr(S1),
                    )
                    .child(
                        text(name.trim_start_matches('@').to_owned())
                            .font(weight(TEXT_M, MEDIUM))
                            .color(th.text)
                            .nowrap(),
                    ),
            )
            .child(
                parts::small(topic, th.text_3)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0)
                    .ml(S3),
            )
            .child(games)
            .child(
                parts::icon_btn("chat-members-toggle", "users", false, th)
                    .named(t("chat.members.toggle"))
                    .on_press(|s: &mut Client| {
                        s.prefs.members_open = !s.prefs.members_open;
                        s.save_prefs();
                    }),
            );
        // The messages stand at the foot of their room and stay there while
        // more come; only the rows near what is seen are built. Above a few
        // of them there is empty room, which the first child takes.
        let messages = col()
            .key(LIST)
            .grow(1.0)
            .min_h(0.0)
            .w_full()
            .scroll(ScrollSpec::stick_bottom())
            .child(el().grow(1.0))
            .child(
                col()
                    .key("chat-rows")
                    .w_full()
                    .growth(GrowthSpec::default())
                    .virtual_rows(
                        self.rows.len(),
                        48.0,
                        |s: &Client, i| Cow::Owned(s.row_key(i)),
                        |s: &Client, i| s.chat_row(i),
                    )
                    // The keys are asked for again only when the rows changed.
                    .virtual_rows_version(rows_version(&self.rows))
                    .on_visible_rows(|s: &mut Client, seen| s.rows_seen(seen)),
            );
        // Watched screens and a game stand under the header, above the
        // messages, as on the web (`ScreenStage`).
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
                }
            })
            .child(header)
            .children(stage)
            .children(game)
            .children(self.kept_view())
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
            Some(Row::Edge(_)) => "chat-edge".into(),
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
            Some(Row::Edge(label)) => row()
                .w_full()
                .px(S5)
                .pt(S5)
                .pb(S4)
                .justify_center()
                .child(quiet(label.clone())),
            Some(Row::Day(label)) => row()
                .w_full()
                .px(S5)
                .pt(S5)
                .pb(S2)
                .justify_center()
                .child(quiet(label.clone())),
            Some(Row::Msg(m)) => message(m.clone(), th),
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
        // Asking changes nothing that is drawn.
        false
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
        // Where the line to write in is not drawn, it cannot keep the keys:
        // a field that is not in the window has none, and the window's own
        // keys (`Client::on_key`) go on working.
        if let Some(until) = timed_out {
            return footer.child(parts::hint(
                tp("chat.timedOut", &[("until", &time::full(until))]),
                th,
            ));
        }
        if !can_send {
            return footer.child(parts::hint(t("chat.readOnly"), th));
        }
        // "Message #general", as the web client says it.
        let placeholder = tp("chat.composer.placeholder", &[("label", label)]);
        // What one looks at is old: the way back.
        if self.server(key).is_some_and(|s| s.newer_missing(channel)) {
            let (k, c) = (key.to_owned(), channel.to_owned());
            footer = footer.child(
                row()
                    .key("chat-present")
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
                    .on_press_tx(move |s: &mut Client, tx| s.jump_present(&k, &c, tx)),
            );
        }
        if let Some((notice, _)) = &self.notice {
            footer = footer.child(
                row()
                    .px(S3)
                    .pb(S2)
                    .child(parts::error_text(notice.clone(), th).grow(1.0).shrink()),
            );
        }
        // Ephemeral, replying or editing: a line that says so, with a way out.
        let mode: Option<El> = if self.eph {
            let dm = self.server(key).and_then(|s| s.dm_peer(channel)).is_some();
            let ttl = self.eph_ttl;
            let shown = EPH_TTLS
                .iter()
                .find(|(s, _)| *s == ttl)
                .map_or_else(String::new, |(_, k)| t(k));
            Some(
                mode_bar(
                    t(if dm {
                        "chat.eph.modeDm"
                    } else {
                        "chat.eph.mode"
                    }),
                    Some(
                        row()
                            .key("chat-eph-ttl")
                            .gap(S1)
                            .cursor(Cursor::Pointer)
                            .child(parts::small(t("chat.eph.ttl"), th.text_2).nowrap())
                            .child(underlined(shown, th.text).nowrap())
                            .on_press(|s: &mut Client| {
                                let at = EPH_TTLS
                                    .iter()
                                    .position(|(ttl, _)| *ttl == s.eph_ttl)
                                    .unwrap_or(0);
                                s.eph_ttl = EPH_TTLS[(at + 1) % EPH_TTLS.len()].0;
                            }),
                    ),
                    th,
                )
                .child(
                    parts::icon_btn("chat-stop-eph", "x", false, th)
                        .size(24.0, 24.0)
                        .named(t("common.cancel"))
                        .on_press(|s: &mut Client| {
                            s.eph = false;
                            s.eph_picks.clear();
                        }),
                ),
            )
        } else if self.editing.is_some() {
            Some(
                mode_bar(t("chat.editing"), None, th).child(
                    parts::icon_btn("chat-stop-edit", "x", false, th)
                        .named(t("common.cancel"))
                        .size(24.0, 24.0)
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
            let offer_notify = author.as_ref().is_some_and(|a| *a != self.me)
                && self.server(key).is_some_and(|s| s.has("mention"));
            Some(
                mode_bar(
                    tp("chat.replying", &[("name", &name)]),
                    offer_notify.then(|| {
                        parts::check("chat-reply-notify", t("chat.notify"), notify, th).on_press(
                            |s: &mut Client| {
                                if let Some((_, n)) = &mut s.replying {
                                    *n = !*n;
                                }
                            },
                        )
                    }),
                    th,
                )
                .child(
                    parts::icon_btn("chat-stop-reply", "x", false, th)
                        .named(t("common.cancel"))
                        .size(24.0, 24.0)
                        .on_press(|s: &mut Client| s.replying = None),
                ),
            )
        } else {
            None
        };
        footer = footer.children(mode);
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
            let mut pop = parts::popover(th).pin(Some(S5), None, Some(S5), Some(80.0));
            for (i, (id, name)) in mention.candidates.iter().enumerate() {
                // Namesakes are told apart by the start of their key.
                let namesake = mention
                    .candidates
                    .iter()
                    .filter(|(_, other)| other == name)
                    .count()
                    > 1;
                let label = if namesake {
                    format!("@{name}  ·  {}", super::cut_id(id))
                } else {
                    format!("@{name}")
                };
                let mut item =
                    parts::menu_item(format!("chat-mention-{i}"), None, label, false, th);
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
        // The palette of commands, or the list open in a command's fields.
        footer = footer
            .children(self.palette_view())
            .children(self.form_list_view());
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
        let field = rune::auto_grow(
            text_input(&self.composer, TEXT_M)
                .key(COMPOSER)
                .color(th.text)
                .selection_color(th.accent_soft)
                .placeholder(placeholder.trim(), th.text_3)
                .on_edit(|s: &mut Client| &mut s.composer)
                .on_input_change(|s: &mut Client, tx| {
                    parts::cap(&mut s.composer, 4000);
                    s.composer_changed(tx);
                    s.palette_changed();
                })
                .on_submit(|s: &mut Client, tx| {
                    let enter = KeyEvent {
                        key: rune::Key::Enter,
                        mods: Default::default(),
                    };
                    if !s.palette_key(&enter, tx) && !s.mention_pick(tx) {
                        s.send_line(tx);
                    }
                })
                .on_input_key(|s: &mut Client, e: &KeyEvent, tx| match e.key {
                    // The palette takes its keys first.
                    _ if s.palette_key(e, tx) => true,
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
                }),
            1,
            8,
        )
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
            .border(
                2.0,
                if self.composer.focused {
                    th.accent_soft
                } else {
                    transparent()
                },
            )
            .border_layout()
            .on_press(|s: &mut Client| s.composer.focused = true);
        if let Some(form) = self.form_view() {
            return footer.child(bar.items_center().child(form));
        }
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
                .on_press(|s: &mut Client| {
                    s.eph = !s.eph;
                    s.eph_picks.clear();
                    s.replying = None;
                }),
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
        if !self.composer.text.is_empty() || has_files {
            bar = bar.child(
                parts::icon_btn_c("chat-send", "send", th.accent, th)
                    .named(t("chat.send"))
                    .on_press_tx(|s: &mut Client, tx| s.send_line(tx)),
            );
        }
        footer.child(bar)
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
    /// A row of message `id` by `author` (called `name`) that offers
    /// nothing and shows no more than its text: where a message is drawn
    /// outside the list (kept at the top), and the start of a test's row.
    pub(super) fn bare(id: &str, author: &str, name: &str, me: &str) -> MsgRow {
        MsgRow {
            id: id.to_owned(),
            author: author.to_owned(),
            name: name.to_owned(),
            face: None,
            bot: false,
            face_hash: None,
            head: true,
            time: String::new(),
            full: String::new(),
            blocks: Rc::new(Vec::new()),
            verified: true,
            edited: None,
            pending: false,
            failed: None,
            reactions: Vec::new(),
            quote: None,
            files: Vec::new(),
            ping: false,
            marked: false,
            mine: author == me,
            can_edit: false,
            can_delete: false,
            can_react: false,
            can_reply: false,
            blocked: false,
            long: false,
            expanded: false,
            names: BTreeMap::new(),
            me: me.to_owned(),
            revealed: Vec::new(),
            game: None,
            panel: None,
            pressable: false,
            pressed: None,
            said: None,
            progress_at: None,
            can_keep: false,
            kept: false,
            ran: None,
            sig: 0,
        }
    }

    fn clone_of(m: &MsgRow) -> MsgRow {
        MsgRow {
            id: m.id.clone(),
            author: m.author.clone(),
            name: m.name.clone(),
            face: m.face.clone(),
            bot: m.bot,
            face_hash: m.face_hash.clone(),
            head: m.head,
            time: m.time.clone(),
            full: m.full.clone(),
            blocks: m.blocks.clone(),
            verified: m.verified,
            edited: m.edited.clone(),
            pending: m.pending,
            failed: m.failed.clone(),
            reactions: m.reactions.clone(),
            quote: m.quote.clone(),
            files: m.files.clone(),
            ping: m.ping,
            marked: m.marked,
            mine: m.mine,
            can_edit: m.can_edit,
            can_delete: m.can_delete,
            can_react: m.can_react,
            can_reply: m.can_reply,
            blocked: m.blocked,
            long: m.long,
            expanded: m.expanded,
            names: m.names.clone(),
            me: m.me.clone(),
            revealed: m.revealed.clone(),
            game: m.game.clone(),
            panel: m.panel.clone(),
            pressable: m.pressable,
            pressed: m.pressed.clone(),
            said: m.said.clone(),
            progress_at: m.progress_at,
            can_keep: m.can_keep,
            kept: m.kept,
            ran: m.ran.clone(),
            sig: m.sig,
        }
    }

    /// A number that changes when anything drawn of the row does.
    fn signature(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.id.hash(&mut h);
        self.name.hash(&mut h);
        self.face.is_some().hash(&mut h);
        self.bot.hash(&mut h);
        self.face_hash.hash(&mut h);
        self.head.hash(&mut h);
        self.time.hash(&mut h);
        format!("{:?}", self.blocks).hash(&mut h);
        self.verified.hash(&mut h);
        self.edited.hash(&mut h);
        self.pending.hash(&mut h);
        self.failed.hash(&mut h);
        self.reactions.hash(&mut h);
        self.quote.as_ref().map(|q| &q.text).hash(&mut h);
        for f in &self.files {
            f.hash.hash(&mut h);
            f.removed.hash(&mut h);
            f.picture.is_some().hash(&mut h);
        }
        self.ping.hash(&mut h);
        self.marked.hash(&mut h);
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
        // An edit of the panel, or the mark going, is another row.
        format!("{:?}", self.panel).hash(&mut h);
        (self.pressable, &self.pressed, &self.said).hash(&mut h);
        (self.progress_at, self.can_keep, self.kept).hash(&mut h);
        self.ran.hash(&mut h);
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
    fn eph_row(&self, e: &EphItem, state: &schatter_core::State, me: &str, now: Instant) -> EphRow {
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
            face: None,
            bot: state.is_bot(&e.author),
            face_hash: state.members.get(&e.author).and_then(|m| m.avatar.clone()),
            head: true,
            time: String::new(),
            full: String::new(),
            blocks: self.parsed.borrow_mut().get(&format!("e:{}", e.id), &shown),
            verified: true,
            edited: None,
            pending: false,
            failed: None,
            reactions: Vec::new(),
            quote: None,
            files: Vec::new(),
            ping: false,
            marked: false,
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
            panel: None,
            pressable: false,
            pressed: None,
            said: None,
            progress_at: None,
            can_keep: false,
            kept: false,
            ran: None,
            sig: 0,
        };
        let files: Vec<EphFileRow> = e
            .files
            .iter()
            .enumerate()
            .map(|(i, f)| EphFileRow {
                name: f.name.clone(),
                size: f.size,
                got: f.got,
                data: f.data.clone(),
                error: f.error.clone(),
                covered: f.spoiler && !self.revealed.contains(&format!("{}:eph{i}", e.id)),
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
        if text.chars().count() > 4000 {
            self.say_notice(t("chat.message.tooLong"));
            return false;
        }
        let Ok(id) = schatter_core::new_id() else {
            return false;
        };
        let ttl = self.eph_ttl;
        let picks: Vec<(crate::net::EphPick, u64)> = std::mem::take(&mut self.eph_picks);
        let me = self.me.clone();
        let Some(s) = self.server_mut(key) else {
            return false;
        };
        if s.ephemeral.len() >= 200 {
            s.ephemeral.remove(0);
        }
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
        });
        s.drafts.remove(channel);
        self.send(Cmd::Ephemeral {
            server: key.clone(),
            channel: channel.to_owned(),
            id,
            text,
            files: picks.into_iter().map(|(p, _)| p).collect(),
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
    fn save_eph(&mut self, name: String, data: std::sync::Arc<Vec<u8>>, tx: &mut Tx) {
        let dir = std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .map(|h| h.join("Downloads"))
            .filter(|d| d.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        let suggested = crate::fetch::safe_name(&name);
        let options = rune::FileDialogOptions {
            directory: Some(dir),
            file_name: Some(suggested),
            ..Default::default()
        };
        tx.save_file(options, move |s: &mut Client, picked, _| {
            if let Ok(Some(to)) = picked {
                s.send(Cmd::SaveBytes { name, data, to });
            }
        });
    }
}

fn eph_message(e: Rc<EphRow>, th: &Theme) -> El {
    let id = e.m.id.clone();
    let gutter = row().w(36.0).justify_center().pt(2.0).child(parts::avatar(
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
    ));
    let mut head = row()
        .center_y()
        .gap(S2)
        .min_h(28.0)
        .child(
            text(e.m.name.clone())
                .font(weight(TEXT_M, MEDIUM))
                .color(th.text)
                .nowrap(),
        )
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
        .child(el().grow(1.0));
    if e.sending {
        let id = id.clone();
        head = head.child(
            underlined(t("chat.eph.stop"), th.text_2)
                .key(format!("chat-eph-stop-{id}"))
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
    if !e.m.blocks.is_empty() {
        body = body.child(super::rich::blocks(&e.m, th));
    }
    if e.m.long {
        body = body.child(more_toggle(&e.m, th));
    }
    if !e.files.is_empty() {
        let mut files = row().flex_wrap().gap(S2).pt(S1);
        for (i, f) in e.files.iter().enumerate() {
            let state = match (&f.error, &f.data) {
                (Some(why), _) => cut(why, 80),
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
                .child(icon("file", 20.0, th.text_3))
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
                let (name, data) = (f.name.clone(), data.clone());
                tile = tile.child(
                    parts::icon_btn(format!("chat-eph-save-{id}-{i}"), "download", false, th)
                        .named(tp("chat.file.download", &[("name", &f.name)]))
                        .on_press_tx(move |s: &mut Client, tx| {
                            s.save_eph(name.clone(), data.clone(), tx)
                        }),
                );
            }
            files = files.child(tile);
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
fn pending_message(p: &Pending, channel: &str, me: &str) -> Message {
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
    }
}

/// The files a message names, and whether the server still has each.
fn meta_files(meta: &Value, m: &Message) -> Vec<FileView> {
    let Some(files) = meta.get("files").and_then(Value::as_array) else {
        return Vec::new();
    };
    files
        .iter()
        .take(20)
        .filter_map(|f| serde_json::from_value::<MetaFile>(f.clone()).ok())
        .filter(|f| f.h.len() == 64 && f.h.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(|f| FileView {
            removed: !m.files.iter().any(|r| r.h == f.h) && m.seq != i64::MAX,
            hash: f.h,
            // As it would be saved: a name that reads one way and is
            // written another is not shown as it came.
            name: cut(&crate::fetch::safe_name(&f.n), 120),
            size: f.s,
            mime: cut(&f.m, 100),
            thumb: f
                .t
                .filter(|t| t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit())),
            width: f.w,
            height: f.ht,
            spoiler: f.sp,
            picture: None,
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

/// Bytes as people read them.
pub fn size(n: u64) -> String {
    match n {
        0..1024 => format!("{n} B"),
        1024..1_048_576 => format!("{:.0} KB", n as f64 / 1024.0),
        _ => format!("{:.1} MB", n as f64 / 1_048_576.0),
    }
}

/// Words with a line under them: something to press, said in the text.
fn underlined(label: impl Into<String>, colour: Color) -> El {
    let label = label.into();
    let line = Span::new(0, label.len()).underline(colour);
    text(label).font(TEXT_S).color(colour).spans([line])
}

/// The message `msg` of `channel` whose panel is pressed: in the log, or
/// kept at the top.
fn panel_message<'a>(
    state: &'a schatter_core::State,
    channel: &str,
    msg: &str,
) -> Option<&'a Message> {
    state
        .log(channel)
        .and_then(|log| log.messages.iter().rev().find(|m| m.id == msg))
        .or_else(|| {
            state
                .kept(channel)
                .into_iter()
                .map(|(m, _)| m)
                .find(|m| m.id == msg)
        })
}

/// The panel a message draws: the core's (signed, its author marked a bot
/// now, sound), and none for a message still on its way out or folded away
/// as of someone blocked. Otherwise the text stands alone.
fn panel_of(
    state: &schatter_core::State,
    m: &Message,
    pending: bool,
    folded: bool,
) -> Option<Rc<schatter_core::Panel>> {
    if pending || folded {
        return None;
    }
    state.panel(m).map(Rc::new)
}

/// A command someone ran, drawn as one quiet line, with the way to delete
/// it when pointed at.
fn ran_row(m: &MsgRow, words: &[String], bot: &str, th: &Theme) -> El {
    let mut line = row()
        .key(format!("chat-row-{}", m.id))
        .hover_group()
        .w_full()
        .px(S5)
        .py(2.0)
        .hover_fill(th.surface_side)
        .child(super::command::quiet_line(m, words, bot, th));
    if m.can_delete {
        let (id, mine) = (m.id.clone(), m.mine);
        line = line.child(
            parts::toolbar(th)
                .pin(None, Some(-16.0), Some(S5), None)
                .group_opacity(0.0, 1.0)
                .child(
                    parts::icon_btn(format!("chat-t-del-{}", m.id), "trash", false, th)
                        .named(t("chat.deleteMessage"))
                        .on_press_tx(move |s: &mut Client, tx| s.confirm_delete(&id, mine, tx)),
                ),
        );
    }
    col().w_full().pt(S3).child(line)
}

/// One message, drawn.
fn message(m: Rc<MsgRow>, th: &Theme) -> El {
    if let Some((words, bot)) = &m.ran {
        return ran_row(&m, words, bot, th);
    }
    // The row is a hover group: the toolbar and the time in the gutter
    // show while it is pointed at.
    let mut line = row()
        .key(format!("chat-row-{}", m.id))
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
    if m.marked {
        line = line.fill(th.accent_soft);
    }
    // The gutter: the picture, or the time when pointed at.
    let gutter = row().w(36.0).justify_center().pt(2.0);
    let gutter = if m.head {
        gutter.child(parts::avatar(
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
    } else {
        gutter.child(
            text(m.time.clone())
                .font(text_of(11.0))
                .color(th.text_3)
                .nowrap()
                .group_opacity(0.0, 1.0),
        )
    };
    let mut body = col().grow(1.0).min_w(0.0);
    if let Some(q) = &m.quote {
        let id = q.id.clone();
        body = body.child(
            row()
                .key(format!("chat-quote-{}", m.id))
                .center_y()
                .gap(S1)
                .cursor(Cursor::Pointer)
                .child(icon("reply", 14.0, th.text_3))
                .child(parts::small(q.text.clone(), th.text_3).truncate())
                .on_press_tx(move |s: &mut Client, tx| {
                    if let Some((key, channel)) = s.rows_for.clone() {
                        s.jump(&key, &channel, &id, tx);
                    }
                }),
        );
    }
    if m.head {
        // The name and the time stand on one line of writing: the smaller
        // one is lifted by what its line is shorter below.
        body = body.child(
            row()
                .items_end()
                .gap(S2)
                // A bot's name stands a tone back, and says what it is.
                .child(
                    text(m.name.clone())
                        .font(weight(TEXT_M, MEDIUM))
                        .color(if m.bot { th.text_2 } else { th.text })
                        .nowrap(),
                )
                .children(
                    m.bot
                        .then(|| parts::small(t("people.bot"), th.text_3).nowrap().pb(1.0)),
                )
                .child(
                    parts::small(m.time.clone(), th.text_3)
                        .key(format!("chat-time-{}", m.id))
                        .nowrap()
                        .pb(1.0)
                        .help(m.full.clone()),
                ),
        );
    }
    if m.blocked {
        let id = m.id.clone();
        body = body.child(
            parts::small(t("chat.blocked"), th.text_3)
                .key(format!("chat-blocked-{}", m.id))
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut Client| {
                    s.revealed.insert(format!("{id}:blocked"));
                    s.rebuild();
                }),
        );
    } else {
        let mut said = col().child(super::rich::blocks(&m, th));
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
        if let Some(panel) = &m.panel {
            let pressing = m.pressable.then(|| super::panel::Pressing {
                press: Client::panel_act,
                waiting: m.pressed.as_deref(),
            });
            body = body.child(super::panel::panel(
                &m.id,
                &m.id,
                panel,
                pressing,
                m.said.as_deref(),
                m.progress_at,
                th,
            ));
        }
    }
    if let Some(edited) = &m.edited {
        body = body.child(
            parts::small(t("chat.edited"), th.text_3)
                .key(format!("chat-edited-{}", m.id))
                .help(edited.clone()),
        );
    }
    // Reactions, at the foot of the message.
    if !m.reactions.is_empty() {
        let mut chips = row().flex_wrap().gap(S1).pt(S1);
        for (emoji, n, mine) in &m.reactions {
            let (id, e, mine) = (m.id.clone(), emoji.clone(), *mine);
            let can = m.can_react;
            chips = chips.child(
                parts::chip(format!("chat-r-{}-{emoji}", m.id), mine, th)
                    .help(tn("chat.reactionCount", i64::from(*n), &[("emoji", emoji)]))
                    .child(parts::words(emoji.clone(), th.text).nowrap())
                    .child(parts::small(
                        n.to_string(),
                        if mine { th.text } else { th.text_2 },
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
            chips = chips.child(
                parts::chip(format!("chat-radd-{}", m.id), false, th)
                    .help(t("chat.reactionAdd"))
                    .child(icon("smile", 14.0, th.text_3))
                    .on_press_tx(move |s: &mut Client, tx| s.pick_reaction(id.clone(), tx)),
            );
        }
        body = body.child(chips);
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
                        .cursor(Cursor::Pointer)
                        .on_press_tx(move |s: &mut Client, tx| s.send_again(&again, tx)),
                )
                .child(
                    underlined(t("chat.discard"), th.danger)
                        .key(format!("chat-discard-{}", m.id))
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
        tools = tools.child(
            parts::icon_btn(format!("chat-t-react-{}", m.id), "smile", false, th)
                .named(t("chat.reactionAdd"))
                .on_press_tx(move |s: &mut Client, tx| s.pick_reaction(id.clone(), tx)),
        );
    }
    if m.can_reply {
        any = true;
        let id = m.id.clone();
        tools = tools.child(
            parts::icon_btn(format!("chat-t-reply-{}", m.id), "reply", false, th)
                .named(t("chat.reply"))
                .on_press_tx(move |s: &mut Client, tx| {
                    s.editing = None;
                    s.replying = Some((id.clone(), true));
                    s.eph_off(tx);
                    s.composer.focused = true;
                }),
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
    if m.can_keep {
        any = true;
        let (id, on) = (m.id.clone(), !m.kept);
        let words = t(if m.kept {
            "chat.kept.letGo"
        } else {
            "chat.kept.keep"
        });
        tools = tools.child(
            parts::icon_btn(format!("chat-t-keep-{}", m.id), "pin", false, th)
                .named(words)
                .on_press(move |s: &mut Client| s.keep(&id, on)),
        );
    }
    if m.can_delete {
        any = true;
        let (id, mine) = (m.id.clone(), m.mine);
        tools = tools.child(
            parts::icon_btn(format!("chat-t-del-{}", m.id), "trash", false, th)
                .named(t("chat.deleteMessage"))
                .on_press_tx(move |s: &mut Client, tx| s.confirm_delete(&id, mine, tx)),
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

impl Client {
    /// Asks whether to delete message `id` of the channel looked at.
    fn confirm_delete(&mut self, id: &str, mine: bool, tx: &mut Tx) {
        let Some((key, channel)) = self.rows_for.clone() else {
            return;
        };
        let confirm = super::dialogs::Confirm {
            title: t("chat.delete.title"),
            body: if mine {
                t("chat.delete.own")
            } else {
                t("chat.delete.other")
            },
            action: t("common.delete"),
            danger: true,
            then: super::dialogs::Then::DeleteMessage {
                server: key,
                channel,
                id: id.to_owned(),
            },
        };
        self.open(super::Dialog::Confirm(confirm), tx);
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

    /// A press on the panel of message `msg` in the channel looked at: a
    /// choice's list opened, or a button or option pressed. Asked again of
    /// what is known now, not of what was drawn: the server lists
    /// `press`, the message is a bot's with that panel and not one's own,
    /// and no press of it waits.
    pub(super) fn panel_act(&mut self, msg: &str, act: super::panel::Act) {
        use super::panel::Act;
        let Some((key, channel)) = self.rows_for.clone() else {
            return;
        };
        let me = self.me.clone();
        let Some(s) = self.server(&key) else { return };
        let Some(state) = &s.state else { return };
        let Some(m) = panel_message(state, &channel, msg) else {
            return;
        };
        if !s.has("press") || m.author == me || s.presses.waiting_on(msg).is_some() {
            return;
        }
        let Some(panel) = state.panel(m) else { return };
        let bot = m.author.clone();
        match act {
            Act::Open { choice, place } => {
                let known = panel
                    .blocks
                    .iter()
                    .any(|b| matches!(b, schatter_core::panel::Block::Choice(c) if c.id == choice));
                if known {
                    self.trace(|| format!("press open {choice}"));
                    self.panel_menu = Some((key, msg.to_owned(), choice, place));
                    self.rebuild();
                }
            }
            Act::Press(button) => {
                self.panel_menu = None;
                if schatter_core::press::target(&panel, &button).is_none() {
                    self.rebuild();
                    return;
                }
                let now = Instant::now();
                let started = self
                    .server_mut(&key)
                    .is_some_and(|s| s.presses.start(&channel, msg, &button, &bot, now));
                if started {
                    self.trace(|| format!("press {msg} {button}"));
                    self.send(Cmd::Press {
                        server: key,
                        channel,
                        msg: msg.to_owned(),
                        button,
                    });
                }
                self.rebuild();
            }
        }
    }

    /// Asks what is kept at the top of `channel` (feature `kept`; not in
    /// `ready`): when it is opened, and after each `ready`. Only for a
    /// channel, not a conversation between two.
    pub(super) fn ask_kept(&mut self, key: &str, channel: &str) {
        let Some(s) = self.server(key) else { return };
        let is_channel = s
            .state
            .as_ref()
            .and_then(|st| st.channel(channel))
            .is_some_and(|c| c.kind != ChannelKind::Dm);
        if !s.has("kept") || !is_channel {
            return;
        }
        self.send(Cmd::Request {
            server: key.to_owned(),
            request: Request::KeptGet {
                channel: channel.to_owned(),
            },
        });
    }

    /// Keeps the panel of the bot's message `msg` at the top of the channel
    /// looked at (`on`), or lets it go. The server decides; what it keeps
    /// comes back as `kept`.
    pub(super) fn keep(&mut self, msg: &str, on: bool) {
        let Some((key, channel)) = self.rows_for.clone() else {
            return;
        };
        self.trace(|| format!("keep {msg} {on}"));
        self.act(
            &key,
            schatter_core::wire::Action::Keep {
                channel,
                msg: msg.to_owned(),
                on,
            },
            super::Acting::Other,
        );
    }

    /// Whether a progress drawn in the channel looked at still moves, so
    /// that the clock of a second draws it again: in a row of the list or
    /// a panel kept at the top.
    pub(super) fn progress_moving(&self) -> bool {
        let now = time::now_ms();
        let in_rows = self.rows.iter().any(|r| {
            matches!(r, Row::Msg(m) if m.panel.as_deref().is_some_and(|p| super::panel::moving(p, now)))
        });
        in_rows
            || self
                .kept_here()
                .is_some_and(|(_, kept)| kept.iter().any(|(_, p)| super::panel::moving(p, now)))
    }

    /// The panels kept at the top of the channel looked at, with the
    /// server they are of: the core's (`State::kept`), at most 3.
    fn kept_here(&self) -> Option<(&super::Server, Vec<(&Message, schatter_core::Panel)>)> {
        let (key, channel) = self.rows_for.as_ref()?;
        let s = self.server(key)?;
        if !s.has("kept") {
            return None;
        }
        Some((s, s.state.as_ref()?.kept(channel)))
    }

    /// Folds what is kept at the top of the channel looked at, or unfolds
    /// it: remembered per channel, in the settings.
    fn fold_kept(&mut self, fold: bool) {
        let Some((key, channel)) = self.rows_for.clone() else {
            return;
        };
        self.trace(|| format!("kept folded {fold}"));
        let name = format!("{key}/{channel}");
        self.prefs.kept_folded.retain(|k| *k != name);
        if fold && name.len() <= crate::store::MAX_KEPT_FOLDED_LEN {
            if self.prefs.kept_folded.len() >= crate::store::MAX_KEPT_FOLDED {
                self.prefs.kept_folded.remove(0);
            }
            self.prefs.kept_folded.push(name);
        }
        self.save_prefs();
    }

    /// The panels kept at the top of the channel looked at, above its
    /// messages (`Kept.svelte`): a tone apart, the bot's square and name,
    /// "bot" and "kept here", its text and its panel, in its newest edit.
    /// Folded, one line each: the name and the text.
    fn kept_view(&self) -> Option<El> {
        let th = &self.th;
        let (key, channel) = self.rows_for.as_ref()?;
        let (s, kept) = self.kept_here()?;
        if kept.is_empty() {
            return None;
        }
        let state = s.state.as_ref()?;
        let folded = self
            .prefs
            .kept_folded
            .iter()
            .any(|k| *k == format!("{key}/{channel}"));
        let now = time::now_ms();
        let press = s.has("press");
        let mut all = col()
            .key("chat-kept")
            .role("region")
            .label(t("chat.kept.label"))
            .gap(S2)
            .px(S5)
            .pt(S2)
            .w_full();
        for (m, panel) in kept {
            let name = cut(&state.name_of(&m.author), 64);
            let shown = cut(&m.content, markup::MAX_TEXT);
            let blocks = self.parsed.borrow_mut().get(&format!("k:{}", m.id), &shown);
            let fold = icon_btn_turned(folded, th).named(t(if folded {
                "chat.kept.unfold"
            } else {
                "chat.kept.fold"
            }));
            let fold =
                fold.key(format!("chat-kept-fold-{}", m.id))
                    .on_press(move |s: &mut Client| {
                        s.fold_kept(!folded);
                        s.rebuild();
                    });
            let mut meta = row()
                .center_y()
                .gap(S2)
                .w_full()
                .min_w(0.0)
                .child(
                    text(name.clone())
                        .font(weight(TEXT_M, MEDIUM))
                        .color(th.text_2)
                        .nowrap(),
                )
                .child(parts::small(t("people.bot"), th.text_3).nowrap())
                .child(parts::small(t("chat.kept.here"), th.text_3).nowrap());
            if folded {
                let line = markup::plain_of(&blocks, &|id| state.name_of(id));
                meta = meta.child(
                    parts::small(cut(&line, 200), th.text_2)
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                );
            } else {
                meta = meta.child(el().grow(1.0));
            }
            meta = meta.child(fold);
            let mut body = col().grow(1.0).min_w(0.0).child(meta);
            if !folded {
                let mut row_of = MsgRow::bare(&m.id, &m.author, &name, &self.me);
                row_of.blocks = blocks;
                row_of.names = markup::mentions(&m.content)
                    .into_iter()
                    .take(50)
                    .map(|id| {
                        let n = cut(&state.name_of(&id), 64);
                        (id, n)
                    })
                    .collect();
                body = body.child(super::rich::blocks(&row_of, th));
                let pressing = (press && m.author != self.me).then(|| super::panel::Pressing {
                    press: Client::panel_act,
                    waiting: s.presses.waiting_on(&m.id),
                });
                let said = s.presses.ended_on(&m.id).map(|(bot, why)| {
                    let key = match why {
                        super::panel::Why::Offline => "chat.panel.offline",
                        super::panel::Why::Silent => "chat.panel.silent",
                    };
                    tp(key, &[("name", &cut(&state.name_of(bot), 32))])
                });
                body = body.child(super::panel::panel(
                    &m.id,
                    &format!("kept-{}", m.id),
                    &panel,
                    pressing,
                    said.as_deref(),
                    super::panel::shown_at(&panel, now),
                    th,
                ));
            }
            let size = if folded { 18.0 } else { 36.0 };
            let face = parts::avatar(
                Face {
                    user: &m.author,
                    name: &name,
                    picture: None,
                    size,
                    online: true,
                    speaking: false,
                    bot: true,
                },
                th,
            );
            let mut item = row()
                .key(format!("chat-kept-{}", m.id))
                .gap(S4)
                .w_full()
                .min_w(0.0)
                .px(S4)
                .py(if folded { S2 } else { S3 })
                .radius(RADIUS)
                .fill(th.surface_side)
                .child(face)
                .child(body);
            item = if folded { item.center_y() } else { item };
            all = all.child(item);
        }
        Some(all)
    }

    /// Closes the open list of a panel's choice.
    pub(super) fn panel_menu_close(&mut self) {
        if self.panel_menu.take().is_some() {
            self.rebuild();
        }
    }

    /// The open list of a panel's choice, to hang from the root of the
    /// window: only while its message, its panel and the press are still
    /// there in the channel looked at.
    pub(super) fn panel_menu_view(&self) -> Option<El> {
        let (key, msg, choice, place) = self.panel_menu.as_ref()?;
        let (looked, channel) = self.rows_for.as_ref()?;
        if looked != key {
            return None;
        }
        let s = self.server(key)?;
        let state = s.state.as_ref()?;
        if !s.has("press") || s.presses.waiting_on(msg).is_some() {
            return None;
        }
        let m = panel_message(state, channel, msg)?;
        let panel = state.panel(m)?;
        let choice = panel.blocks.iter().find_map(|b| match b {
            schatter_core::panel::Block::Choice(c) if c.id == *choice => Some(c),
            _ => None,
        })?;
        Some(super::panel::choice_list(
            msg,
            place,
            choice,
            Client::panel_act,
            Client::panel_menu_close,
            &self.th,
        ))
    }

    fn pick_reaction(&mut self, id: String, tx: &mut Tx) {
        let Some((key, channel)) = self.rows_for.clone() else {
            return;
        };
        let picker = super::emoji::Picker::new(key, channel, id);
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
        let old = s.pending.remove(at);
        let Ok(id) = schatter_core::new_id() else {
            return;
        };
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
    fn a_countdown_is_minutes_or_hours() {
        assert_eq!(countdown(Duration::from_millis(59_001)), "1:00");
        assert_eq!(countdown(Duration::from_secs(3723)), "1:02:03");
    }

    // ---- a bot's panel in the row

    const BOT: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn bot_state() -> schatter_core::State {
        let ready: schatter_core::wire::Ready = serde_json::from_value(json!({
            "me": {"id": "a".repeat(64), "name": "Me", "role": "member"},
            "server": {"id": "s", "name": "S"},
            "members": [{"id": BOT, "name": "Harbour", "role": "member", "bot": true}],
            "channels": [{"id": "general", "name": "general", "kind": "text", "can": ["view"]}],
        }))
        .unwrap();
        schatter_core::State::new(ready)
    }

    fn panel_at(state: schatter_core::panel::Status) -> schatter_core::Panel {
        use schatter_core::panel::Button;
        schatter_core::Panel::new()
            .fields([("Asked by", "Olivia")])
            .status(state, "The build")
            .buttons([Button::new("again", "Again")])
            .choice("size", "Size", [("s", "Small"), ("l", "Large")])
    }

    fn bot_message(meta: Option<String>, verified: bool) -> Message {
        Message {
            seq: 1,
            id: "m1".into(),
            channel: "general".into(),
            author: BOT.into(),
            content: "The build is running.".into(),
            meta,
            ts: 1,
            at: 1,
            sig: String::new(),
            edit: None,
            reactions: Vec::new(),
            ping: false,
            files: Vec::new(),
            verified,
        }
    }

    fn row_of(panel: Option<Rc<schatter_core::Panel>>) -> MsgRow {
        let mut row = MsgRow::bare("m1", BOT, "Harbour", &"a".repeat(64));
        row.bot = true;
        row.time = "12:00".into();
        row.panel = panel;
        row.sig = row.signature();
        row
    }

    #[test]
    fn a_row_has_the_panel_of_a_signed_message_of_a_bot_only() {
        use schatter_core::panel::Status;
        let mut state = bot_state();
        let meta = panel_at(Status::Busy).to_meta().unwrap();
        let m = bot_message(Some(meta.clone()), true);
        assert_eq!(
            panel_of(&state, &m, false, false).as_deref(),
            Some(&panel_at(Status::Busy))
        );
        // Not while it is on its way out, nor folded away.
        assert!(panel_of(&state, &m, true, false).is_none());
        assert!(panel_of(&state, &m, false, true).is_none());
        // Not of a message whose signature failed.
        assert!(
            panel_of(
                &state,
                &bot_message(Some(meta.clone()), false),
                false,
                false
            )
            .is_none()
        );
        // Not of a broken one: the text stands alone.
        let broken = meta.replace("\"v\":1", "\"v\":2");
        assert!(panel_of(&state, &bot_message(Some(broken), true), false, false).is_none());
        // The mark goes, and the panel with it.
        if let Some(member) = state.members.get_mut(BOT) {
            member.bot = false;
        }
        assert!(panel_of(&state, &m, false, false).is_none());
    }

    #[test]
    fn a_kept_panel_is_found_to_press_and_a_list_changes_with_the_frames() {
        use schatter_core::panel::Status;
        use schatter_core::wire::Frame;
        let mut state = bot_state();
        let meta = panel_at(Status::Busy).to_meta().unwrap();
        let mut m = bot_message(Some(meta), true);
        m.id = "k1".into();
        // Not in the log: found among what is kept, once it is.
        assert!(panel_message(&state, "general", "k1").is_none());
        state.apply(&Frame::Kept {
            channel: "general".into(),
            messages: vec![m.clone()],
        });
        assert_eq!(state.kept("general").len(), 1);
        assert_eq!(
            panel_message(&state, "general", "k1").map(|m| m.id.as_str()),
            Some("k1")
        );
        // A person's message, or one of another channel, is not kept.
        let mut person = m.clone();
        person.author = "c".repeat(64);
        let mut elsewhere = m.clone();
        elsewhere.channel = "other".into();
        state.apply(&Frame::Kept {
            channel: "general".into(),
            messages: vec![person, elsewhere],
        });
        assert!(state.kept("general").is_empty());
        assert!(panel_message(&state, "general", "k1").is_none());
        // Let go of, by the list that comes next.
        state.apply(&Frame::Kept {
            channel: "general".into(),
            messages: vec![m],
        });
        assert_eq!(state.kept("general").len(), 1);
        state.apply(&Frame::Kept {
            channel: "general".into(),
            messages: Vec::new(),
        });
        assert!(state.kept("general").is_empty());
    }

    #[test]
    fn a_progress_shown_and_keeping_are_another_row() {
        use schatter_core::panel::Status;
        let base = || row_of(Some(Rc::new(panel_at(Status::Idle))));
        let sig = |f: &dyn Fn(&mut MsgRow)| {
            let mut row = base();
            f(&mut row);
            row.signature()
        };
        let all = [
            sig(&|_| {}),
            sig(&|r| r.progress_at = Some(3)),
            sig(&|r| r.progress_at = Some(4)),
            sig(&|r| r.can_keep = true),
            sig(&|r| {
                r.can_keep = true;
                r.kept = true;
            }),
        ];
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert_ne!(a, b);
            }
        }
        let mut row = base();
        (row.progress_at, row.can_keep, row.kept) = (Some(9), true, true);
        let copy = MsgRow::clone_of(&row);
        assert_eq!(
            (copy.progress_at, copy.can_keep, copy.kept),
            (Some(9), true, true)
        );
        // Drawn with the tool to keep, and to let go.
        let th = Theme::new(&super::super::theme::Look::default(), false);
        let _ = message(Rc::new(row), &th);
    }

    #[test]
    fn a_command_is_a_quiet_line_of_its_own() {
        let th = Theme::new(&super::super::theme::Look::default(), false);
        let mut row = row_of(None);
        let plain = row.signature();
        row.ran = Some((vec!["deploy".into(), "Live".into()], "Example".into()));
        let ran = row.signature();
        assert_ne!(plain, ran);
        row.ran = Some((vec!["deploy".into(), "Staging".into()], "Example".into()));
        assert_ne!(ran, row.signature(), "its words are part of the row");
        assert_eq!(MsgRow::clone_of(&row).ran, row.ran);
        row.can_delete = true;
        let _ = message(Rc::new(row), &th);
    }

    #[test]
    fn a_change_of_the_panel_is_another_row() {
        use schatter_core::panel::Status;
        let busy = row_of(Some(Rc::new(panel_at(Status::Busy))));
        let done = row_of(Some(Rc::new(panel_at(Status::Done))));
        let none = row_of(None);
        assert_ne!(busy.sig, done.sig, "an edit of the panel redraws");
        assert_ne!(busy.sig, none.sig, "the mark going redraws");
        assert_eq!(busy.sig, row_of(Some(Rc::new(panel_at(Status::Busy)))).sig);
        // A row cloned keeps it.
        assert_eq!(MsgRow::clone_of(&busy).panel, busy.panel);
    }

    #[test]
    fn a_row_with_a_panel_is_drawn() {
        use schatter_core::panel::Status;
        let th = Theme::new(&super::super::theme::Look::default(), false);
        for state in [Status::Idle, Status::Busy, Status::Done, Status::Failed] {
            let _ = message(Rc::new(row_of(Some(Rc::new(panel_at(state))))), &th);
        }
        // Pressable, waiting on a button or an option, ended unanswered.
        for (pressed, said) in [
            (None, None),
            (Some("again"), None),
            (Some("l"), None),
            (None, Some("No answer from Harbour.")),
        ] {
            let mut row = row_of(Some(Rc::new(panel_at(Status::Idle))));
            row.pressable = true;
            row.pressed = pressed.map(str::to_owned);
            row.said = said.map(str::to_owned);
            let _ = message(Rc::new(row), &th);
        }
    }

    #[test]
    fn a_press_and_how_it_ended_are_another_row() {
        use schatter_core::panel::Status;
        let base = || row_of(Some(Rc::new(panel_at(Status::Idle))));
        let sig = |f: &dyn Fn(&mut MsgRow)| {
            let mut row = base();
            f(&mut row);
            row.signature()
        };
        let plain = sig(&|_| {});
        let pressable = sig(&|r| r.pressable = true);
        let waiting = sig(&|r| {
            r.pressable = true;
            r.pressed = Some("again".into());
        });
        let other = sig(&|r| {
            r.pressable = true;
            r.pressed = Some("s".into());
        });
        let ended = sig(&|r| {
            r.pressable = true;
            r.said = Some("Harbour is not connected.".into());
        });
        let all = [plain, pressable, waiting, other, ended];
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert_ne!(a, b);
            }
        }
        let mut row = base();
        row.pressed = Some("again".into());
        row.said = Some("x".into());
        row.pressable = true;
        let copy = MsgRow::clone_of(&row);
        assert_eq!(
            (copy.pressable, copy.pressed, copy.said),
            (true, Some("again".into()), Some("x".into()))
        );
    }
}
