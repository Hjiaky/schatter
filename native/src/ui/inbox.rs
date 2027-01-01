//! The bell in the channel's header and the notifications of every server
//! behind it (`Inbox.svelte`); and the direct messages of every server,
//! with those put away, as their own view beside the servers
//! (`ServerRail.svelte`, `Sidebar.svelte`, `NewDm.svelte`).

use rune::{Cursor, Cx, El, ScrollSpec, Tx, col, el, row, text};
use schatter_core::State;
use schatter_core::wire::{Message, Request};
use serde_json::Value;

use super::i18n::{t, tn, tp};
use super::icons::icon;
use super::parts::{self, Face, Kind, Named, Reach};
use super::theme::*;
use super::{Client, Dialog, Key, Menu, MenuKind, cut, time};
use crate::inbox::{self as list, Entry};
use crate::net::{Cmd, ConnStatus};

/// A few words of a message, for a list: what it says, or the files it
/// carries (`ServerConn.wordsOf`).
pub fn words_of(state: &State, m: &Message) -> String {
    let words = if m.seal == schatter_core::Seal::Shut {
        super::encrypted::shut_text(m.shut)
    } else if m.content.is_empty() {
        files_of(m.meta.as_deref())
    } else {
        super::markup::plain(&m.content, &|id| state.name_of(id))
    };
    list::snippet(&words, list::SNIPPET)
}

/// `📎 name` or `📎 3 files`, from what a message's meta names.
fn files_of(meta: Option<&str>) -> String {
    let Some(files) = meta
        .and_then(|m| serde_json::from_str::<Value>(m).ok())
        .and_then(|v| v.get("files").and_then(Value::as_array).cloned())
    else {
        return String::new();
    };
    match files.len() {
        0 => String::new(),
        1 => {
            let name = files[0].get("n").and_then(Value::as_str).unwrap_or("");
            format!("📎 {}", cut(&crate::fetch::safe_name(name), 60))
        }
        n => format!(
            "📎 {}",
            tn("files.count", i64::try_from(n).unwrap_or(i64::MAX), &[])
        ),
    }
}

/// One conversation in the list.
struct DmRow {
    channel: String,
    peer: String,
    name: String,
    bot: bool,
    mentions: u32,
    unread: bool,
}

impl Client {
    /// Whether `channel` is shown in the view that is open: a
    /// conversation in the direct messages, a channel in its server's.
    pub(super) fn in_view(&self, key: &str, channel: &str) -> bool {
        self.dm_view
            == self
                .server(key)
                .is_some_and(|s| s.dm_peer(channel).is_some())
    }

    /// A server from the rail: its channels, and a channel of its own
    /// rather than a conversation.
    pub(super) fn open_server(&mut self, key: Key, tx: &mut Tx) {
        self.dm_view = false;
        self.menu = None;
        self.go_to(key.clone(), tx);
        let Some(s) = self.server(&key) else { return };
        let Some(state) = &s.state else { return };
        let Some(selected) = s.selected.clone() else {
            return;
        };
        if s.dm_peer(&selected).is_none() {
            // The channel kept open behind the direct messages is shown
            // again, and read.
            self.rebuild();
            return;
        }
        let back = s
            .last_text
            .clone()
            // An encrypted one that is gone meanwhile is said to be gone, and
            // no other opened in its place.
            .filter(|c| state.channel(c).is_some() || schatter_proto::is_enc_channel(c))
            .or_else(|| {
                state
                    .channels_of(schatter_core::wire::ChannelKind::Text)
                    .next()
                    .map(|c| c.id.clone())
            });
        match back {
            Some(channel) => self.open_channel(channel, tx),
            None => {
                self.stash_draft(tx);
                if let Some(s) = self.server_mut(&key) {
                    s.selected = None;
                }
                self.rows_for = None;
                self.rows = std::rc::Rc::new(Vec::new());
            }
        }
    }

    /// Every server's direct messages, with the conversation last open
    /// there if nothing new came into it since. None is opened otherwise:
    /// that would mark it read before one chose to look.
    pub(super) fn open_dms(&mut self, tx: &mut Tx) {
        self.menu = None;
        let open_now = self
            .active_server()
            .and_then(|s| s.selected.as_ref().map(|c| s.dm_peer(c).is_some()))
            .unwrap_or(false);
        if !open_now && let Some((key, channel)) = self.last_dm.clone() {
            let fresh = self.server(&key).is_some_and(|s| {
                s.state.as_ref().is_some_and(|st| {
                    st.dms
                        .iter()
                        .any(|d| d.channel == channel && !s.dm_unread(d))
                })
            });
            if fresh {
                self.go_to(key, tx);
                self.open_channel(channel, tx);
            }
        }
        self.dm_view = true;
        self.trace(|| "dms".to_owned());
        self.rebuild();
    }

    /// Opens a conversation from the list: its server, then it.
    fn open_dm_row(&mut self, key: Key, channel: String, tx: &mut Tx) {
        self.go_to(key, tx);
        self.open_channel(channel, tx);
    }

    /// Puts a conversation away, or takes it out again. The server answers
    /// with `dm`, to this device and the person's others. It is put away
    /// up to the newest message here: one on its way is newer, and brings
    /// it straight back.
    fn set_archived(&mut self, key: &str, channel: &str, on: bool) {
        let seq = self
            .server(key)
            .and_then(|s| s.state.as_ref())
            .and_then(|st| st.dms.iter().find(|d| d.channel == channel))
            .map(|d| d.last_seq);
        self.send(Cmd::Request {
            server: key.to_owned(),
            request: Request::DmArchive {
                channel: channel.to_owned(),
                on,
                seq: seq.filter(|_| on),
            },
        });
    }

    // ------------------------------------------------------- the list

    /// The list of conversations, in place of a server's channels.
    pub(super) fn dm_list(&self, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let mut list = col()
            .key("dms")
            .grow(1.0)
            .min_h(0.0)
            .px(S2)
            .pt(S2)
            .pb(S4)
            .scroll(ScrollSpec::default());
        let with: Vec<&super::Server> = self
            .servers
            .iter()
            .filter(|s| s.status == ConnStatus::Online)
            .filter(|s| s.state.as_ref().is_some_and(|st| !st.dms.is_empty()))
            .collect();
        if with.is_empty() {
            return list.child(
                el().px(S2)
                    .py(S3)
                    .child(parts::hint(t("sidebar.dm.none"), th).key("dms-empty")),
            );
        }
        let several = with.len() > 1;
        for s in with {
            if several {
                list = list.child(
                    el().key(format!("dms-server-{}", s.key))
                        .px(S2)
                        .pt(S3)
                        .pb(S1)
                        .child(
                            parts::small(s.name(), th.text_2)
                                .font(weight(TEXT_S, MEDIUM))
                                .truncate(),
                        ),
                );
            }
            // One server's sections, 16 pixels apart: the gap is the
            // list's, so that the first section stays in place when the
            // other comes or goes.
            let sections = [false, true]
                .into_iter()
                .filter_map(|archive| self.dm_section(s, archive, !several, cx));
            list = list.child(col().gap(S4).children(sections));
        }
        list
    }

    /// The direct messages of a server, or those put away. A folded list
    /// shows none of its rows, the open conversation included (it stays
    /// open in the chat); what is unread in the rows it hides is counted
    /// on its head instead.
    ///
    /// `alone`: the direct messages of the one server there are, under the
    /// column's title, which already says "Direct messages": their section
    /// has no head of its own, and so is never folded.
    fn dm_section(
        &self,
        s: &super::Server,
        archive: bool,
        alone: bool,
        _cx: &mut Cx<Client>,
    ) -> Option<El> {
        let th = &self.th;
        let state = s.state.as_ref()?;
        let rows: Vec<DmRow> = s
            .dms(archive)
            .into_iter()
            .map(|d| DmRow {
                name: cut(&state.name_of(&d.peer), 64),
                bot: state.is_bot(&d.peer),
                mentions: s.dm_mentions.get(&d.channel).copied().unwrap_or(0),
                unread: s.dm_unread(&d),
                channel: d.channel,
                peer: d.peer,
            })
            .collect();
        if rows.is_empty() {
            return None;
        }
        let headless = alone && !archive;
        let folded = if archive {
            self.prefs.archive_folded
        } else {
            self.prefs.dms_folded && !headless
        };
        let kind = if archive { "archive" } else { "dms" };
        let pings = super::total(rows.iter().map(|r| r.mentions));
        let mut mark = el().child(icon("chevron", 14.0, th.text_3));
        if folded {
            mark = mark.rotate(-std::f32::consts::FRAC_PI_2);
        }
        let mut head = row()
            .key(format!("{kind}-fold-{}", s.key))
            .reachable()
            .expanded(!folded)
            .hover_group()
            .center_y()
            .gap(S1)
            .h(H_ICON)
            .pl(S2)
            .cursor(Cursor::Pointer)
            .label(t(if archive {
                "sidebar.section.archivedDms"
            } else {
                "sidebar.section.directMessages"
            }))
            .child(parts::small(
                t(if archive {
                    "sidebar.section.archived"
                } else {
                    "sidebar.section.directMessages"
                }),
                th.text_3,
            ))
            .child(mark)
            .child(el().grow(1.0))
            .on_press(move |c: &mut Client| {
                if archive {
                    c.prefs.archive_folded = !c.prefs.archive_folded;
                } else {
                    c.prefs.dms_folded = !c.prefs.dms_folded;
                }
                c.save_prefs();
            });
        if folded && pings > 0 {
            head = head.child(el().mr(S2).child(parts::mentions(pings, th)));
        } else if folded && rows.iter().any(|r| r.unread) {
            head = head.child(el().mr(S3).child(parts::dot(th)));
        }
        let mut section = col().children((!headless).then_some(head));
        if folded {
            return Some(section);
        }
        let archivable = s.has("archive");
        let selected = (self.active.as_deref() == Some(s.key.as_str()) && self.dm_view)
            .then(|| s.selected.clone())
            .flatten();
        for r in rows {
            let active = selected.as_deref() == Some(r.channel.as_str());
            let (k, c) = (s.key.clone(), r.channel.clone());
            let face = self.face(&s.key, &r.peer);
            let (menu_k, menu_peer) = (s.key.clone(), r.peer.clone());
            let menu_anchor = format!("dm-{}", r.peer);
            let mut line = row()
                .key(format!("dm-{}", r.peer))
                .reachable()
                .hover_group()
                .center_y()
                .gap(S2)
                .h(H_ROW)
                .px(S2)
                .radius(RADIUS_S)
                .cursor(Cursor::Pointer)
                .on_press_tx(move |s: &mut Client, tx| s.open_dm_row(k.clone(), c.clone(), tx))
                // A right click on someone's row opens their menu, as on the web.
                .on_secondary_press(move |s: &mut Client, p, _tx| {
                    s.open_person_menu(&menu_k, &menu_peer, (p.x, p.y), Some(&menu_anchor));
                });
            line = if active {
                line.fill(th.fill).current(rune::Current::Page)
            } else {
                line.hover_fill(th.surface)
            };
            line = line
                .child(parts::avatar(
                    Face {
                        user: &r.peer,
                        name: &r.name,
                        picture: face,
                        size: 20.0,
                        online: true,
                        speaking: false,
                        bot: r.bot,
                    },
                    th,
                ))
                .child(
                    parts::words(
                        r.name.clone(),
                        if active || r.unread {
                            th.text
                        } else {
                            th.text_2
                        },
                    )
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
                );
            if r.mentions > 0 {
                line = line.child(parts::mentions(r.mentions, th));
            } else if r.unread {
                line = line.child(parts::dot(th));
            }
            // A rest of the pointer opens their card (a press opens the
            // conversation).
            // A press opens the conversation, a right click their menu
            // (`aria-haspopup="menu"`, as on the web).
            line = super::card::rests(line, &s.key, &r.peer, &format!("dm-{}", r.peer))
                .has_popup(rune::HasPopup::Menu);
            if archivable {
                let (k, c) = (s.key.clone(), r.channel.clone());
                // Putting one away says that a new message brings it back
                // (native: the web's says "Archive" alone).
                let (long, short) = if archive {
                    ("sidebar.dm.unarchive", "sidebar.dm.unarchiveShort")
                } else {
                    ("sidebar.dm.archive", "native.dm.archiveHint")
                };
                line = line.child(
                    el().group_opacity(0.0, 1.0).child(
                        parts::icon_btn(
                            format!(
                                "dm-{}-{}",
                                if archive { "unarchive" } else { "archive" },
                                r.peer
                            ),
                            if archive { "unarchive" } else { "archive" },
                            false,
                            th,
                        )
                        .w(28.0)
                        .h(H_SMALL)
                        .label(tp(long, &[("name", &r.name)]))
                        .help(t(short))
                        .on_press(move |s: &mut Client| s.set_archived(&k, &c, !archive)),
                    ),
                );
            }
            section = section.child(line);
        }
        Some(section)
    }

    /// The head of the column in the direct messages: its title, and a
    /// new conversation where a server has them.
    pub(super) fn dm_header(&self, _cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let can_new = self
            .servers
            .iter()
            .any(|s| s.status == ConnStatus::Online && s.has("dm") && !s.is_guest());
        row()
            .h(56.0)
            .px(S4)
            .center_y()
            .gap(S2)
            .child(
                text(t("sidebar.section.directMessages"))
                    .key("dms-title")
                    .font(weight(TEXT_M, MEDIUM))
                    .color(th.text)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            )
            .children(can_new.then(|| {
                parts::icon_btn("dm-new", "plus", false, th)
                    .named(t("sidebar.dm.new"))
                    .on_press_tx(|s: &mut Client, tx| {
                        s.open(Dialog::NewDm(rune::TextEdit::new("")), tx);
                        if let Some(Dialog::NewDm(q)) = &mut s.dialog {
                            q.focused = true;
                        }
                    })
            }))
    }

    /// What the chat shows in the direct messages before one is picked.
    pub(super) fn dm_pick(&self, _cx: &mut Cx<Client>) -> El {
        let any = self.servers.iter().any(|s| !s.dms(false).is_empty());
        col().grow(1.0).center().padding(S5).child(
            parts::hint(
                t(if any {
                    "sidebar.dm.pick"
                } else {
                    "sidebar.dm.none"
                }),
                &self.th,
            )
            .key("dm-pick"),
        )
    }

    /// `NewDm.svelte`: whom one can write to, per server, everyone there
    /// but oneself, online first, then by name; for a guest only those who
    /// wrote to them.
    pub(super) fn new_dm_view(&self, query: &rune::TextEdit, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let q = query.text.trim().to_lowercase();
        let ready: Vec<&super::Server> = self
            .servers
            .iter()
            .filter(|s| s.status == ConnStatus::Online && s.has("dm"))
            .collect();
        let several = ready.len() > 1;
        let mut list = col().max_h(420.0).scroll(ScrollSpec::default());
        let mut any = false;
        for s in ready {
            let Some(state) = &s.state else { continue };
            let mut members: Vec<(String, String, bool)> = state
                .members
                .values()
                .filter(|m| m.id != state.me.id && s.may_reach(&m.id))
                .map(|m| (m.id.clone(), cut(&m.name, 64), m.online))
                .filter(|(_, name, _)| q.is_empty() || name.to_lowercase().contains(&q))
                .collect();
            members.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.1.cmp(&b.1)));
            members.truncate(200);
            if members.is_empty() {
                continue;
            }
            any = true;
            if several {
                list = list.child(
                    el().px(S3).pt(S3).pb(S1).child(
                        parts::small(s.name(), th.text_3)
                            .font(weight(TEXT_S, MEDIUM))
                            .truncate(),
                    ),
                );
            }
            for (id, name, online) in members {
                let (k, u) = (s.key.clone(), id.clone());
                list = list.child(
                    row()
                        .key(format!("dm-new-{id}"))
                        .role("menuitem")
                        .focusable(true)
                        .press_on_return()
                        .center_y()
                        .gap(S3)
                        .min_h(H_ROW)
                        .px(S3)
                        .radius(RADIUS_S)
                        .hover_fill(th.fill_hover)
                        .cursor(Cursor::Pointer)
                        .child(parts::avatar(
                            Face {
                                user: &id,
                                name: &name,
                                picture: self.face(&s.key, &id),
                                size: 24.0,
                                online,
                                speaking: false,
                                bot: self.is_bot(&s.key, &id),
                            },
                            th,
                        ))
                        .child(
                            parts::words(name.clone(), if online { th.text } else { th.text_3 })
                                .truncate()
                                .grow(1.0)
                                .min_w(0.0),
                        )
                        .on_press_tx(move |s: &mut Client, tx| {
                            s.close(tx);
                            s.open_dm(&k, &u, tx);
                        }),
                );
            }
        }
        if !any {
            list = list.child(
                el().px(S3)
                    .py(S2)
                    .child(parts::hint(t("sidebar.dm.nobody"), th).key("dm-new-none")),
            );
        }
        col()
            .gap(S3)
            .child(self.title(t("sidebar.dm.new"), cx))
            .child(parts::input(
                rune::text_input(query, TEXT_M)
                    .key("dm-new-search")
                    .single_line()
                    .placeholder(t("sidebar.dm.search"), th.text_3)
                    .label(t("sidebar.dm.search"))
                    .on_edit(rune::edit_access(|s: &mut Client| {
                        s.edit(|s| match &mut s.dialog {
                            Some(Dialog::NewDm(q)) => Some(q),
                            _ => None,
                        })
                    }))
                    .on_input_change(|s: &mut Client, _tx| {
                        parts::cap(
                            s.edit(|s| match &mut s.dialog {
                                Some(Dialog::NewDm(q)) => Some(q),
                                _ => None,
                            }),
                            64,
                        );
                    })
                    // Enter takes the first of what is left.
                    .on_submit(|s: &mut Client, tx| s.new_dm_first(tx)),
                th,
            ))
            .child(list)
    }

    /// The first member the search in the new conversation leaves.
    fn new_dm_first(&mut self, tx: &mut Tx) {
        let Some(Dialog::NewDm(q)) = &self.dialog else {
            return;
        };
        let q = q.text.trim().to_lowercase();
        let first = self
            .servers
            .iter()
            .filter(|s| s.status == ConnStatus::Online && s.has("dm"))
            .find_map(|s| {
                let state = s.state.as_ref()?;
                let mut members: Vec<(bool, String, String)> = state
                    .members
                    .values()
                    .filter(|m| m.id != state.me.id && s.may_reach(&m.id))
                    .map(|m| (m.online, cut(&m.name, 64), m.id.clone()))
                    .filter(|(_, name, _)| q.is_empty() || name.to_lowercase().contains(&q))
                    .collect();
                members.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
                members.first().map(|m| (s.key.clone(), m.2.clone()))
            });
        if let Some((key, user)) = first {
            self.close(tx);
            self.open_dm(&key, &user, tx);
        }
    }

    // ------------------------------------------------------- the bell

    /// The bell, how many notifications are unread, and the list behind it.
    pub(super) fn inbox_button(&self, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let open = matches!(
            &self.menu,
            Some(Menu {
                at: None,
                kind: MenuKind::Inbox
            })
        );
        let unread = self.inbox.unread();
        let width = 380.0;
        let menu = self.menu_here(
            |m| matches!(m, MenuKind::Inbox),
            H_ICON + S2,
            H_ICON - width,
            width,
            0.0,
            cx,
        );
        let label = if unread > 0 {
            format!(
                "{}: {}",
                t("chat.inbox.open"),
                tn(
                    "chat.inbox.unread",
                    i64::try_from(unread).unwrap_or(i64::MAX),
                    &[]
                )
            )
        } else {
            t("chat.inbox.open")
        };
        let mut bell = el().child(
            parts::icon_btn_c(
                "inbox-bell",
                "bell",
                if open { th.accent } else { th.text_3 },
                th,
            )
            .label(label)
            .help(t("chat.inbox.open"))
            .press_on_down()
            .on_press(move |s: &mut Client| {
                s.trace(|| format!("inbox {} of {}", s.inbox.unread(), s.inbox.entries().len()));
                s.menu = (!open).then_some(Menu {
                    at: None,
                    kind: MenuKind::Inbox,
                });
            }),
        );
        if unread > 0 {
            bell = bell.child(
                el().key("inbox-count")
                    .pin(None, Some(-4.0), Some(-4.0), None)
                    .child(parts::count(u32::try_from(unread).unwrap_or(u32::MAX), th)),
            );
        }
        bell.children(menu)
    }

    /// What is behind the bell.
    pub(super) fn inbox_panel(&self, _cx: &mut Cx<Client>) -> Vec<El> {
        let th = &self.th;
        let entries = self.inbox.entries();
        let unread = self.inbox.unread();
        let quiet = |key: &str, label: String, on: bool| {
            let b = parts::small_btn(key.to_owned(), label, Kind::Quiet, th);
            if on {
                b
            } else {
                b.disabled(true).opacity(0.5).cursor(Cursor::Default)
            }
        };
        let mut read_all = quiet("inbox-read-all", t("chat.inbox.readAll"), unread > 0);
        if unread > 0 {
            read_all = read_all.on_press(|s: &mut Client| s.read_all());
        }
        let mut clear = quiet("inbox-clear", t("chat.inbox.clear"), !entries.is_empty());
        if !entries.is_empty() {
            clear = clear.on_press(|s: &mut Client| {
                s.inbox.clear();
            });
        }
        let head = row()
            .key("inbox")
            .center_y()
            .gap(S1)
            .pl(S4)
            .pr(S2)
            .py(S2)
            .child(
                text(t("chat.inbox.title"))
                    .font(weight(TEXT_M, MEDIUM))
                    .color(th.text)
                    .grow(1.0),
            )
            .child(read_all)
            .child(clear);
        let mut out = vec![head];
        if entries.is_empty() {
            out.push(
                el().px(S4)
                    .pt(S1)
                    .pb(S4)
                    .child(parts::hint(t("chat.inbox.empty"), th).key("inbox-empty")),
            );
            return out;
        }
        let mut rows = col().px(S2).pb(S2);
        for (i, e) in entries.iter().enumerate() {
            rows = rows.child(self.inbox_entry(i, e));
        }
        out.push(rows);
        out
    }

    fn inbox_entry(&self, i: usize, e: &Entry) -> El {
        let th = &self.th;
        let s = self.server(&e.server);
        let state = s.and_then(|s| s.state.as_ref());
        let name = state.map_or_else(
            || format!("{}…", e.from.chars().take(8).collect::<String>()),
            |st| cut(&st.name_of(&e.from), 32),
        );
        let what = tp(
            match e.kind {
                list::Kind::Mention => "chat.inbox.mention",
                list::Kind::Dm => "chat.inbox.dm",
                list::Kind::Poke => "chat.inbox.poke",
                list::Kind::Reaction => "chat.inbox.reaction",
            },
            &[("name", &name), ("emoji", &e.emoji)],
        );
        let place = match (s, state) {
            (Some(s), Some(st)) => {
                let server = cut(&s.name(), 48);
                if e.kind == list::Kind::Poke {
                    tp("chat.inbox.onServer", &[("server", &server)])
                } else if s.dm_peer(&e.channel).is_some() {
                    // Native: the web's line takes the words of a
                    // notification, which go on from "in": "a direct
                    // message · Harbour".
                    tp("native.inbox.inDm", &[("server", &server)])
                } else {
                    let channel = st
                        .channel(&e.channel)
                        .map_or("…".to_owned(), |c| cut(&c.name, 48));
                    tp(
                        "core.notify.inChannel",
                        &[("channel", &channel), ("server", &server)],
                    )
                }
            }
            _ => String::new(),
        };
        let place = if place.is_empty() {
            time::stamp(e.at)
        } else {
            format!("{place} · {}", time::stamp(e.at))
        };
        let colour = if e.read { th.text_2 } else { th.text };
        let mut words = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(2.0)
            .child(
                text(what)
                    .font(weight(TEXT_M, MEDIUM))
                    .color(colour)
                    .truncate(),
            )
            .child(parts::small(place, th.text_3).truncate());
        if !e.text.is_empty() {
            words = words.child(parts::small(e.text.clone(), colour).max_lines(2).w_full());
        }
        let key = e.key();
        let (menu_k, menu_from) = (e.server.clone(), e.from.clone());
        let anchor = format!("inbox-entry-{i}");
        let menu_anchor = anchor.clone();
        let mut entry = row()
            .key(anchor.clone())
            .reachable()
            .items_start()
            .gap(S3)
            .padding(S2)
            .radius(RADIUS_S)
            .hover_fill(th.fill)
            .cursor(Cursor::Pointer)
            .child(parts::avatar(
                Face {
                    user: &e.from,
                    name: &name,
                    picture: self.face(&e.server, &e.from),
                    size: 32.0,
                    online: true,
                    speaking: false,
                    bot: self.is_bot(&e.server, &e.from),
                },
                th,
            ))
            .child(words)
            .on_press_tx(move |s: &mut Client, tx| s.open_entry(&key, tx))
            .on_secondary_press(move |s: &mut Client, p, _tx| {
                s.open_person_menu(&menu_k, &menu_from, (p.x, p.y), Some(&menu_anchor));
            });
        if !e.read {
            entry = entry.child(
                el().mt(S2)
                    .label(t("chat.inbox.unreadMark"))
                    .child(parts::dot(th)),
            );
        }
        // A rest of the pointer opens the sender's card (a press opens
        // the entry).
        super::card::rests(entry, &e.server, &e.from, &anchor).has_popup(rune::HasPopup::Menu)
    }

    /// An entry was opened: to its server, its channel and its message,
    /// and it is read.
    fn open_entry(&mut self, key: &str, tx: &mut Tx) {
        self.menu = None;
        let Some(e) = self
            .inbox
            .entries()
            .iter()
            .find(|e| e.key() == key)
            .cloned()
        else {
            return;
        };
        self.inbox.mark_read(key);
        self.trace(|| format!("inbox opened {:?}", e.kind));
        if self.server(&e.server).is_none() {
            return;
        }
        let known = self
            .server(&e.server)
            .and_then(|s| s.state.as_ref())
            .is_some_and(|st| {
                st.channel(&e.channel).is_some() || st.dms.iter().any(|d| d.channel == e.channel)
            });
        if e.kind == list::Kind::Poke || !known {
            self.open_server(e.server.clone(), tx);
            return;
        }
        self.go_to(e.server.clone(), tx);
        self.dm_view = self
            .server(&e.server)
            .is_some_and(|s| s.dm_peer(&e.channel).is_some());
        self.jump(&e.server, &e.channel, &e.msg, tx);
    }

    /// Every entry read, and the channels where something was said to us
    /// read too: as opening each of them would, told to the server the way
    /// reading always is.
    fn read_all(&mut self) {
        let channels: Vec<(Key, String)> = self
            .inbox
            .entries()
            .iter()
            .filter(|e| !e.read && matches!(e.kind, list::Kind::Mention | list::Kind::Dm))
            .map(|e| (e.server.clone(), e.channel.clone()))
            .collect();
        for (key, channel) in channels {
            self.read_channel(&key, &channel);
        }
        self.inbox.mark_all_read();
    }

    /// A channel or conversation read up to its newest message, without
    /// looking at it.
    fn read_channel(&mut self, key: &str, channel: &str) {
        let Some(s) = self.server_mut(key) else {
            return;
        };
        s.dm_mentions.remove(channel);
        s.eph_unseen.remove(channel);
        let has_read = s.has("read");
        let Some(state) = &mut s.state else { return };
        let mut newest = None;
        if let Some(c) = state.channels.iter_mut().find(|c| c.id == channel) {
            c.mentions = 0;
            if c.read_seq.is_none_or(|r| r < c.last_seq) {
                c.read_seq = Some(c.last_seq);
                newest = Some(c.last_seq);
            }
        }
        if let Some(d) = state.dms.iter_mut().find(|d| d.channel == channel)
            && d.read_seq.is_none_or(|r| r < d.last_seq)
        {
            d.read_seq = Some(d.last_seq);
            newest = Some(d.last_seq);
        }
        if let Some(seq) = newest
            && has_read
        {
            self.send(Cmd::Request {
                server: key.to_owned(),
                request: Request::Read {
                    channel: channel.to_owned(),
                    seq,
                },
            });
        }
    }

    /// The list is written when it changed, at most once a second.
    pub(super) fn save_inbox(&mut self) {
        if let Some(text) = self.inbox.take_write()
            && let Err(e) = self.store.save_inbox(&text)
        {
            log::warn!("the notifications are not kept: {e}");
        }
    }

    /// An entry for what came, at this moment.
    pub(super) fn listed(&mut self, entry: Entry) {
        self.inbox.add(entry, time::now_ms());
    }

    /// Someone else reacted to a message, or took a reaction back. If the
    /// message is ours it goes on the list (read already if we watched it
    /// happen), and a notification if that was asked for. One taken back
    /// leaves the list.
    pub(super) fn reacted(&mut self, key: &str, r: Reacted, seen: bool) {
        if !r.on {
            self.inbox.take_back(key, &r.id, &r.user, &r.emoji);
            return;
        }
        let Some(s) = self.server(key) else { return };
        if s.level(&r.channel) == "none" {
            return;
        }
        // Ours as we signed it, from the log; else from what we remember of
        // our messages, in the channel the server names.
        let text = match r.logged {
            Some(Some(words)) => words,
            Some(None) => return,
            None => match self.inbox.mine(key, &r.id) {
                Some(m) if m.channel == r.channel => m.text.clone(),
                _ => return,
            },
        };
        let Some(state) = &s.state else { return };
        let name = cut(&state.name_of(&r.user), 32);
        let place = if s.dm_peer(&r.channel).is_some() {
            tp(
                "core.notify.inDm",
                &[("server", &cut(&state.server.name, 48))],
            )
        } else {
            tp(
                "core.notify.inChannel",
                &[
                    (
                        "channel",
                        &state
                            .channel(&r.channel)
                            .map_or("…".to_owned(), |c| cut(&c.name, 48)),
                    ),
                    ("server", &cut(&state.server.name, 48)),
                ],
            )
        };
        let emoji = cut(&r.emoji, 16);
        // What a later notification of the same reaction replaces this by
        // (the web's tag).
        let replaces = format!(
            "{} {} {}",
            cut(&r.id, 64),
            r.user.chars().take(16).collect::<String>(),
            emoji
        );
        self.listed(Entry {
            kind: list::Kind::Reaction,
            server: key.to_owned(),
            channel: r.channel.clone(),
            msg: r.id,
            from: r.user,
            emoji: emoji.clone(),
            text: text.clone(),
            at: time::now_ms(),
            read: seen,
        });
        if seen || !self.prefs.notify_reactions || !self.prefs.notifications || self.window_active {
            return;
        }
        let title = tp(
            "chat.inbox.reactionNotify",
            &[("name", &name), ("emoji", &emoji), ("where", &place)],
        );
        let body = if self.prefs.notify_preview {
            text
        } else {
            String::new()
        };
        let tag = self.next_note;
        self.next_note = self.next_note.wrapping_add(1);
        if self.notes.len() >= 32 {
            self.notes.pop_front();
        }
        self.notes.push_back((tag, key.to_owned(), r.channel));
        crate::desktop::notify(&title, &body, tag, &replaces);
    }
}

/// A reaction someone else gave or took back, as the window takes it in.
pub struct Reacted {
    pub channel: String,
    pub id: String,
    pub user: String,
    pub emoji: String,
    pub on: bool,
    /// The message, if it is in the log: `Some(words)` if it is ours as
    /// we signed it.
    pub logged: Option<Option<String>>,
}
