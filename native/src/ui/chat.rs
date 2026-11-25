//! A channel (`Chat.svelte`): its header, its messages grouped by author
//! and day, with formatting, replies, reactions, files, edits and
//! deletions, and the line to write in with mentions, replies, edits and
//! attachments.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Context, Focusable, ImageSource, IntoElement, SharedString, WeakEntity,
    Window, div, list, prelude::*, px,
};
use schatter_core::wire::{ChannelKind, Message, Request};
use serde_json::{Value, json};

use super::i18n::{t, tn, tp};
use super::icons::icon;
use super::markup::{self, Block};
use super::parts::{self, Face, tip};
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
    Edge(SharedString),
    Day(SharedString),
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
    pub picture: Option<ImageSource>,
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
    pub face: Option<ImageSource>,
    /// The first of a group: with picture and name.
    pub head: bool,
    pub time: String,
    pub full: String,
    pub blocks: Vec<Block>,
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

/// Messages of one author closer than this are one group.
const GROUP_MS: i64 = 5 * 60 * 1000;
/// A message longer than this is folded until it is asked for.
const LONG_CHARS: usize = 1200;
const LONG_LINES: usize = 16;

impl Client {
    /// Opens a channel or conversation of the server looked at.
    pub(super) fn open_channel(
        &mut self,
        channel: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stash_draft(cx);
        self.select(channel, cx);
        self.load_draft(cx);
        self.menu = None;
        let composer = self.composer.read(cx).focus_handle(cx);
        window.focus(&composer);
        cx.notify();
    }

    pub(super) fn select(&mut self, channel: String, cx: &mut Context<Self>) {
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
                self.eph_off(cx);
            }
            self.rows = Rc::new(Vec::new());
            self.list.reset(0);
            self.replying = None;
            self.editing = None;
            self.mention = None;
            self.rows_for = Some((key, channel));
        }
        self.rebuild();
    }

    /// Writing ephemerally ends other than by its own switch: what was
    /// written goes with it, or it would be sent as a message to be kept.
    pub(super) fn eph_off(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.eph) {
            self.composer.update(cx, |input, cx| input.set_text("", cx));
        }
        self.eph_picks.clear();
    }

    /// The draft of the channel left is kept; the one of the channel come
    /// to is put back. What is written ephemerally is no draft.
    pub(super) fn stash_draft(&mut self, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).text();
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

    pub(super) fn load_draft(&mut self, cx: &mut Context<Self>) {
        let draft = self
            .active_server()
            .and_then(|s| s.selected.as_ref().and_then(|c| s.drafts.get(c)).cloned())
            .unwrap_or_default();
        self.composer
            .update(cx, |input, cx| input.set_text(&draft, cx));
    }

    pub(super) fn next_channel(&mut self, cx: &mut Context<Self>) {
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
            self.select(next.clone(), cx);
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

    /// Makes the rows of the channel on screen anew and tells the list
    /// exactly which of them changed, so that whoever reads further up
    /// stays where they are.
    pub(super) fn rebuild(&mut self) {
        let rows = self.make_rows();
        let (old, new) = (&self.rows, &rows);
        let same_front = old
            .iter()
            .zip(new.iter())
            .take_while(|(a, b)| a == b)
            .count();
        let same_back = old[same_front..]
            .iter()
            .rev()
            .zip(new[same_front..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let (gone, come) = (
            same_front..old.len() - same_back,
            new.len() - same_back - same_front,
        );
        if !gone.is_empty() || come > 0 {
            self.list.splice(gone, come);
        }
        self.rows = Rc::new(rows);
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
                t("chat.dm.notice").into()
            } else {
                tp(
                    "chat.start",
                    &[("name", &c.map(|c| cut(&c.name, 64)).unwrap_or_default())],
                )
                .into()
            }));
        }
        // Who the shown messages are from and mention, by name.
        let rank = |user: &str| state.members.get(user).map(|m| m.role);
        let mut wanted_faces: Vec<(String, Option<String>)> = Vec::new();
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
                built.push(Row::Day(time::day(m.at).into()));
                last = None;
            }
            let head = last.is_none_or(|(a, at, _)| a != m.author || m.at - at > GROUP_MS);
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
                let found = log
                    .messages
                    .iter()
                    .find(|o| o.id == re)
                    .cloned()
                    .map(Some)
                    .or_else(|| s.previews.get(re).cloned());
                let text = match found {
                    Some(Some(o)) => {
                        let body = markup::plain(&o.content, &|id| state.name_of(id));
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
            let content = cut(&m.content, markup::MAX_TEXT);
            let long = content.chars().count() > LONG_CHARS || content.lines().count() > LONG_LINES;
            let expanded = self.expanded.contains(&m.id);
            let shown = if long && !expanded {
                let mut short: String = content
                    .lines()
                    .take(LONG_LINES)
                    .collect::<Vec<_>>()
                    .join("\n");
                short = cut(&short, LONG_CHARS);
                short
            } else {
                content
            };
            let face_hash = state
                .members
                .get(&m.author)
                .and_then(|mm| mm.avatar.clone());
            if head {
                wanted_faces.push((m.author.clone(), face_hash));
            }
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
                face: None,
                head,
                time: time::clock(m.at),
                full: time::full(m.at),
                blocks: markup::parse(&shown),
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
                ping: !mine && (pings(m, &me) || dm && false),
                marked: marked.as_deref() == Some(m.id.as_str()),
                mine,
                can_edit: mine && can_edit && pend.is_none(),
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
                game: if pend.is_none() {
                    self.row_game(&key, m, m.verified)
                } else {
                    None
                },
                sig: 0,
            };
            built.push(Row::Msg(Rc::new(row)));
        }
        built.extend(ephs.map(|(_, e)| Row::Eph(Rc::new(e))));
        let _ = (can_write, wanted_faces.len());
        // Names of authors no longer members, pictures and quotes that
        // are not here yet: asked for, a few at a time.
        if !unknown.is_empty() {
            unknown.sort();
            unknown.dedup();
            unknown.truncate(50);
            if let Some(s) = self.server_mut(&key) {
                s.asked_names.extend(unknown.iter().cloned());
            }
            self.send(Cmd::Request {
                server: key.clone(),
                request: Request::MembersGet { ids: unknown },
            });
        }
        if !wanted_previews.is_empty() && self.server(&key).is_some_and(|s| s.has("reply")) {
            wanted_previews.sort();
            wanted_previews.dedup();
            wanted_previews.truncate(50);
            if let Some(s) = self.server_mut(&key) {
                s.asked_previews.extend(wanted_previews.iter().cloned());
            }
            self.send(Cmd::Request {
                server: key.clone(),
                request: Request::MessagesGet {
                    channel: channel.clone(),
                    ids: wanted_previews,
                },
            });
        }
        // Pictures: of authors, and of files.
        for row in &mut built {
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
    pub(super) fn submit(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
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
            self.editing = None;
            cx.notify();
            return true;
        }
        if self.eph {
            return self.submit_eph(&key, &channel, text, cx);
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
            self.jump_present(&key, &channel, cx);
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
        cx.notify();
        true
    }

    /// `@Name` that was picked from the list becomes `<@key>`, the longest
    /// names first.
    fn resolve_mentions(&self, text: &str) -> String {
        let Some(state) = self.active_server().and_then(|s| s.state.as_ref()) else {
            return text.to_owned();
        };
        let mut names: Vec<(&String, &String)> = state
            .members
            .values()
            .filter(|m| m.id != self.me && !m.name.is_empty())
            .map(|m| (&m.name, &m.id))
            .collect();
        names.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
        let mut out = text.to_owned();
        for (name, id) in names.into_iter().take(5000) {
            let label = format!("@{name}");
            if out.contains(&label) {
                out = out.replace(&label, &format!("<@{id}>"));
            }
        }
        out
    }

    /// The line changed: offers whom to mention.
    pub(super) fn composer_changed(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let input = self.composer.read(cx);
        let text = input.text();
        let cursor = input.cursor().min(text.len());
        let before = &text[..cursor];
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
        cx.notify();
    }

    /// Takes the mention chosen in the list. Says whether there was one.
    pub(super) fn mention_pick(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(mention) = self.mention.take() else {
            return false;
        };
        let Some((_, name)) = mention.candidates.get(mention.index).cloned() else {
            return false;
        };
        let text = self.composer.read(cx).text();
        let at = mention.at.min(text.len());
        let cursor = self.composer.read(cx).cursor().clamp(at, text.len());
        let new = format!("{}@{name} {}", &text[..at], &text[cursor..]);
        self.composer
            .update(cx, |input, cx| input.set_text(&new, cx));
        self.mention = None;
        cx.notify();
        true
    }

    /// Up in an empty line: edits the last message of one's own; or moves
    /// in the list of mentions.
    pub(super) fn edit_last(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(m) = &mut self.mention {
            m.index = (m.index + m.candidates.len() - 1) % m.candidates.len().max(1);
            cx.notify();
            return;
        }
        if !self.composer.read(cx).text().is_empty() || self.editing.is_some() {
            return;
        }
        let last = self.rows.iter().rev().find_map(|r| match r {
            Row::Msg(m) if m.can_edit => Some(m.id.clone()),
            _ => None,
        });
        if let Some(id) = last {
            self.start_editing(id, window, cx);
        }
    }

    /// Down in the line: the next one in the list of mentions.
    pub(super) fn mention_down(&mut self, cx: &mut Context<Self>) {
        if let Some(m) = &mut self.mention {
            m.index = (m.index + 1) % m.candidates.len().max(1);
            cx.notify();
        }
    }

    pub(super) fn start_editing(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        for mentioned in markup::mentions(&m.content) {
            text = text.replace(
                &format!("<@{mentioned}>"),
                &format!("@{}", state.name_of(&mentioned)),
            );
        }
        self.stash_draft(cx);
        self.editing = Some(id);
        self.replying = None;
        self.eph_off(cx);
        self.composer
            .update(cx, |input, cx| input.set_text(&text, cx));
        let focus = self.composer.read(cx).focus_handle(cx);
        window.focus(&focus);
        cx.notify();
    }

    pub(super) fn stop_editing(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.editing = None;
        self.load_draft(cx);
        cx.notify();
    }

    /// Jumps to a message: the log is read again around it.
    pub(super) fn jump(&mut self, key: &str, channel: &str, id: &str, cx: &mut Context<Self>) {
        let in_log = self
            .server(key)
            .and_then(|s| s.state.as_ref())
            .and_then(|st| st.log(channel))
            .is_some_and(|l| l.messages.iter().any(|m| m.id == id));
        if let Some(s) = self.server_mut(key) {
            s.marked = Some((
                id.to_owned(),
                Instant::now() + std::time::Duration::from_millis(2500),
            ));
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
        if let Some(at) = self
            .rows
            .iter()
            .position(|r| matches!(r, Row::Msg(m) if m.id == id))
        {
            self.list.scroll_to_reveal_item(at);
        }
        self.rows_for = None;
        self.select(channel.to_owned(), cx);
    }

    pub(super) fn jump_present(&mut self, key: &str, channel: &str, cx: &mut Context<Self>) {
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
        self.select(channel.to_owned(), cx);
    }

    /// Files chosen to go with the next message: sent at once, put into
    /// the message when it is.
    pub(super) fn attach(&mut self, paths: Vec<std::path::PathBuf>, cx: &mut Context<Self>) {
        let Some((key, channel)) = self.rows_for.clone() else {
            return;
        };
        if self.eph {
            self.attach_eph(&key, paths, cx);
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
        cx.notify();
    }

    /// Files put into a folder from the file browser: sent at once, and
    /// announced by a message of their own when all of them are there.
    pub(super) fn upload_into(
        &mut self,
        server: Key,
        channel: String,
        dir: String,
        paths: Vec<std::path::PathBuf>,
        cx: &mut Context<Self>,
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
        cx.notify();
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

    fn pick_files(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                let _ = this.update(cx, |this, cx| this.attach(paths, cx));
            }
        })
        .detach();
    }

    // ------------------------------------------------------- drawing

    pub(super) fn chat(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let th = theme(cx).clone();
        let Some((key, channel)) = self.rows_for.clone() else {
            return div().into_any_element();
        };
        let games = self.games_button(&key, cx);
        let Some(s) = self.server(&key) else {
            return div().into_any_element();
        };
        let Some(state) = &s.state else {
            return div().into_any_element();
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
        let rows = self.rows.clone();
        let this = cx.entity().downgrade();
        let header = div()
            .h(px(56.))
            .flex_none()
            .flex()
            .items_center()
            .gap(S2)
            .pl(S5)
            .pr(S4)
            // `h1`: "#general" (or "@name"), the sign quiet and close.
            .child(
                div()
                    .flex()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .whitespace_nowrap()
                    .child(
                        div()
                            .mr(S1)
                            .text_color(th.text_3)
                            .child(if dm_peer.is_some() { "@" } else { "#" }),
                    )
                    .child(SharedString::from(name.trim_start_matches('@').to_owned())),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .ml(S3)
                    .text_size(FS_S)
                    .text_color(th.text_3)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(SharedString::from(topic)),
            )
            .child(games)
            .child(
                parts::icon_btn("members-toggle", "users", false, cx)
                    .tooltip(tip(t("chat.members.toggle")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.prefs.members_open = !this.prefs.members_open;
                        this.save_prefs();
                        cx.notify();
                    })),
            );
        let messages = list(self.list.clone(), move |ix, window, cx| {
            match rows.get(ix) {
                Some(Row::Older { before }) => {
                    // Asked for when it comes into view.
                    let (this, before) = (this.clone(), *before);
                    cx.defer(move |cx| {
                        let _ = this.update(cx, |this, _| this.load_older(before));
                    });
                    div()
                        .w_full()
                        .py(S4)
                        .flex()
                        .justify_center()
                        .text_size(FS_S)
                        .text_color(theme(cx).text_3)
                        .child(t("chat.loading"))
                        .into_any_element()
                }
                Some(Row::Edge(text)) => div()
                    .w_full()
                    .px(S5)
                    .pt(S5)
                    .pb(S4)
                    .flex()
                    .justify_center()
                    .text_size(FS_S)
                    .text_color(theme(cx).text_3)
                    .child(text.clone())
                    .into_any_element(),
                Some(Row::Day(text)) => div()
                    .w_full()
                    .px(S5)
                    .pt(S5)
                    .pb(S2)
                    .flex()
                    .justify_center()
                    .text_size(FS_S)
                    .text_color(theme(cx).text_3)
                    .child(text.clone())
                    .into_any_element(),
                Some(Row::Msg(m)) => message(m.clone(), this.clone(), window, cx),
                Some(Row::Eph(e)) => eph_message(e.clone(), this.clone(), window, cx),
                Some(Row::Newer { after }) => {
                    let (this, after) = (this.clone(), *after);
                    cx.defer(move |cx| {
                        let _ = this.update(cx, |this, _| this.load_newer(after));
                    });
                    div()
                        .w_full()
                        .py(S4)
                        .flex()
                        .justify_center()
                        .text_size(FS_S)
                        .text_color(theme(cx).text_3)
                        .child(t("chat.loading"))
                        .into_any_element()
                }
                None => div().into_any_element(),
            }
        })
        .flex_1()
        .w_full();
        // Watched screens and a game stand under the header, above the
        // messages, as on the web (`ScreenStage`).
        let stage = self.stage_view(cx);
        let game = self.game_panel(window, cx);
        let footer = self.footer(
            &key, &channel, &label, can_send, can_attach, timed_out, window, cx,
        );
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .on_drop(
                cx.listener(move |this, paths: &gpui::ExternalPaths, _, cx| {
                    if can_attach {
                        this.attach(paths.paths().to_vec(), cx);
                    }
                }),
            )
            .child(header)
            .children(stage)
            .children(game)
            .child(messages)
            .child(footer)
            .into_any_element()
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
        &mut self,
        key: &str,
        channel: &str,
        label: &str,
        can_send: bool,
        can_attach: bool,
        timed_out: Option<i64>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let th = theme(cx).clone();
        let mut footer = div()
            .flex_none()
            .relative()
            .px(S5)
            .pt(S2)
            .pb(S5)
            .flex()
            .flex_col();
        // Where the line to write in is not drawn, it does not keep the
        // keys: the window takes them, so that its own keys still work.
        if (timed_out.is_some() || !can_send)
            && self.composer.read(cx).focus_handle(cx).is_focused(_window)
        {
            _window.focus(&self.focus);
        }
        if let Some(until) = timed_out {
            return footer.child(parts::hint(
                tp("chat.timedOut", &[("until", &time::full(until))]),
                cx,
            ));
        }
        if !can_send {
            return footer.child(parts::hint(t("chat.readOnly"), cx));
        }
        // "Message #general", as the web client says it.
        let placeholder = tp("chat.composer.placeholder", &[("label", label)]);
        self.composer
            .update(cx, |c, cx| c.set_placeholder(placeholder.trim(), cx));
        // What one looks at is old: the way back.
        if self.server(key).is_some_and(|s| s.newer_missing(channel)) {
            let (k, c) = (key.to_owned(), channel.to_owned());
            footer = footer.child(
                div()
                    .id("present")
                    .w_full()
                    .pb(S2)
                    .flex()
                    .justify_center()
                    .gap(S1)
                    .text_size(FS_S)
                    .text_color(th.text_3)
                    .cursor_pointer()
                    .children(super::i18n::parts(&t("chat.jumpPresent")).into_iter().map(
                        |(tag, text)| {
                            let d = div().child(SharedString::from(text));
                            if tag.is_some() {
                                d.underline().text_color(th.text_2)
                            } else {
                                d
                            }
                        },
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.jump_present(&k, &c, cx);
                        cx.notify();
                    })),
            );
        }
        if let Some((text, _)) = &self.notice {
            footer = footer.child(
                div()
                    .px(S3)
                    .pb(S2)
                    .text_size(FS_S)
                    .text_color(th.danger)
                    .child(text.clone()),
            );
        }
        // Ephemeral, replying or editing: a line that says so, with a way out.
        let mode: Option<AnyElement> = if self.eph {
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
                        div()
                            .id("eph-ttl")
                            .flex_none()
                            .flex()
                            .gap(S1)
                            .cursor_pointer()
                            .child(t("chat.eph.ttl"))
                            .child(div().underline().text_color(th.text).child(shown))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let at = EPH_TTLS
                                    .iter()
                                    .position(|(s, _)| *s == this.eph_ttl)
                                    .unwrap_or(0);
                                this.eph_ttl = EPH_TTLS[(at + 1) % EPH_TTLS.len()].0;
                                cx.notify();
                            })),
                    ),
                    cx,
                )
                .child(
                    parts::icon_btn("stop-eph", "x", false, cx)
                        .size(px(24.))
                        .tooltip(tip(t("common.cancel")))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.eph = false;
                            this.eph_picks.clear();
                            cx.notify();
                        })),
                )
                .into_any_element(),
            )
        } else if self.editing.is_some() {
            Some(
                mode_bar(t("chat.editing"), None::<gpui::Div>, cx)
                    .child(
                        parts::icon_btn("stop-edit", "x", false, cx)
                            .size(px(24.))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.stop_editing(window, cx)),
                            ),
                    )
                    .into_any_element(),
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
                        parts::check("reply-notify", t("chat.notify"), notify, cx).on_click(
                            cx.listener(|this, _, _, cx| {
                                if let Some((_, n)) = &mut this.replying {
                                    *n = !*n;
                                }
                                cx.notify();
                            }),
                        )
                    }),
                    cx,
                )
                .child(
                    parts::icon_btn("stop-reply", "x", false, cx)
                        .size(px(24.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.replying = None;
                            cx.notify();
                        })),
                )
                .into_any_element(),
            )
        } else {
            None
        };
        footer = footer.children(mode);
        // Files picked for an ephemeral message: read when it is sent.
        if self.eph && !self.eph_picks.is_empty() {
            let mut chips = div().flex().flex_col().gap(S1).px(S4).pb(S2);
            for (i, (pick, size)) in self.eph_picks.iter().enumerate() {
                let name = pick.name.clone();
                chips = chips.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(S2)
                        .text_size(FS_S)
                        .child(icon("file", px(14.), th.text_3))
                        .child(
                            div()
                                .max_w(px(220.))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(SharedString::from(cut(&name, 80))),
                        )
                        .child(div().text_color(th.text_3).child(size_text(*size)))
                        .child(
                            parts::check(
                                SharedString::from(format!("eph-sp-{i}")),
                                t("chat.spoiler"),
                                pick.spoiler,
                                cx,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some((p, _)) = this.eph_picks.get_mut(i) {
                                        p.spoiler = !p.spoiler;
                                    }
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            parts::icon_btn(
                                SharedString::from(format!("eph-rm-{i}")),
                                "x",
                                false,
                                cx,
                            )
                            .size(px(22.))
                            .tooltip(tip(tp("chat.file.remove", &[("name", &name)])))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if i < this.eph_picks.len() {
                                        this.eph_picks.remove(i);
                                    }
                                    cx.notify();
                                },
                            )),
                        ),
                );
            }
            footer = footer.child(chips);
        }
        // Files on their way.
        let here: Vec<(u64, String, Progress, bool)> = self
            .attachments
            .iter()
            .filter(|a| a.server == key && a.channel == channel && a.dir.is_none())
            .map(|a| (a.local, a.name.clone(), a.progress.clone(), a.spoiler))
            .collect();
        if !here.is_empty() {
            let mut chips = div().flex().flex_col().gap(S1).px(S4).pb(S2);
            for (local, name, progress, spoiler) in here {
                let state = match &progress {
                    Progress::Sending { sent, total } if *total > 0 => {
                        format!("{} %", sent.saturating_mul(100) / total)
                    }
                    Progress::Sending { .. } => "…".into(),
                    Progress::Done(_) => "✓".into(),
                    Progress::Failed(why) => cut(why, 80),
                };
                let failed = matches!(progress, Progress::Failed(_));
                chips = chips.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(S2)
                        .text_size(FS_S)
                        .child(icon("file", px(14.), th.text_3))
                        .child(
                            div()
                                .max_w(px(220.))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(SharedString::from(cut(&name, 80))),
                        )
                        .child(
                            div()
                                .text_color(if failed { th.danger } else { th.text_3 })
                                .child(SharedString::from(state)),
                        )
                        .child(
                            parts::check(
                                SharedString::from(format!("sp-{local}")),
                                t("chat.spoiler"),
                                spoiler,
                                cx,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some(a) =
                                        this.attachments.iter_mut().find(|a| a.local == local)
                                    {
                                        a.spoiler = !a.spoiler;
                                    }
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            parts::icon_btn(
                                SharedString::from(format!("rm-{local}")),
                                "x",
                                false,
                                cx,
                            )
                            .size(px(22.))
                            .tooltip(tip(tp("chat.file.remove", &[("name", &name)])))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.attachments.retain(|a| a.local != local);
                                    this.send(Cmd::CancelUpload(local));
                                    cx.notify();
                                },
                            )),
                        ),
                );
            }
            footer = footer.child(chips);
        }
        // Whom to mention.
        if let Some(mention) = &self.mention {
            let mut pop = parts::popover(cx)
                .absolute()
                .left(S5)
                .right(S5)
                .bottom(px(80.));
            for (i, (_, name)) in mention.candidates.iter().enumerate() {
                let chosen = i == mention.index;
                pop = pop.child(
                    parts::menu_item(
                        SharedString::from(format!("mention-{i}")),
                        None,
                        format!("@{name}"),
                        false,
                        cx,
                    )
                    .when(chosen, |d| d.bg(th.fill_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(m) = &mut this.mention {
                            m.index = i;
                        }
                        this.mention_pick(cx);
                    })),
                );
            }
            footer = footer.child(pop);
        }
        let focused = self.composer.read(cx).focus_handle(cx).is_focused(_window);
        let text_empty = self.composer.read(cx).text().is_empty();
        let has_files = if self.eph {
            !self.eph_picks.is_empty()
        } else {
            self.attachments
                .iter()
                .any(|a| a.server == key && a.channel == channel && a.dir.is_none())
        };
        let can_eph = self.editing.is_none() && self.server(key).is_some_and(|s| s.has("eph"));
        let eph_on = self.eph;
        let field = self.composer.clone();
        let _ = label;
        footer.child(
            div()
                .flex()
                .items_end()
                .gap(S2)
                .pl(S4)
                .pr(S2)
                .py(S2)
                .min_h(px(48.))
                .rounded(RADIUS)
                .bg(th.fill)
                .border_2()
                .border_color(if focused {
                    th.accent_soft
                } else {
                    parts::transparent()
                })
                .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                    let handle = field.read(cx).focus_handle(cx);
                    window.focus(&handle);
                })
                .when(can_attach, |d| {
                    d.child(
                        parts::icon_btn("attach", "clip", false, cx)
                            .tooltip(tip(t("chat.attach")))
                            .on_click(cx.listener(|this, _, _, cx| this.pick_files(cx))),
                    )
                })
                .when(can_eph, |d| {
                    d.child(
                        parts::icon_btn_c(
                            "eph-toggle",
                            "timer",
                            if eph_on { th.accent } else { th.text_3 },
                            cx,
                        )
                        .tooltip(tip(t("chat.eph.toggle")))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.eph = !this.eph;
                            this.eph_picks.clear();
                            this.replying = None;
                            cx.notify();
                        })),
                    )
                })
                .child(div().flex_1().min_w_0().child(self.composer.clone()))
                .when(!text_empty || has_files, |d| {
                    d.child(
                        parts::icon_btn_c("send", "send", th.accent, cx)
                            .tooltip(tip(t("chat.send")))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let text = this.composer.read(cx).text();
                                if this.submit(&text, cx) {
                                    this.composer.update(cx, |input, cx| input.clear(cx));
                                }
                            })),
                    )
                }),
        )
    }
}

impl MsgRow {
    fn clone_of(m: &MsgRow) -> MsgRow {
        MsgRow {
            id: m.id.clone(),
            author: m.author.clone(),
            name: m.name.clone(),
            face: m.face.clone(),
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

fn size_text(n: u64) -> String {
    size(n)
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
            head: true,
            time: String::new(),
            full: String::new(),
            blocks: markup::parse(&content),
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
            long: false,
            expanded: false,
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
                let total: u64 = e.files.iter().map(|f| f.size).sum();
                let sent: u64 = e.files.iter().map(|f| f.got).sum();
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
    fn attach_eph(&mut self, key: &Key, paths: Vec<std::path::PathBuf>, cx: &mut Context<Self>) {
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
                self.say_notice(tp("chat.eph.tooLarge", &[("size", &size_text(most))]));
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
        cx.notify();
    }

    /// Enter while writing an ephemeral message: it goes, and stands here
    /// as ours until its time is up.
    fn submit_eph(&mut self, key: &Key, channel: &str, text: &str, cx: &mut Context<Self>) -> bool {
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
        cx.notify();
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
    fn save_eph(&mut self, name: String, data: std::sync::Arc<Vec<u8>>, cx: &mut Context<Self>) {
        let dir = std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .map(|h| h.join("Downloads"))
            .filter(|d| d.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        let suggested = crate::fetch::safe_name(&name);
        let picked = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(to))) = picked.await {
                let _ = this.update(cx, |this, _| this.send(Cmd::SaveBytes { name, data, to }));
            }
        })
        .detach();
    }
}

fn eph_message(
    e: Rc<EphRow>,
    this: WeakEntity<Client>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let th = theme(cx).clone();
    let id = e.m.id.clone();
    let gutter = div()
        .w(px(36.))
        .flex_none()
        .flex()
        .justify_center()
        .pt(px(2.))
        .child(parts::avatar(
            Face {
                user: &e.m.author,
                name: &e.m.name,
                picture: e.m.face.clone(),
                size: px(36.),
                online: true,
                speaking: false,
            },
            cx,
        ));
    let mut head = div()
        .flex()
        .items_center()
        .gap(S2)
        .min_h(px(28.))
        .child(
            div()
                .font_weight(gpui::FontWeight::MEDIUM)
                .child(SharedString::from(e.m.name.clone())),
        )
        .child(
            div()
                .id(SharedString::from(format!("eph-tag-{id}")))
                .flex()
                .items_center()
                .gap(S1)
                .text_size(FS_S)
                .text_color(th.text_3)
                .tooltip(tip(t("chat.eph.explain")))
                .child(icon("timer", px(14.), th.text_3))
                .child(t("chat.eph.label"))
                .child(SharedString::from(e.left.clone())),
        )
        .child(div().flex_1());
    if e.sending {
        let (this, id) = (this.clone(), id.clone());
        head = head.child(
            div()
                .id(SharedString::from(format!("eph-stop-{id}")))
                .text_size(FS_S)
                .text_color(th.text_2)
                .underline()
                .cursor_pointer()
                .child(t("chat.eph.stop"))
                .on_click(move |_, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.stop_eph(&id);
                        cx.notify();
                    });
                }),
        );
    }
    {
        let (this, id) = (this.clone(), id.clone());
        head = head.child(
            parts::icon_btn(SharedString::from(format!("eph-x-{id}")), "x", false, cx)
                .size(px(24.))
                .tooltip(tip(t("chat.eph.dismiss")))
                .on_click(move |_, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.dismiss_eph(&id);
                        cx.notify();
                    });
                }),
        );
    }
    let mut body = div().flex_1().min_w_0().flex().flex_col().child(head);
    if !e.m.blocks.is_empty() {
        body = body.child(super::rich::blocks(&e.m, this.clone(), window, cx));
    }
    if !e.files.is_empty() {
        let mut files = div().flex().flex_wrap().gap(S2).pt(S1);
        for (i, f) in e.files.iter().enumerate() {
            let state = match (&f.error, &f.data) {
                (Some(why), _) => cut(why, 80),
                (None, Some(_)) => size(f.size),
                (None, None) if e.m.mine && !e.sending => size(f.size),
                (None, None) => format!("{} %", f.got.saturating_mul(100) / f.size.max(1)),
            };
            let mut tile = div()
                .id(SharedString::from(format!("eph-file-{id}-{i}")))
                .flex()
                .items_center()
                .gap(S2)
                .px(S3)
                .py(S2)
                .max_w(px(360.))
                .rounded(RADIUS_S)
                .bg(th.surface)
                .text_size(FS_S)
                .child(icon("file", px(20.), th.text_3))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(SharedString::from(f.name.clone())),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(if f.error.is_some() {
                            th.danger
                        } else {
                            th.text_3
                        })
                        .child(SharedString::from(state)),
                );
            if f.covered {
                let (this, id) = (this.clone(), id.clone());
                tile = tile.child(
                    div()
                        .id(SharedString::from(format!("eph-sp-{id}-{i}")))
                        .text_color(th.text_2)
                        .underline()
                        .cursor_pointer()
                        .child(t("chat.spoiler.reveal"))
                        .on_click(move |_, _, cx| {
                            let _ = this.update(cx, |this, cx| {
                                this.revealed.insert(format!("{id}:eph{i}"));
                                this.rebuild();
                                cx.notify();
                            });
                        }),
                );
            } else if let Some(data) = &f.data {
                let (this, name, data) = (this.clone(), f.name.clone(), data.clone());
                tile = tile.child(
                    parts::icon_btn(
                        SharedString::from(format!("eph-save-{id}-{i}")),
                        "download",
                        false,
                        cx,
                    )
                    .tooltip(tip(tp("chat.file.download", &[("name", &f.name)])))
                    .on_click(move |_, _, cx| {
                        let (name, data) = (name.clone(), data.clone());
                        let _ = this.update(cx, |this, cx| this.save_eph(name, data, cx));
                    }),
                );
            }
            files = files.child(tile);
        }
        body = body.child(files);
    }
    if let Some(why) = &e.failed {
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap(S2)
                .text_size(FS_S)
                .text_color(th.danger)
                .child(icon("warning", px(14.), th.danger))
                .child(SharedString::from(why.clone())),
        );
    } else if let Some(status) = &e.status {
        body = body.child(
            div()
                .text_size(FS_S)
                .text_color(th.text_3)
                .child(SharedString::from(status.clone())),
        );
    }
    div()
        .w_full()
        .pt(S4)
        .child(
            div()
                .id(SharedString::from(format!("eph-{id}")))
                .w_full()
                .flex()
                .gap(S4)
                .px(S5)
                .py(S1)
                .bg(th.surface_side)
                .border_l_2()
                .border_color(th.text_3)
                .child(gutter)
                .child(body),
        )
        .into_any_element()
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
            name: cut(&f.n, 120),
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

fn mode_bar(text: String, extra: Option<impl IntoElement>, cx: &App) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(S2)
        .w_full()
        .px(S3)
        .pb(S2)
        .text_size(FS_S)
        .text_color(theme(cx).text_2)
        .child(div().flex_1().child(SharedString::from(text)))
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

/// One message, drawn.
fn message(
    m: Rc<MsgRow>,
    this: WeakEntity<Client>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let th = theme(cx).clone();
    let group = SharedString::from(format!("msg-{}", m.id));
    let surface_side = th.surface_side;
    let mut row = div()
        .id(SharedString::from(format!("row-{}", m.id)))
        .group(group.clone())
        .relative()
        .w_full()
        .flex()
        .gap(S4)
        .px(S5)
        .py(px(2.))
        .hover(move |s| s.bg(surface_side))
        .when(m.ping, |d| {
            d.bg(th.accent_soft)
                .border_l(px(3.))
                .pl(S5 - px(3.))
                .border_color(th.accent)
        })
        .when(m.marked, |d| d.bg(th.accent_soft));
    // The gutter: the picture, or the time when pointed at.
    let gutter = div()
        .w(px(36.))
        .flex_none()
        .flex()
        .justify_center()
        .pt(px(2.));
    let gutter = if m.head {
        gutter.child(parts::avatar(
            Face {
                user: &m.author,
                name: &m.name,
                picture: m.face.clone(),
                size: px(36.),
                online: true,
                speaking: false,
            },
            cx,
        ))
    } else {
        gutter.child(
            div()
                .text_size(px(11.))
                .text_color(th.text_3)
                .invisible()
                .group_hover(group.clone(), |s| s.visible())
                .child(SharedString::from(m.time.clone())),
        )
    };
    let mut body = div().flex_1().min_w_0().flex().flex_col();
    if let Some(q) = &m.quote {
        let (this, id) = (this.clone(), q.id.clone());
        body = body.child(
            div()
                .id(SharedString::from(format!("quote-{}", m.id)))
                .flex()
                .items_center()
                .gap(S1)
                .text_size(FS_S)
                .text_color(th.text_3)
                .cursor_pointer()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(icon("reply", px(14.), th.text_3))
                .child(SharedString::from(q.text.clone()))
                .on_click(move |_, _, cx| {
                    let id = id.clone();
                    let _ = this.update(cx, |this, cx| {
                        if let Some((key, channel)) = this.rows_for.clone() {
                            this.jump(&key, &channel, &id, cx);
                        }
                        cx.notify();
                    });
                }),
        );
    }
    if m.head {
        body = body.child(
            div()
                .flex()
                .items_baseline()
                .gap(S2)
                .child(
                    div()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(SharedString::from(m.name.clone())),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("time-{}", m.id)))
                        .text_size(FS_S)
                        .text_color(th.text_3)
                        .tooltip(tip(m.full.clone()))
                        .child(SharedString::from(m.time.clone())),
                ),
        );
    }
    if m.blocked {
        let (this, id) = (this.clone(), m.id.clone());
        body = body.child(
            div()
                .id(SharedString::from(format!("blocked-{}", m.id)))
                .text_size(FS_S)
                .text_color(th.text_3)
                .cursor_pointer()
                .child(t("chat.blocked"))
                .on_click(move |_, _, cx| {
                    let id = id.clone();
                    let _ = this.update(cx, |this, cx| {
                        this.revealed.insert(format!("{id}:blocked"));
                        this.rebuild();
                        cx.notify();
                    });
                }),
        );
    } else {
        body = body.child(
            div()
                .when(m.pending, |d| d.opacity(0.55))
                .child(super::rich::blocks(&m, this.clone(), window, cx)),
        );
        if m.long {
            let (this, id) = (this.clone(), m.id.clone());
            body = body.child(
                div()
                    .id(SharedString::from(format!("more-{}", m.id)))
                    .text_size(FS_S)
                    .text_color(th.accent)
                    .cursor_pointer()
                    .child(if m.expanded {
                        t("chat.showLess")
                    } else {
                        t("chat.showMore")
                    })
                    .on_click(move |_, _, cx| {
                        let id = id.clone();
                        let _ = this.update(cx, |this, cx| {
                            if !this.expanded.remove(&id) {
                                this.expanded.insert(id);
                            }
                            this.rebuild();
                            cx.notify();
                        });
                    }),
            );
        }
        if !m.files.is_empty() {
            body = body.child(super::rich::files(&m, this.clone(), cx));
        }
        if let Some(game) = &m.game {
            body = body.child(super::game::invitation(&m.id, game, this.clone(), cx));
        }
    }
    if let Some(edited) = &m.edited {
        body = body.child(
            div()
                .id(SharedString::from(format!("edited-{}", m.id)))
                .text_size(FS_S)
                .text_color(th.text_3)
                .tooltip(tip(edited.clone()))
                .child(t("chat.edited")),
        );
    }
    // Reactions, at the foot of the message.
    if !m.reactions.is_empty() {
        let mut chips = div().flex().flex_wrap().gap(S1).pt(S1);
        for (emoji, n, mine) in &m.reactions {
            let (this, id, e, mine) = (this.clone(), m.id.clone(), emoji.clone(), *mine);
            let can = m.can_react;
            chips = chips.child(
                parts::chip(SharedString::from(format!("r-{}-{emoji}", m.id)), mine, cx)
                    .tooltip(tip(super::i18n::tn(
                        "chat.reactionCount",
                        i64::from(*n),
                        &[("emoji", emoji)],
                    )))
                    .child(SharedString::from(emoji.clone()))
                    .child(
                        div()
                            .text_size(FS_S)
                            .text_color(if mine { th.text } else { th.text_2 })
                            .child(SharedString::from(n.to_string())),
                    )
                    .on_click(move |_, _, cx| {
                        if !can {
                            return;
                        }
                        let (id, e) = (id.clone(), e.clone());
                        let _ = this.update(cx, |this, _| this.react(&id, &e, !mine));
                    }),
            );
        }
        if m.can_react {
            let (this, id) = (this.clone(), m.id.clone());
            chips = chips.child(
                parts::chip(SharedString::from(format!("radd-{}", m.id)), false, cx)
                    .text_color(th.text_3)
                    .tooltip(tip(t("chat.reactionAdd")))
                    .child(icon("smile", px(14.), th.text_3))
                    .on_click(move |_, _, cx| {
                        let id = id.clone();
                        let _ = this.update(cx, |this, cx| this.pick_reaction(id, cx));
                    }),
            );
        }
        body = body.child(chips);
    }
    // A message whose signature failed, or that was not sent, says so last.
    if !m.verified {
        body = body.child(
            div()
                .id(SharedString::from(format!("unsigned-{}", m.id)))
                .flex()
                .items_center()
                .gap(S2)
                .text_size(FS_S)
                .text_color(th.danger)
                .tooltip(tip(t("chat.signature.badTitle")))
                .child(icon("warning", px(14.), th.danger))
                .child(t("chat.signature.bad")),
        );
    }
    if let Some(why) = &m.failed {
        let (again, discard) = ((this.clone(), m.id.clone()), (this.clone(), m.id.clone()));
        body = body.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(S2)
                .text_size(FS_S)
                .text_color(th.danger)
                .child(icon("warning", px(14.), th.danger))
                .child(SharedString::from(why.clone()))
                .child(
                    div()
                        .id(SharedString::from(format!("again-{}", m.id)))
                        .underline()
                        .cursor_pointer()
                        .child(t("chat.sendAgain"))
                        .on_click(move |_, _, cx| {
                            let (this, id) = (again.0.clone(), again.1.clone());
                            let _ = this.update(cx, |this, cx| this.send_again(&id, cx));
                        }),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("discard-{}", m.id)))
                        .underline()
                        .cursor_pointer()
                        .child(t("chat.discard"))
                        .on_click(move |_, _, cx| {
                            let (this, id) = (discard.0.clone(), discard.1.clone());
                            let _ = this.update(cx, |this, cx| {
                                if let Some((key, _)) = this.rows_for.clone()
                                    && let Some(s) = this.server_mut(&key)
                                {
                                    s.pending.retain(|p| p.id != id);
                                }
                                this.rebuild();
                                cx.notify();
                            });
                        }),
                ),
        );
    }
    // The toolbar rides the top edge of the row, at the end of the line,
    // when it is pointed at (L5, L6).
    let mut tools = parts::toolbar(cx)
        .absolute()
        .top(px(-16.))
        .right(S5)
        .invisible()
        .group_hover(group, |s| s.visible());
    let mut any = false;
    if m.can_react {
        any = true;
        let (this, id) = (this.clone(), m.id.clone());
        tools = tools.child(
            parts::icon_btn(
                SharedString::from(format!("t-react-{}", m.id)),
                "smile",
                false,
                cx,
            )
            .tooltip(tip(t("chat.reactionAdd")))
            .on_click(move |_, _, cx| {
                let id = id.clone();
                let _ = this.update(cx, |this, cx| this.pick_reaction(id, cx));
            }),
        );
    }
    if m.can_reply {
        any = true;
        let (this, id) = (this.clone(), m.id.clone());
        tools = tools.child(
            parts::icon_btn(
                SharedString::from(format!("t-reply-{}", m.id)),
                "reply",
                false,
                cx,
            )
            .tooltip(tip(t("chat.reply")))
            .on_click(move |_, window, cx| {
                let id = id.clone();
                let _ = this.update(cx, |this, cx| {
                    this.editing = None;
                    this.replying = Some((id, true));
                    this.eph_off(cx);
                    let focus = this.composer.read(cx).focus_handle(cx);
                    window.focus(&focus);
                    cx.notify();
                });
            }),
        );
    }
    if m.can_edit {
        any = true;
        let (this, id) = (this.clone(), m.id.clone());
        tools = tools.child(
            parts::icon_btn(
                SharedString::from(format!("t-edit-{}", m.id)),
                "pencil",
                false,
                cx,
            )
            .tooltip(tip(t("chat.editMessage")))
            .on_click(move |_, window, cx| {
                let id = id.clone();
                let _ = this.update(cx, |this, cx| this.start_editing(id, window, cx));
            }),
        );
    }
    if m.can_delete {
        any = true;
        let (this, id, mine) = (this.clone(), m.id.clone(), m.mine);
        tools = tools.child(
            parts::icon_btn(
                SharedString::from(format!("t-del-{}", m.id)),
                "trash",
                false,
                cx,
            )
            .tooltip(tip(t("chat.deleteMessage")))
            .on_click(move |_, _, cx| {
                let id = id.clone();
                let _ = this.update(cx, |this, cx| {
                    let Some((key, channel)) = this.rows_for.clone() else {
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
                            id,
                        },
                    };
                    this.open(super::Dialog::Confirm(confirm), cx);
                });
            }),
        );
    }
    row = row.child(gutter).child(body);
    if any {
        row = row.child(tools);
    }
    // `.msg.head`: 16 pixels above the first message of an author. A list's
    // row keeps no margin of its own, so it is space in a row around it.
    div()
        .w_full()
        .when(m.head, |d| d.pt(S4))
        .child(row)
        .into_any_element()
}

impl Client {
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

    fn pick_reaction(&mut self, id: String, cx: &mut Context<Self>) {
        let Some((key, channel)) = self.rows_for.clone() else {
            return;
        };
        let picker = super::emoji::Picker::new(key, channel, id, cx);
        self.open(super::Dialog::Emoji(picker), cx);
    }

    fn send_again(&mut self, id: &str, cx: &mut Context<Self>) {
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
        cx.notify();
    }
}
