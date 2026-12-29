//! The column beside the rail (`Sidebar.svelte`): the server's name and
//! its menu, its picture, conversations between two, text and voice
//! channels with who is in voice, the panel of the call, and oneself.

use rune::{Cursor, Cx, El, ScrollSpec, SurfaceFit, Tx, col, el, row, text};
use schatter_core::wire::{ChannelKind, Role};

use super::dialogs::{ChannelSettings, Confirm, CreateChannel, FileBrowser, Then};
use super::i18n::{t, tp};
use super::icons::icon;
use super::parts::{self, Face, Named, Reach, small};
use super::theme::*;
use super::{Client, Dialog, Menu, MenuKind, cut, isolated};
use crate::fetch::Wanted;
use crate::net::{Cmd, ConnStatus, Key};

impl Client {
    pub(super) fn sidebar(&self, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let column = super::material::edge(
            col().w(SIDEBAR).h_full().fill(th.surface_side),
            super::material::Edge::Right,
            th,
        );
        if self.dm_view {
            return column
                .child(self.dm_header(cx))
                .child(self.dm_list(cx))
                .children(self.voice_panel(cx))
                .child(self.me_bar(cx));
        }
        let Some(key) = self.active.clone() else {
            // No server: the program's own name where the server's is.
            return column
                .child(
                    row().h(56.0).px(S2).center_y().child(
                        row()
                            .key("title")
                            .w_full()
                            .h(H_CONTROL)
                            .px(S2)
                            .center_y()
                            .child(
                                text("Schatter")
                                    .font(weight(TEXT_M, MEDIUM))
                                    .color(th.text)
                                    .truncate(),
                            ),
                    ),
                )
                .child(el().grow(1.0))
                .children(self.voice_panel(cx))
                .child(self.me_bar(cx));
        };
        column
            .child(self.server_header(&key, cx))
            .children(self.banner(&key, cx))
            .child(self.channel_list(&key, cx))
            .children(self.voice_panel(cx))
            .child(self.me_bar(cx))
    }

    /// The server's name, a button for its menu (`header .title`): its
    /// chevron shows while it is pointed at or open; the menu opens below,
    /// as wide as the column.
    fn server_header(&self, key: &str, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let name = self.server(key).map(|s| s.name()).unwrap_or_default();
        let menu_key = key.to_owned();
        let open = self
            .menu
            .as_ref()
            .is_some_and(|m| m.at.is_none() && matches!(&m.kind, MenuKind::Server(k) if k == key));
        let menu = self.menu_here(
            |k| matches!(k, MenuKind::Server(_)),
            52.0,
            S1,
            SIDEBAR - S2,
            S1,
            cx,
        );
        // Always there, in text_3, so that the name is seen to open
        // something (the web's shows only while pointed at); lit while
        // pointed at or open.
        let chevron = el().child(super::icons::icon_hover(
            "chevron",
            16.0,
            if open { th.text } else { th.text_3 },
            th.text,
        ));
        // A button that opens the server's menu (`aria-haspopup="menu"`),
        // reached with Tab as the web's is.
        let mut title = row()
            .key("server-name")
            .reachable()
            .has_popup(rune::HasPopup::Menu)
            .expanded(open)
            .w_full()
            .h(H_CONTROL)
            .px(S2)
            .radius(RADIUS_S)
            .center_y()
            .gap(S2)
            .cursor(Cursor::Pointer)
            .hover_fill(th.fill)
            .hover_group();
        if open {
            title = title.fill(th.fill);
        }
        title = title
            .child(
                text(name.clone())
                    .font(weight(TEXT_M, MEDIUM))
                    .color(th.text)
                    .truncate()
                    .help_when_truncated(name)
                    .grow(1.0)
                    .min_w(0.0),
            )
            .child(chevron)
            // The press that closes the menu decides here too: on release
            // it would find the menu closed and open it again.
            .press_on_down()
            .on_press(move |s: &mut Client| {
                s.menu = if open {
                    None
                } else {
                    Some(Menu {
                        at: None,
                        kind: MenuKind::Server(menu_key.clone()),
                    })
                };
            });
        row().h(56.0).px(S2).center_y().child(title).children(menu)
    }

    /// The server's picture above its channels, folded if one wants. As
    /// the web's `.banner`: as wide as the list, as high as the picture is
    /// in its own shape, but not above 45 % of the window; folded, a bar
    /// of 16 points with a chevron.
    fn banner(&self, key: &str, cx: &mut Cx<Client>) -> Option<El> {
        let hash = self.server(key)?.state.as_ref()?.server.icon.clone()?;
        let folded = self.prefs.banner_folded;
        let picture = self.picture(Wanted::Avatar {
            server: key.to_owned(),
            hash,
        })?;
        let th = &self.th;
        let window = cx.layout_size("schatter").map_or(860.0, |size| size[1]);
        let (w, h) = picture.size();
        let height = banner_height(w, h, window);
        Some(
            col()
                .key("banner")
                .reachable()
                .expanded(!folded)
                .px(S2)
                .pb(S2)
                .cursor(Cursor::Pointer)
                .named(if folded {
                    t("sidebar.banner.show")
                } else {
                    t("sidebar.banner.hide")
                })
                .on_press(|s: &mut Client| {
                    s.prefs.banner_folded = !s.prefs.banner_folded;
                    s.save_prefs();
                })
                .child(if folded {
                    el().h(BANNER_FOLDED)
                        .radius(RADIUS_S)
                        .fill(th.fill)
                        .center()
                        .child(icon("chevron", 14.0, th.text_3))
                } else {
                    el().h(height)
                        .radius(RADIUS_S)
                        .clip_rounded(RADIUS_S)
                        .pixels_fit(&picture, SurfaceFit::Fill)
                }),
        )
    }

    fn channel_list(&self, key: &str, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let mut list = col()
            .key("channels")
            .grow(1.0)
            .min_h(0.0)
            .px(S2)
            .pt(S2)
            .pb(S4)
            .scroll(ScrollSpec::default());
        let Some(s) = self.server(key) else {
            return list;
        };
        // As the web's state of a server that is not there: how often it
        // was tried, or that it is.
        let away = match &s.status {
            ConnStatus::Offline { tries } => Some(tp(
                "sidebar.conn.offline",
                &[
                    ("name", &cut(&s.name(), 48)),
                    ("tries", &tries.to_string()),
                    ("limit", &crate::retry::LIMIT.to_string()),
                ],
            )),
            ConnStatus::Reconnecting => Some(tp(
                "sidebar.conn.connecting",
                &[("name", &cut(&s.name(), 48))],
            )),
            _ => None,
        };
        if let Some(away) = away {
            list = list.child(col().px(S2).py(S1).child(small(away, th.danger).wrap()));
        }
        let Some(state) = &s.state else { return list };
        let selected = s.selected.clone();
        let can_manage = s.can_manage();
        let acl = s.has("acl");
        let files = s.has("files");
        let marks = s.marks_guests();
        if s.is_guest() {
            list = list.child(
                col()
                    .key("guest-note")
                    .px(S2)
                    .py(S1)
                    .child(small(t("native.guests.youAre"), th.text_3).wrap()),
            );
        }
        let me = state.me.id.clone();

        let text: Vec<_> = state
            .channels_of(ChannelKind::Text)
            .take(600)
            .map(|c| {
                (
                    c.id.clone(),
                    cut(&c.name, 64),
                    c.restricted,
                    c.mentions,
                    (c.read_seq.is_none_or(|r| r < c.last_seq) && c.last_seq > 0)
                        || s.eph_unseen.contains_key(&c.id),
                    c.can("manage_messages"),
                    marks && c.guests,
                )
            })
            .collect();
        // A voice channel's chat, where the server has them: its unread
        // mark and mentions stand on the button that opens it.
        let voice_text = s.has("voice_text");
        let voice: Vec<_> = state
            .channels_of(ChannelKind::Voice)
            .take(200)
            .map(|c| {
                (
                    c.id.clone(),
                    cut(&c.name, 64),
                    marks && c.guests,
                    voice_text.then(|| {
                        (
                            c.mentions,
                            (c.read_seq.is_none_or(|r| r < c.last_seq) && c.last_seq > 0)
                                || s.eph_unseen.contains_key(&c.id),
                        )
                    }),
                )
            })
            .collect();
        let add_key = key.to_owned();
        // To a guest, nothing under a heading is only a riddle.
        let some_text = !text.is_empty() || !s.is_guest();
        list = list.children(some_text.then(|| {
            section_with_add(
                t("sidebar.section.text"),
                can_manage.then(|| {
                    parts::icon_btn("new-text", "plus", false, th)
                        .w(28.0)
                        .h(H_SMALL)
                        .named(t("sidebar.channel.newText"))
                        .on_press_tx(move |s: &mut Client, tx| {
                            let d = CreateChannel::new(add_key.clone(), ChannelKind::Text);
                            s.open(Dialog::CreateChannel(d), tx);
                        })
                }),
                false,
                th,
            )
        }));
        for (id, name, restricted, mentions, unread, managed, open) in text {
            let active = selected.as_deref() == Some(id.as_str());
            let mut row = self
                .channel_row(key, &id, active, cx)
                .hover_group()
                .child(icon(
                    if restricted { "lock" } else { "hash" },
                    16.0,
                    th.text_3,
                ))
                .child(row_name(name.clone(), active || unread, th))
                .children(open.then(|| guests_mark(th)));
            // Controls that appear when the row is pointed at (L5).
            let mut tools = rune::row().group_opacity(0.0, 1.0);
            if files && managed {
                let (k, c) = (key.to_owned(), id.clone());
                tools = tools.child(
                    parts::icon_btn(format!("files-{id}"), "file", false, th)
                        .w(28.0)
                        .h(H_SMALL)
                        .named(tp("sidebar.channel.files", &[("name", &name)]))
                        .on_press_tx(move |s: &mut Client, tx| {
                            let d = FileBrowser::new(k.clone(), Some(c.clone()));
                            s.open_files(d, tx);
                        }),
                );
            }
            if can_manage && acl {
                let (k, c) = (key.to_owned(), id.clone());
                tools = tools.child(
                    parts::icon_btn(format!("set-{id}"), "sliders", false, th)
                        .w(28.0)
                        .h(H_SMALL)
                        .named(tp("sidebar.channel.settings", &[("name", &name)]))
                        .on_press_tx(move |s: &mut Client, tx| {
                            let d = ChannelSettings::new(s, k.clone(), c.clone());
                            s.open(Dialog::ChannelSettings(d), tx);
                        }),
                );
            }
            if can_manage {
                tools = tools.child(self.delete_channel_btn(key, &id, &name, false, cx));
            }
            row = row.child(tools);
            if mentions > 0 {
                row = row.child(parts::mentions(mentions, th));
            } else if unread && !active {
                row = row.child(parts::dot(th));
            }
            list = list.child(row);
        }

        let add_key = key.to_owned();
        let some_voice = !voice.is_empty() || !s.is_guest();
        list = list.children(some_voice.then(|| {
            section_with_add(
                t("sidebar.section.voice"),
                can_manage.then(|| {
                    parts::icon_btn("new-voice", "plus", false, th)
                        .w(28.0)
                        .h(H_SMALL)
                        .named(t("sidebar.channel.newVoice"))
                        .on_press_tx(move |s: &mut Client, tx| {
                            let d = CreateChannel::new(add_key.clone(), ChannelKind::Voice);
                            s.open(Dialog::CreateChannel(d), tx);
                        })
                }),
                some_text,
                th,
            )
        }));
        for (id, name, open, chat) in voice {
            let here = self.voice.server.as_deref() == Some(key)
                && self.voice.channel.as_deref() == Some(id.as_str());
            let (k, c) = (key.to_owned(), id.clone());
            let mut row = rune::row()
                .key(format!("voice-{id}"))
                .reachable()
                // Pressed while one is in it, as the web's `aria-pressed`.
                .checked(here)
                .hover_group()
                .center_y()
                .gap(S2)
                .h(H_ROW)
                // The web's row ends at its controls, each with a margin
                // of 4 to its right; the chat button keeps one too where
                // none follow.
                .pl(S2)
                .radius(RADIUS_S)
                .cursor(Cursor::Pointer);
            row = if here {
                row.fill(th.fill)
            } else {
                row.hover_fill(th.surface)
            };
            {
                let (k, c) = (k.clone(), c.clone());
                row = row.on_secondary_press(move |s: &mut Client, p, _tx| {
                    s.open_channel_menu(&k, &c, (p.x, p.y))
                });
            }
            row = row
                .child(icon("speaker", 16.0, th.text_3))
                .child(row_name(name.clone(), here, th))
                .children(open.then(|| guests_mark(th)));
            row = if chat.is_some() {
                // As on the web: a click of the mouse opens what is
                // written there, the second of a double click joins; a
                // key, a finger or a pen join at once.
                let (k2, c2) = (k.clone(), c.clone());
                row.help(t("sidebar.channel.joinHint"))
                    .on_press_tx(move |s: &mut Client, tx| {
                        if tx.press_point().is_none() || tx.touch_tap() {
                            // The channel one is in: nothing, as on the web
                            // (the hang-up button leaves).
                            if !here {
                                s.toggle_voice(Some((k.clone(), c.clone())));
                            }
                        } else {
                            s.open_channel(c.clone(), tx);
                        }
                    })
                    .on_double_press(move |s: &mut Client| {
                        let here = s.voice.server.as_deref() == Some(k2.as_str())
                            && s.voice.channel.as_deref() == Some(c2.as_str());
                        if !here {
                            s.toggle_voice(Some((k2.clone(), c2.clone())));
                        }
                    })
            } else {
                row.on_press(move |s: &mut Client| {
                    if !here {
                        s.toggle_voice(Some((k.clone(), c.clone())));
                    }
                })
            };
            let mut chat_button = None;
            if let Some((mentions, unread)) = chat {
                // Its text: always there, since it says what is unread.
                let open = selected.as_deref() == Some(id.as_str());
                let (strong, dot) = chat_marks(open, unread, mentions);
                let c = id.clone();
                let mut button = rune::row()
                    .key(format!("voice-chat-{id}"))
                    .reachable()
                    .hover_group()
                    .center()
                    .gap(S1)
                    .min_w(28.0)
                    .h(H_SMALL)
                    .px(S1)
                    .radius(RADIUS_S)
                    .cursor(Cursor::Pointer)
                    .named(tp("sidebar.channel.chat", &[("name", &name)]))
                    .mr(S1)
                    .on_press_tx(move |s: &mut Client, tx| s.open_channel(c.clone(), tx));
                button = if open {
                    button.fill(th.fill).current(rune::Current::Page)
                } else {
                    button.hover_fill(th.fill)
                };
                if mentions > 0 {
                    button = button.child(parts::mentions(mentions, th));
                }
                button = button.child(super::icons::icon_hover(
                    "chat",
                    16.0,
                    if strong { th.text } else { th.text_3 },
                    th.text,
                ));
                if dot {
                    button = button.child(parts::dot(th).pin(None, Some(3.0), Some(3.0), None));
                }
                chat_button = Some(button);
            }
            // As on the web: settings and delete, and no files button
            // (a voice channel's files are in the server's file browser).
            // They stand before the chat button (the web's stand after
            // it), so that the chat button keeps its place at the end of
            // the row whatever one may do there.
            let mut tools = rune::row()
                .group_opacity(0.0, 1.0)
                .gap(S1)
                .ml(-S1)
                .pr(if chat_button.is_some() { 0.0 } else { S1 });
            if can_manage && acl {
                let (k, c) = (key.to_owned(), id.clone());
                tools = tools.child(
                    parts::icon_btn(format!("set-{id}"), "sliders", false, th)
                        .w(28.0)
                        .h(H_SMALL)
                        .named(tp("sidebar.channel.settings", &[("name", &name)]))
                        .on_press_tx(move |s: &mut Client, tx| {
                            let d = ChannelSettings::new(s, k.clone(), c.clone());
                            s.open(Dialog::ChannelSettings(d), tx);
                        }),
                );
            }
            if can_manage {
                tools = tools.child(self.delete_channel_btn(key, &id, &name, true, cx));
                row = row.child(tools);
            }
            if let Some(button) = chat_button {
                row = row.child(button);
            } else if !can_manage {
                row = row.pr(S2);
            }
            list = list.child(row);
            list = list.children(self.occupants(key, &id, here, &me, cx));
        }
        list
    }

    fn channel_row(&self, key: &str, id: &str, active: bool, _cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let channel = id.to_owned();
        let row = row()
            .key(format!("text-{id}"))
            .reachable()
            .center_y()
            .gap(S2)
            .h(H_ROW)
            .px(S2)
            .radius(RADIUS_S)
            .cursor(Cursor::Pointer)
            .on_press_tx(move |s: &mut Client, tx| s.open_channel(channel.clone(), tx));
        let (server, channel) = (key.to_owned(), id.to_owned());
        let row = row.on_secondary_press(move |s: &mut Client, p, _tx| {
            s.open_channel_menu(&server, &channel, (p.x, p.y))
        });
        if active {
            row.fill(th.fill).current(rune::Current::Page)
        } else {
            row.hover_fill(th.surface)
        }
    }

    fn delete_channel_btn(
        &self,
        key: &str,
        id: &str,
        name: &str,
        voice: bool,
        _cx: &mut Cx<Client>,
    ) -> El {
        // "#general" for a text channel, as the web client asks.
        let n = format!("{}{name}", if voice { "" } else { "#" });
        let (k, c) = (key.to_owned(), id.to_owned());
        // A voice channel's messages go with it, where it has them.
        let written = self.server(key).is_some_and(|s| s.has("voice_text"));
        parts::icon_btn(format!("del-{id}"), "trash", false, &self.th)
            .w(28.0)
            .h(H_SMALL)
            .named(tp("sidebar.channel.delete", &[("name", name)]))
            .on_press_tx(move |s: &mut Client, tx| {
                s.ask_delete_channel(k.clone(), c.clone(), &n, voice && written, voice, tx)
            })
    }

    /// Asks whether channel `channel` (named `n`, as the question says
    /// it) is to go; a voice channel says that those in it are cut off,
    /// and, where it is `written` in, that its messages go too.
    fn ask_delete_channel(
        &mut self,
        server: Key,
        channel: String,
        n: &str,
        written: bool,
        voice: bool,
        tx: &mut Tx,
    ) {
        let confirm = Confirm {
            title: tp("sidebar.confirm.deleteTitle", &[("name", n)]),
            body: if written {
                t("sidebar.confirm.deleteVoiceTextBody")
            } else if voice {
                t("sidebar.confirm.deleteVoiceBody")
            } else {
                t("sidebar.confirm.deleteTextBody")
            },
            action: t("common.delete"),
            danger: true,
            then: Then::DeleteChannel { server, channel },
        };
        self.open(Dialog::Confirm(confirm), tx);
    }

    /// Opens the menu of channel `channel` of server `server` at `at`.
    fn open_channel_menu(&mut self, server: &str, channel: &str, at: (f32, f32)) {
        self.trace(|| format!("channel menu {channel}"));
        self.card = None;
        self.rest.stop();
        self.menu = Some(Menu {
            at: Some(at),
            kind: MenuKind::Channel {
                server: server.to_owned(),
                channel: channel.to_owned(),
            },
        });
    }

    /// The entries of a channel's menu (`MenuKind::Channel`): what its
    /// row's buttons do, and to mark it read and copy its name.
    pub(super) fn channel_menu(&self, server: &str, channel: &str) -> Vec<El> {
        let th = &self.th;
        let Some(s) = self.server(server) else {
            return Vec::new();
        };
        let Some(c) = s
            .state
            .as_ref()
            .and_then(|st| st.channels.iter().find(|c| c.id == channel))
        else {
            return Vec::new();
        };
        let voice = c.kind == ChannelKind::Voice;
        let written = !voice || s.has("voice_text");
        let unread = (c.read_seq.is_none_or(|r| r < c.last_seq) && c.last_seq > 0)
            || c.mentions > 0
            || s.eph_unseen.contains_key(&c.id);
        let name = cut(&c.name, 64);
        let item = |key: &str, label: String, danger: bool| {
            parts::menu_item(format!("cm-{key}"), None, label, danger, th).px(S2)
        };
        let mut out = Vec::new();
        let (k, id) = (server.to_owned(), channel.to_owned());
        if written && unread {
            let (k, id) = (k.clone(), id.clone());
            out.push(item("read", t("native.menu.markRead"), false).on_press(
                move |s: &mut Client| {
                    s.menu = None;
                    s.channel_read(&k, &id);
                },
            ));
        }
        let copied = format!("{}{}", if voice { "" } else { "#" }, c.name);
        out.push(
            item("copy-name", t("native.menu.copyName"), false).on_press_tx(
                move |s: &mut Client, tx| {
                    tx.copy(copied.clone());
                    s.menu = None;
                },
            ),
        );
        let connected = s.status == ConnStatus::Online;
        let can_manage = connected && s.can_manage();
        if connected && !voice && s.has("files") && c.can("manage_messages") {
            let (k, id) = (k.clone(), id.clone());
            out.push(item("files", t("sidebar.menu.files"), false).on_press_tx(
                move |s: &mut Client, tx| {
                    let d = FileBrowser::new(k.clone(), Some(id.clone()));
                    s.open_files(d, tx);
                },
            ));
        }
        if can_manage && s.has("acl") {
            let (k, id) = (k.clone(), id.clone());
            out.push(
                item("settings", t("sidebar.user.settings"), false).on_press_tx(
                    move |s: &mut Client, tx| {
                        let d = ChannelSettings::new(s, k.clone(), id.clone());
                        s.open(Dialog::ChannelSettings(d), tx);
                    },
                ),
            );
        }
        if can_manage {
            let n = format!("{}{name}", if voice { "" } else { "#" });
            let said = voice && s.has("voice_text");
            out.push(parts::menu_line(th));
            out.push(item("delete", t("common.delete"), true).on_press_tx(
                move |s: &mut Client, tx| {
                    s.ask_delete_channel(k.clone(), id.clone(), &n, said, voice, tx)
                },
            ));
        }
        out
    }

    /// Who is in a voice channel, with what they do.
    fn occupants(
        &self,
        key: &str,
        channel: &str,
        here: bool,
        me: &str,
        _cx: &mut Cx<Client>,
    ) -> Vec<El> {
        let th = &self.th;
        let Some(state) = self.server(key).and_then(|s| s.state.as_ref()) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        // By name, as the web client lists them (`occupants`), so that the
        // same people stand in the same order in both.
        let mut voices: Vec<_> = state.voices_in(channel).take(100).collect();
        voices.sort_by_cached_key(|v| (state.name_of(&v.user).to_lowercase(), v.user.clone()));
        for v in voices {
            let name = cut(&state.name_of(&v.user), 64);
            let user = v.user.clone();
            let mine = user == me;
            let speaking =
                !v.muted && self.levels.get(&user).copied().unwrap_or(0.0) > super::SPEAKS;
            let face = self.face(key, &user);
            let watching = self.watching.contains(&user);
            // What their share is called, on a line of its own under the name.
            let showing = v
                .title
                .as_deref()
                .filter(|_| v.screen)
                .map(|title| isolated(&cut(title, 64)));
            let who = small(name.clone(), th.text_2)
                .truncate()
                .help_when_truncated(name.clone());
            let who = match &showing {
                Some(title) => col()
                    .key(format!("showing-{user}"))
                    .grow(1.0)
                    .min_w(0.0)
                    .help(tp(
                        "voice.title.showing",
                        &[("name", &name), ("title", title)],
                    ))
                    .child(who)
                    .child(
                        small(tp("voice.title.short", &[("title", title)]), th.text_3).truncate(),
                    ),
                None => who.grow(1.0).min_w(0.0),
            };
            let mut row = row()
                .key(format!("occupant-{user}"))
                // Tab gets to the person, Return opens their card, as with
                // the web client's `<button>`.
                .reachable()
                .label(name.clone())
                .center_y()
                .gap(S2)
                .h(if showing.is_some() {
                    H_ICON + TEXT_S.line_height
                } else {
                    H_ICON
                })
                .ml(S5)
                .px(S2)
                .radius(RADIUS_S)
                .child(parts::avatar(
                    Face {
                        user: &user,
                        name: &name,
                        picture: face,
                        size: 24.0,
                        online: true,
                        speaking,
                        bot: self.is_bot(key, &user),
                    },
                    th,
                ))
                .child(who);
            // Silenced by a moderator, or in a channel where they may not
            // speak: either way nothing of theirs is passed on.
            let quiet = if v.gagged {
                Some(t("sidebar.occupant.mutedByModerator"))
            } else if v.listen_only {
                Some(t("sidebar.occupant.listenOnly"))
            } else {
                None
            };
            if let Some(why) = quiet {
                row = row.child(
                    el().key(format!("gag-{user}"))
                        .help(why)
                        .child(icon("mic-off", 14.0, th.danger)),
                );
            } else if v.deafened {
                row = row.child(
                    el().key(format!("deaf-{user}"))
                        .help(t("sidebar.occupant.deafened"))
                        .child(icon("headphones-off", 14.0, th.text_3)),
                );
            } else if v.muted {
                row = row.child(
                    el().key(format!("mute-{user}"))
                        .help(t("sidebar.occupant.muted"))
                        .child(icon("mic-off", 14.0, th.text_3)),
                );
            }
            if v.screen || v.camera {
                row = row.pr(S1);
            }
            if v.screen {
                if here && !mine {
                    let u = user.clone();
                    row = row.child(
                        screen_button(format!("watch-{user}"), &name, watching, th)
                            .on_press(move |s: &mut Client| s.toggle_watch(Some(u.clone()))),
                    );
                } else {
                    let label = match v.viewers.len() {
                        0 => t("people.viewers.none"),
                        n => format!("{} · {n}", t("sidebar.occupant.sharing")),
                    };
                    row =
                        row.child(quiet_mark(format!("sharing-{user}"), "screen", th).help(label));
                }
            }
            if v.camera {
                if here && !mine {
                    let u = user.clone();
                    let watching = self.cameras.contains(&user);
                    let words = tp(
                        if watching {
                            "voice.camera.stop"
                        } else {
                            "voice.camera.watch"
                        },
                        &[("name", &name)],
                    );
                    row = row.child(
                        parts::icon_btn_sized(
                            format!("camera-{user}"),
                            "camera",
                            SIGN_ICON,
                            if watching { th.accent } else { th.text_3 },
                            th,
                        )
                        .size(SIGN_BOX.0, SIGN_BOX.1)
                        .named(words)
                        .checked(watching)
                        .on_press(move |s: &mut Client| s.toggle_camera_watch(&u)),
                    );
                } else {
                    // As large and in the same place as the button of the
                    // others.
                    row = row.child(
                        quiet_mark(format!("filming-{user}"), "camera", th)
                            .help(t("sidebar.occupant.camera")),
                    );
                }
            }
            // Whoever sits here opens their card beside the row (their
            // volume is in it, in one's own call), and their menu.
            {
                let anchor = format!("occupant-{user}");
                let by = self
                    .card
                    .as_ref()
                    .filter(|c| c.server == key)
                    .and_then(|_| self.card_by(&anchor));
                let (open, pinned) = (by.is_some(), by == Some(true));
                let (k, u, k2, u2) = (key.to_owned(), user.clone(), key.to_owned(), user.clone());
                let anchor2 = anchor.clone();
                row = row
                    .cursor(Cursor::Pointer)
                    .hover_fill(th.surface)
                    .expanded(open)
                    .has_popup(rune::HasPopup::Dialog)
                    .press_on_down()
                    .on_press(move |s: &mut Client| {
                        // One that only passed by is kept.
                        if pinned {
                            s.card = None;
                        } else {
                            let anchor = super::members::CardAnchor::Key(format!("occupant-{u}"));
                            s.open_card(&k, &u, anchor);
                        }
                    })
                    .on_secondary_press(move |s: &mut Client, p, _tx| {
                        s.open_person_menu(&k2, &u2, (p.x, p.y), Some(&anchor2));
                    });
                if open {
                    row = row.fill(th.surface);
                }
                // A rest of the pointer opens it too.
                row = super::card::rests(row, key, &user, &anchor);
            }
            out.push(row);
        }
        out
    }

    /// Voice that did not come, or ended: a panel that says "Voice
    /// unavailable" with the reason and a way to dismiss it where the call
    /// failed, a note that a click puts away where it ended on purpose
    /// (`Sidebar.svelte`).
    fn voice_failure_panel(&self) -> Option<El> {
        let th = &self.th;
        let (text, failed) = self.voice_failure.clone()?;
        if !failed {
            return Some(
                col()
                    .key("voice-note")
                    .mx(S2)
                    .padding(S3)
                    .radius(RADIUS)
                    .fill(th.surface)
                    .cursor(Cursor::Pointer)
                    .reachable()
                    .named(t("sidebar.dismiss"))
                    .child(parts::hint(text, th))
                    .on_press(|s: &mut Client| s.voice_failure = None),
            );
        }
        Some(
            col()
                .key("voice-failed")
                .mx(S2)
                .pt(S3)
                .px(S2)
                .pb(S2)
                .radius(RADIUS)
                .fill(th.surface)
                .gap(S1)
                .child(
                    col()
                        .px(S2)
                        .child(small(t("sidebar.voice.unavailable"), th.danger))
                        .child(parts::hint(text, th)),
                )
                .child(
                    row().justify_end().child(
                        parts::icon_btn("voice-dismiss", "x", false, th)
                            .named(t("sidebar.dismiss"))
                            .on_press(|s: &mut Client| s.voice_failure = None),
                    ),
                ),
        )
    }

    /// Why the server passes on nothing of this person in the call, if so
    /// (`silenced` of the web client): a moderator's mute, or a channel
    /// one may only listen in, which an older server says as the first.
    pub(super) fn silenced(&self) -> Option<String> {
        let server = self.voice.server.as_deref()?;
        let channel = self.voice.channel.as_deref()?;
        let st = self.server(server)?.state.as_ref()?;
        let v = st.voice.get(&st.me.id)?;
        if v.channel.as_deref() != Some(channel) {
            return None;
        }
        let may_speak = st.channel(channel).is_none_or(|c| c.can("speak"));
        if v.listen_only || !may_speak {
            Some(t("sidebar.voice.listenOnly"))
        } else if v.gagged {
            Some(t("sidebar.occupant.mutedByModerator"))
        } else {
            None
        }
    }

    /// The channel lets one share a screen, and what is sent is passed on.
    pub(super) fn may_share(&self) -> bool {
        let (Some(server), Some(channel)) =
            (self.voice.server.as_deref(), self.voice.channel.as_deref())
        else {
            return false;
        };
        self.server(server)
            .and_then(|s| s.state.as_ref())
            .and_then(|st| st.channel(channel))
            .is_some_and(|c| c.can("share"))
            && self.silenced().is_none()
    }

    /// The call: how it is, where it is, and its buttons.
    fn voice_panel(&self, cx: &mut Cx<Client>) -> Option<El> {
        let Some(channel) = self.voice.channel.clone() else {
            return self.voice_failure_panel();
        };
        let server = self.voice.server.clone()?;
        let th = &self.th;
        // Whether the server passes on nothing of this person, and why.
        let silenced = self.silenced();
        // What waits for the call to be back reaches nobody meanwhile: its
        // button says that it is on, and this that the call is away.
        let sharing = self.voice.connected && self.voice.sharing;
        let filming = self.voice.connected && self.voice.camera;
        let (status, live) = if sharing && filming {
            (t("sidebar.voice.both"), true)
        } else if sharing {
            (t("sidebar.voice.sharing"), true)
        } else if filming {
            (t("sidebar.voice.cameraOn"), true)
        } else if self.voice.connected
            && let Some(why) = silenced.clone()
        {
            (why, true)
        } else if self.voice.connected {
            (t("sidebar.voice.connected"), true)
        } else if self.server(&server).is_some_and(|s| {
            matches!(
                s.status,
                ConnStatus::Reconnecting | ConnStatus::Offline { .. }
            )
        }) {
            (t("sidebar.voice.reconnecting"), false)
        } else {
            (t("sidebar.voice.connecting"), false)
        };
        // The channel, and the server where it is not the one in view.
        let place = self
            .server(&server)
            .map(|s| {
                let name = s
                    .state
                    .as_ref()
                    .and_then(|st| st.channel(&channel))
                    .map(|c| cut(&c.name, 48))
                    .unwrap_or_default();
                if self.active.as_deref() == Some(server.as_str()) {
                    name
                } else {
                    format!("{name} · {}", s.name())
                }
            })
            .unwrap_or_default();
        let muted = self.muted;
        let deafened = self.deafened;
        // What the microphone does, said before the place while the call
        // is made: what the buttons below show is said in words too.
        let mic = (self.voice.connected && silenced.is_none()).then_some(if deafened {
            Mic::Deafened
        } else if muted {
            Mic::Muted
        } else {
            Mic::On
        });
        let board = self.server(&server).is_some_and(|s| s.has("sound"));
        let sharing = self.voice.sharing;
        let quiet = silenced.is_some();
        // Not a switch while nobody can hear us: it says why, shows the
        // microphone off, and the microphone is not taken either.
        let mic_button = parts::icon_btn(
            "mute",
            if muted || quiet { "mic-off" } else { "mic" },
            muted,
            th,
        )
        .named(match &silenced {
            Some(why) => why.clone(),
            None if muted => t("sidebar.voice.unmute"),
            None => t("sidebar.voice.mute"),
        })
        .checked(muted);
        let mic_button = if quiet {
            mic_button
                .disabled(true)
                .opacity(0.5)
                .cursor(Cursor::Default)
        } else {
            mic_button.on_press(|s: &mut Client| s.toggle_mute())
        };
        // Where the channel does not let one share, or what is sent is not
        // passed on, and while the call is not made.
        let no_share = !sharing && !self.may_share();
        let share_off = !self.voice.connected || no_share;
        let mut buttons = row().justify_between().child(mic_button).child(
            parts::icon_btn(
                "deafen",
                if deafened {
                    "headphones-off"
                } else {
                    "headphones"
                },
                deafened,
                th,
            )
            .named(if deafened {
                t("sidebar.voice.undeafen")
            } else {
                t("sidebar.voice.deafen")
            })
            .checked(deafened)
            .on_press(|s: &mut Client| s.toggle_deafen()),
        );
        if board {
            buttons = buttons.child({
                // Taken as drawn: a press here first closes the board,
                // as a press anywhere beside it does.
                let open = self.board_open;
                let button = parts::icon_btn_c(
                    "soundboard",
                    "music",
                    // Lit in the accent while a sound plays, as the web's
                    // `.sharing`; red as `.on` while it is open.
                    // `.on` while it is open: lit and on a fill, not in
                    // the red of what is switched off (native: the web's
                    // red reads as an alarm here).
                    if self.board_playing.is_some() {
                        th.accent
                    } else if open {
                        th.text
                    } else {
                        th.text_3
                    },
                    th,
                )
                .named(t("sidebar.voice.soundboard"))
                .expanded(open)
                .press_on_down()
                .on_press(move |s: &mut Client| s.board_open = !open);
                if open { button.fill(th.fill) } else { button }
            });
        }
        let share_button = parts::icon_btn_c(
            "share",
            "screen",
            if sharing { th.live } else { th.text_3 },
            th,
        )
        .named(if sharing {
            t("sidebar.voice.stopShare")
        } else if no_share {
            t("sidebar.voice.noShare")
        } else {
            t("sidebar.voice.share")
        });
        // A share that runs can always be stopped.
        let share_button = if share_off && !sharing {
            share_button
                .disabled(true)
                .opacity(0.5)
                .cursor(Cursor::Default)
        } else {
            share_button
                // What a browser asks when a share starts is chosen here,
                // also while one runs.
                .on_secondary_press(|s: &mut Client, p, _tx| {
                    s.menu = Some(Menu {
                        at: Some((p.x, p.y)),
                        kind: MenuKind::Share,
                    });
                    s.hear_programs();
                })
                // A share ends at once; one starts from the menu, which
                // asks what is shared, as on the web. Taken as drawn: the
                // press first closes a menu that is open.
                .press_on_down()
                .on_press({
                    let open = matches!(
                        &self.menu,
                        Some(Menu {
                            at: None,
                            kind: MenuKind::Share
                        })
                    );
                    move |s: &mut Client| {
                        if sharing {
                            s.toggle_share();
                        } else if !open {
                            s.menu = Some(Menu {
                                at: None,
                                kind: MenuKind::Share,
                            });
                            s.share_more = false;
                            s.hear_programs();
                        }
                    }
                })
        };
        // Hanging up in the red of what ends something, a little apart
        // from the switches before it.
        // A guest shares nothing, and is not offered to.
        let guest = self.server(&server).is_some_and(|s| s.is_guest());
        buttons = buttons.children(self.camera_button());
        buttons = buttons.children((!guest).then_some(share_button)).child(
            el().key("leave")
                .role("button")
                .focusable(true)
                .press_on_return()
                .center()
                .size(H_ICON, H_ICON)
                .ml(S2)
                .radius(RADIUS_S)
                .hover_fill(th.danger_soft)
                .cursor(Cursor::Pointer)
                .child(icon("hangup", 18.0, th.danger))
                .named(t("sidebar.voice.leave"))
                .on_press(|s: &mut Client| s.send(Cmd::LeaveVoice)),
        );
        let mut panel = col()
            .key("voice-panel")
            .mx(S2)
            .pt(S3)
            .px(S2)
            .pb(S2)
            .radius(RADIUS)
            .fill(th.surface)
            .gap(S1)
            .child(
                col()
                    .px(S2)
                    .child(small(status, if live { th.live } else { th.text_2 }))
                    .child(
                        small(mic_place(mic, &place), th.text_3)
                            .key("voice-place")
                            .truncate(),
                    )
                    // What the share sends, as the web client says it.
                    .children(self.share_stats.as_ref().map(|stats| {
                        small(super::share_line(stats), th.text_3)
                            .key("share-stats")
                            .truncate()
                            .help(super::share_detail(stats))
                    })),
            )
            .child(buttons)
            .children(self.own_preview(cx));
        for missing in [&self.voice.no_input, &self.voice.no_output]
            .into_iter()
            .flatten()
        {
            panel = panel.child(parts::hint(cut(missing, 200), th));
        }
        Some(panel)
    }

    /// Oneself, at the foot of the column: opens the settings.
    fn me_bar(&self, _cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        // Who goes to the server in view.
        let shown = self.self_in_view();
        let user = match &self.active {
            Some(key) => self.me_on(key),
            None => shown.id.clone(),
        };
        let name = cut(&shown.name, 32);
        let face = self
            .active
            .as_ref()
            .and_then(|key| self.face(key, &user))
            .or_else(|| self.own.avatar_of(&user));
        let speaking = self.levels.get(&user).copied().unwrap_or(0.0) > 0.5;
        // `.foot`: oneself, and beside it (not in it) the collection.
        let me = row()
            .key("me")
            .reachable()
            .hover_group()
            .grow(1.0)
            .min_w(0.0)
            .h(48.0)
            .px(S2)
            .radius(RADIUS_S)
            .center_y()
            .gap(S3)
            .cursor(Cursor::Pointer)
            .hover_fill(th.fill)
            .help(t("sidebar.user.settings"))
            .child(parts::avatar(
                Face {
                    user: &user,
                    name: &name,
                    picture: face,
                    size: 32.0,
                    online: true,
                    speaking,
                    bot: false,
                },
                th,
            ))
            .child(
                parts::words(name.clone(), th.text)
                    .truncate()
                    .help_when_truncated(name.clone())
                    .grow(1.0)
                    .min_w(0.0),
            )
            // The gear shows while the line is pointed at.
            .child(
                el().group_opacity(0.0, 1.0)
                    .child(icon("sliders", 16.0, th.text_3)),
            )
            .on_press_tx(|s: &mut Client, tx| {
                let dialog = super::settings::SettingsDialog::new(s);
                s.open(Dialog::Settings(dialog), tx);
            });
        row()
            .key("foot")
            .mx(S2)
            .my(S2)
            .center_y()
            .gap(S1)
            .child(me)
            .children(self.collection_button())
    }

    /// What a server's menu offers, as the web client's does.
    pub(super) fn server_menu(&self, key: &str, _cx: &mut Cx<Client>) -> Vec<El> {
        let th = &self.th;
        let Some(s) = self.server(key) else {
            return Vec::new();
        };
        let mut items = Vec::new();
        // Its entries in groups, a line between each two (none before the
        // first): what is shared, the channels, the server's settings,
        // its address, and leaving it, set apart in red at the end.
        let mut groups: Vec<Vec<El>> = Vec::new();
        let mut group = |items: &mut Vec<El>| {
            if !items.is_empty() {
                groups.push(std::mem::take(items));
            }
        };
        let connected = s.status == ConnStatus::Online;
        let owner = s.role() == Role::Owner;
        let managed = s.has("files")
            && s.state
                .as_ref()
                .is_some_and(|st| super::chat_channels(st).any(|c| c.can("manage_messages")));
        // Words only, lined up with the server's name above them.
        let item = |id: &'static str, _icon: &'static str, label: String, danger: bool| {
            parts::menu_item(id, None, label, danger, th).px(S2)
        };
        let k = key.to_owned();
        if connected && s.can_invite() {
            let k = k.clone();
            items.push(
                item("m-invite", "link", t("sidebar.menu.invite"), false)
                    .on_press_tx(move |this: &mut Client, tx| this.open_invite(k.clone(), tx)),
            );
        }
        if connected && managed {
            let k = k.clone();
            items.push(
                item("m-files", "file", t("sidebar.menu.files"), false).on_press_tx(
                    move |this: &mut Client, tx| {
                        this.open_files(FileBrowser::new(k.clone(), None), tx)
                    },
                ),
            );
        }
        group(&mut items);
        if connected && s.can_manage() {
            for (id, kind, label) in [
                (
                    "m-new-text",
                    ChannelKind::Text,
                    t("sidebar.channel.newText"),
                ),
                (
                    "m-new-voice",
                    ChannelKind::Voice,
                    t("sidebar.channel.newVoice"),
                ),
            ] {
                let k = k.clone();
                items.push(item(id, "plus", label, false).on_press_tx(
                    move |this: &mut Client, tx| {
                        let d = CreateChannel::new(k.clone(), kind);
                        this.open(Dialog::CreateChannel(d), tx);
                    },
                ));
            }
        }
        group(&mut items);
        if connected && owner {
            let k = k.clone();
            items.push(
                item(
                    "m-server",
                    "sliders",
                    t("sidebar.menu.serverSettings"),
                    false,
                )
                .on_press_tx(move |this: &mut Client, tx| {
                    let d = super::dialogs::ServerSettings::new(this, k.clone());
                    this.open(Dialog::ServerSettings(d), tx);
                }),
            );
        }
        if connected && s.can_manage() && s.has("acl") {
            let k = k.clone();
            items.push(
                item("m-groups", "users", t("sidebar.menu.groups"), false).on_press_tx(
                    move |this: &mut Client, tx| {
                        let d = super::dialogs::Groups::new(k.clone());
                        this.open(Dialog::Groups(d), tx);
                    },
                ),
            );
        }
        if connected && s.can_moderate() {
            let k = k.clone();
            items.push(
                item(
                    "m-moderation",
                    "shield",
                    t("sidebar.menu.moderation"),
                    false,
                )
                .on_press_tx(move |this: &mut Client, tx| {
                    let d = super::dialogs::Moderation::new(this, k.clone());
                    this.open(Dialog::Moderation(d), tx);
                }),
            );
        }
        if connected && s.has("read") {
            let k = k.clone();
            items.push(
                item(
                    "m-notify",
                    "speaker",
                    t("sidebar.menu.notifications"),
                    false,
                )
                .on_press_tx(move |this: &mut Client, tx| {
                    this.open(
                        Dialog::Notifications(super::dialogs::Notify {
                            server: k.clone(),
                            open: None,
                        }),
                        tx,
                    )
                }),
            );
        }
        group(&mut items);
        {
            let k = k.clone();
            items.push(
                item("m-copy", "copy", t("sidebar.menu.copyAddress"), false).on_press_tx(
                    move |this: &mut Client, tx| {
                        tx.copy(k.clone());
                        this.menu = None;
                    },
                ),
            );
        }
        group(&mut items);
        let name = s.name();
        if connected && s.has("act") && !owner {
            let (k, n) = (k.clone(), name.clone());
            items.push(
                item("m-leave", "logout", t("sidebar.menu.leaveServer"), true).on_press_tx(
                    move |this: &mut Client, tx| {
                        let confirm = Confirm {
                            title: tp("sidebar.confirm.leaveTitle", &[("name", &n)]),
                            body: t("sidebar.confirm.leaveBody"),
                            action: t("sidebar.confirm.leave"),
                            danger: true,
                            then: Then::Leave(k.clone()),
                        };
                        this.open(Dialog::Confirm(confirm), tx);
                    },
                ),
            );
        }
        let (k, n) = (k.clone(), name);
        items.push(
            item("m-remove", "x", t("sidebar.menu.removeFromList"), true).on_press_tx(
                move |this: &mut Client, tx| {
                    let confirm = Confirm {
                        title: tp("sidebar.confirm.removeTitle", &[("name", &n)]),
                        body: t("sidebar.confirm.removeBody"),
                        action: t("common.remove"),
                        danger: true,
                        then: Then::Remove(k.clone()),
                    };
                    this.open(Dialog::Confirm(confirm), tx);
                },
            ),
        );
        group(&mut items);
        let mut all = Vec::new();
        for (i, entries) in groups.into_iter().enumerate() {
            if i > 0 {
                all.push(parts::menu_line(th));
            }
            all.extend(entries);
        }
        all
    }
}

/// What marks a channel that guests are let into, for those who are none.
fn guests_mark(th: &Theme) -> El {
    small(t("native.guests.mark"), th.text_3)
        .nowrap()
        .help(t("native.guests.markHint"))
}

/// A channel's name in its row, cut short where it is long; the whole of
/// it then shows while the pointer rests on it.
fn row_name(name: String, strong: bool, th: &Theme) -> El {
    parts::words(name.clone(), if strong { th.text } else { th.text_2 })
        .truncate()
        .help_when_truncated(name)
        .grow(1.0)
        .min_w(0.0)
}

/// `.section-head`: the label of a list of channels, and what adds to it
/// where one may, shown while the line is pointed at. `apart` is a section
/// below another, 16 pixels from it.
fn section_with_add(label: String, add: Option<El>, apart: bool, th: &Theme) -> El {
    let mut head = row().hover_group().center_y().h(H_ICON).pl(S2);
    if apart {
        head = head.mt(S4);
    }
    head.child(small(label, th.text_3).grow(1.0))
        .children(add.map(|a| el().mr(S1).group_opacity(0.0, 1.0).child(a)))
}

/// The height of a folded banner (`.banner.folded`).
const BANNER_FOLDED: f32 = 16.0;

/// The height of the server's picture above the channels: as wide as the
/// list is (the sidebar less a margin of 8 each side), in the picture's
/// own shape (`height: auto`), and never above 45 % of the window (`max-height:
/// 45dvh`), so that a very tall one does not push the channels away. A
/// picture of no size gets a square.
fn banner_height(width: u32, height: u32, window: f32) -> f32 {
    let wide = SIDEBAR - 2.0 * S2;
    let window = if window.is_finite() && window > 0.0 {
        window
    } else {
        860.0
    };
    let own = if width > 0 && height > 0 {
        wide * height as f32 / width as f32
    } else {
        wide
    };
    own.clamp(1.0, window * 0.45)
}

#[cfg(test)]
mod banner_tests {
    use super::*;

    #[test]
    fn the_banner_is_as_high_as_the_picture_is_in_its_shape_and_no_more() {
        // 240 wide: a picture twice as wide as high is 120 high.
        assert_eq!(banner_height(480, 240, 1000.0), 120.0);
        // Square: as high as wide, if the window allows.
        assert_eq!(banner_height(100, 100, 1000.0), 240.0);
        // Very tall: held to 45 % of the window.
        assert_eq!(banner_height(100, 10_000, 1000.0), 450.0);
        assert_eq!(banner_height(100, 10_000, 600.0), 270.0);
        // Very flat is not nothing; a picture of no size is a square.
        assert_eq!(banner_height(10_000, 1, 1000.0), 1.0);
        assert_eq!(banner_height(0, 0, 1000.0), 240.0);
        // A window that is no size is not believed.
        assert_eq!(banner_height(100, 10_000, f32::NAN), 387.0);
    }
}

/// How a voice channel's chat button tells what is written there: lit
/// (`strong`) while it is open or has something new, and a dot for what is
/// unread and not counted as mentions. What is open is being read, as a
/// text channel's row: no dot there.
pub(super) fn chat_marks(open: bool, unread: bool, mentions: u32) -> (bool, bool) {
    let unread = unread && !open;
    (open || unread || mentions > 0, unread && mentions == 0)
}

/// What the microphone does in a call, as the voice panel says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mic {
    On,
    Muted,
    Deafened,
}

/// The voice panel's second line: the microphone's state where there is
/// one to say, then the place ("Mic on · Lounge").
pub(super) fn mic_place(mic: Option<Mic>, place: &str) -> String {
    let state = match mic {
        None => return place.to_owned(),
        Some(Mic::On) => t("native.voice.micOn"),
        Some(Mic::Muted) => t("native.voice.muted"),
        Some(Mic::Deafened) => t("native.voice.deafened"),
    };
    if place.is_empty() {
        state
    } else {
        format!("{state} · {place}")
    }
}

/// The sign of a shared screen or a camera beside a name in a voice channel,
/// and the box it stands in (`.screen` in `Sidebar.svelte`): the same where it is a
/// button and where it only says so, so that the signs of several people
/// stand in one line. The accent is for what is being watched.
const SIGN_ICON: f32 = 16.0;
const SIGN_BOX: (f32, f32) = (28.0, H_SMALL);

/// The sign as a button, in one's own call: watch what `name` shares, or
/// stop watching it. Its name is the long words, the tooltip the short ones.
fn screen_button(key: String, name: &str, watching: bool, th: &Theme) -> El {
    let who = [("name", name)];
    let (colour, label, help) = if watching {
        (
            th.accent,
            tp("sidebar.screen.stopWatching", &who),
            t("sidebar.screen.stopWatchingShort"),
        )
    } else {
        (
            th.text_3,
            tp("sidebar.screen.watch", &who),
            t("sidebar.screen.watchShort"),
        )
    };
    parts::icon_btn_sized(key, "screen", SIGN_ICON, colour, th)
        .size(SIGN_BOX.0, SIGN_BOX.1)
        .label(label)
        .help(help)
        .checked(watching)
}

/// The sign alone, where one cannot watch: another call, or oneself.
fn quiet_mark(key: String, name: &str, th: &Theme) -> El {
    el().key(key)
        .center()
        .size(SIGN_BOX.0, SIGN_BOX.1)
        .child(icon(name, SIGN_ICON, th.text_3))
}

#[cfg(test)]
mod nav_tests {
    use super::*;

    /// Who shares a screen has the same sign whether it can be pressed or
    /// not, and only a screen that is watched has it in the accent.
    #[test]
    fn the_sign_of_a_shared_screen_is_one_sign() {
        fn theme() -> Theme {
            Theme::new(&Look::default(), true)
        }
        fn view(_: &(), _: &mut Cx<()>) -> El {
            let th = theme();
            col()
                .child(quiet_mark("mark".into(), "screen", &th))
                .child(screen_button("watch".into(), "Mo", false, &th))
                .child(screen_button("watched".into(), "Mo", true, &th))
        }
        let spec = rune::AppSpec::new("signs", (200.0, 200.0), || (), view);
        let mut rt = rune::App::new(spec).headless_runtime((200.0, 200.0), rune::Env::default());
        rt.frame(0.0);
        let drawn = rt.elements();
        // The box, the icon in it (from the box's corner) and its colour.
        let sign = |key: &str| {
            let at = drawn
                .iter()
                .position(|e| e.key.as_deref() == Some(key))
                .unwrap();
            let (outer, icon) = (drawn[at].rect, &drawn[at + 1]);
            assert!(icon.path.starts_with(&drawn[at].path), "{}", icon.path);
            (
                [outer[0], outer[2], outer[3]],
                [
                    icon.rect[0] - outer[0],
                    icon.rect[1] - outer[1],
                    icon.rect[2],
                    icon.rect[3],
                ],
                icon.text_color,
            )
        };
        let (mark, watch, watched) = (sign("mark"), sign("watch"), sign("watched"));
        assert_eq!(mark.0, [0.0, 28.0, 28.0]);
        assert_eq!(mark.1, [6.0, 6.0, 16.0, 16.0]);
        assert_eq!(mark, watch);
        assert_eq!((watched.0, watched.1), (mark.0, mark.1));
        let th = theme();
        assert_eq!(mark.2, Some(th.text_3));
        assert_eq!(watched.2, Some(th.accent));
        assert_ne!(mark.2, watched.2);
    }

    #[test]
    fn an_open_voice_chat_shows_no_dot() {
        // Open: lit, and nothing unread to mark.
        assert_eq!(chat_marks(true, true, 0), (true, false));
        // Elsewhere: lit with a dot.
        assert_eq!(chat_marks(false, true, 0), (true, true));
        // Mentions are counted, not dotted.
        assert_eq!(chat_marks(false, true, 2), (true, false));
        assert_eq!(chat_marks(false, false, 0), (false, false));
    }

    #[test]
    fn the_voice_panel_says_what_the_microphone_does() {
        // In whichever language the tests run in.
        let (on, muted, deaf) = (
            t("native.voice.micOn"),
            t("native.voice.muted"),
            t("native.voice.deafened"),
        );
        assert_ne!(on, "native.voice.micOn");
        assert_eq!(mic_place(Some(Mic::On), "Lounge"), format!("{on} · Lounge"));
        assert_eq!(
            mic_place(Some(Mic::Muted), "Lounge"),
            format!("{muted} · Lounge")
        );
        assert_eq!(
            mic_place(Some(Mic::Deafened), "Lounge"),
            format!("{deaf} · Lounge")
        );
        assert_eq!(mic_place(Some(Mic::On), ""), on);
        // Not in the call yet: the place alone.
        assert_eq!(mic_place(None, "Lounge"), "Lounge");
    }
}
