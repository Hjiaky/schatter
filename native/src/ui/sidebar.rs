//! The column beside the rail (`Sidebar.svelte`): the server's name and
//! its menu, its picture, conversations between two, text and voice
//! channels with who is in voice, the panel of the call, and oneself.

use gpui::{
    AnyElement, Context, IntoElement, MouseButton, SharedString, Window, div, img, prelude::*, px,
};
use schatter_core::wire::{ChannelKind, Role};

use super::dialogs::{ChannelSettings, Confirm, CreateChannel, FileBrowser, Then};
use super::i18n::{t, tn, tp};
use super::icons::icon;
use super::parts::{self, Face, tip};
use super::theme::*;
use super::{Client, Dialog, Menu, MenuKind, cut};
use crate::fetch::Wanted;
use crate::net::{Cmd, ConnStatus};

impl Client {
    pub(super) fn sidebar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let th = theme(cx).clone();
        let column = div()
            .w(SIDEBAR)
            .flex_none()
            .h_full()
            .bg(th.surface_side)
            .flex()
            .flex_col();
        let Some(key) = self.active.clone() else {
            return column
                .child(div().flex_1())
                .children(self.games_bar(cx))
                .children(self.soundboard(cx))
                .children(self.voice_panel(window, cx))
                .child(self.me_bar(cx));
        };
        let header = self.server_header(&key, cx);
        let banner = self.banner(&key, cx);
        let list = self.channel_list(&key, cx);
        column
            .child(header)
            .children(banner)
            .child(list)
            .children(self.games_bar(cx))
            .children(self.soundboard(cx))
            .children(self.voice_panel(window, cx))
            .child(self.me_bar(cx))
    }

    fn server_header(&mut self, key: &str, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let th = theme(cx).clone();
        let name = self.server(key).map(|s| s.name()).unwrap_or_default();
        let menu_key = key.to_owned();
        let hover = th.fill;
        div()
            .id("server-name")
            .h(px(56.))
            .flex_none()
            .px(S4)
            .flex()
            .items_center()
            .gap(S2)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(SharedString::from(name)),
            )
            .child(icon("chevron", px(18.), th.text_3))
            .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                let at = e.position();
                this.menu = Some(Menu {
                    at: gpui::point(at.x, px(56.)),
                    kind: MenuKind::Server(menu_key.clone()),
                });
                cx.notify();
            }))
    }

    /// The server's picture above its channels, folded if one wants.
    fn banner(&mut self, key: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let hash = self.server(key)?.state.as_ref()?.server.icon.clone()?;
        let folded = self.prefs.banner_folded;
        let picture = self.picture(Wanted::Avatar {
            server: key.to_owned(),
            hash,
        })?;
        let th = theme(cx).clone();
        Some(
            div()
                .id("banner")
                .flex_none()
                .px(S3)
                .pb(S2)
                .cursor_pointer()
                .tooltip(tip(if folded {
                    t("sidebar.banner.show")
                } else {
                    t("sidebar.banner.hide")
                }))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.prefs.banner_folded = !this.prefs.banner_folded;
                    this.save_prefs();
                    cx.notify();
                }))
                .child(if folded {
                    div()
                        .h(px(6.))
                        .rounded(RADIUS_XS)
                        .bg(th.fill)
                        .into_any_element()
                } else {
                    img(picture)
                        .w_full()
                        .h(px(120.))
                        .rounded(RADIUS)
                        .object_fit(gpui::ObjectFit::Cover)
                        .into_any_element()
                })
                .into_any_element(),
        )
    }

    fn channel_list(&mut self, key: &str, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let th = theme(cx).clone();
        let mut list = div()
            .id("channels")
            .flex_1()
            .min_h_0()
            .px(S2)
            .pb(S3)
            .flex()
            .flex_col()
            .gap(px(2.))
            .overflow_y_scroll();
        let Some(s) = self.server(key) else {
            return list;
        };
        if s.status == ConnStatus::Reconnecting {
            list = list.child(
                div()
                    .px(S2)
                    .py(S1)
                    .text_size(FS_S)
                    .text_color(th.danger)
                    .child(tp("sidebar.conn.offline", &[("name", &cut(&s.name(), 48))])),
            );
        }
        let Some(state) = &s.state else { return list };
        let selected = s.selected.clone();
        let can_manage = s.can_manage();
        let acl = s.has("acl");
        let files = s.has("files");
        let me = state.me.id.clone();

        // Conversations between two, newest first.
        let mut dms: Vec<_> = state.dms.iter().take(200).cloned().collect();
        dms.sort_by_key(|d| std::cmp::Reverse(d.last_seq));
        let dm_rows: Vec<(String, String, bool)> = dms
            .iter()
            .map(|d| {
                (
                    d.channel.clone(),
                    d.peer.clone(),
                    d.read_seq.is_none_or(|r| r < d.last_seq)
                        || s.eph_unseen.contains_key(&d.channel),
                )
            })
            .collect();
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
                )
            })
            .collect();
        let voice: Vec<_> = state
            .channels_of(ChannelKind::Voice)
            .take(200)
            .map(|c| (c.id.clone(), cut(&c.name, 64)))
            .collect();
        let names: Vec<(String, String)> = dm_rows
            .iter()
            .map(|(_, peer, _)| (peer.clone(), cut(&state.name_of(peer), 64)))
            .collect();

        if !dm_rows.is_empty() {
            list = list.child(parts::section(t("sidebar.section.directMessages"), cx));
            for ((channel, peer, unread), (_, name)) in dm_rows.into_iter().zip(names) {
                let active = selected.as_deref() == Some(channel.as_str());
                let face = self.face(key, &peer);
                let row = self
                    .channel_row(&channel, active, cx)
                    .child(parts::avatar(
                        Face {
                            user: &peer,
                            name: &name,
                            picture: face,
                            size: px(22.),
                            online: true,
                            speaking: false,
                        },
                        cx,
                    ))
                    .child(row_name(name, active || unread, cx))
                    .when(unread && !active, |d| d.child(parts::count(1, cx)));
                list = list.child(row);
            }
        }

        let add_key = key.to_owned();
        list = list.child(section_with_add(
            t("sidebar.section.text"),
            can_manage.then(|| {
                parts::icon_btn("new-text", "plus", false, cx)
                    .size(px(22.))
                    .tooltip(tip(t("sidebar.channel.newText")))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let d = CreateChannel::new(add_key.clone(), ChannelKind::Text, window, cx);
                        this.open(Dialog::CreateChannel(d), cx);
                    }))
            }),
            cx,
        ));
        for (id, name, restricted, mentions, unread, managed) in text {
            let active = selected.as_deref() == Some(id.as_str());
            let group = SharedString::from(format!("chan-{id}"));
            let mut row = self
                .channel_row(&id, active, cx)
                .group(group.clone())
                .child(div().text_color(th.text_3).child(icon(
                    if restricted { "lock" } else { "hash" },
                    px(16.),
                    th.text_3,
                )))
                .child(row_name(name.clone(), active || unread, cx));
            // Controls that appear when the row is pointed at (L5).
            let mut tools = div()
                .flex()
                .invisible()
                .group_hover(group.clone(), |s| s.visible());
            if files && managed {
                let (k, c) = (key.to_owned(), id.clone());
                tools = tools.child(
                    parts::icon_btn(SharedString::from(format!("files-{id}")), "file", false, cx)
                        .size(px(24.))
                        .tooltip(tip(tp("sidebar.channel.files", &[("name", &name)])))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let d = FileBrowser::new(k.clone(), Some(c.clone()));
                            this.open_files(d, cx);
                        })),
                );
            }
            if can_manage && acl {
                let (k, c) = (key.to_owned(), id.clone());
                tools = tools.child(
                    parts::icon_btn(
                        SharedString::from(format!("set-{id}")),
                        "sliders",
                        false,
                        cx,
                    )
                    .size(px(24.))
                    .tooltip(tip(tp("sidebar.channel.settings", &[("name", &name)])))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let d = ChannelSettings::new(this, k.clone(), c.clone(), window, cx);
                        this.open(Dialog::ChannelSettings(d), cx);
                    })),
                );
            }
            if can_manage {
                tools = tools.child(self.delete_channel_btn(key, &id, &name, false, cx));
            }
            row = row.child(tools);
            if mentions > 0 {
                row = row.child(parts::count(mentions, cx));
            } else if unread && !active {
                row = row.child(parts::dot(cx));
            }
            list = list.child(row);
        }

        let add_key = key.to_owned();
        list = list.child(section_with_add(
            t("sidebar.section.voice"),
            can_manage.then(|| {
                parts::icon_btn("new-voice", "plus", false, cx)
                    .size(px(22.))
                    .tooltip(tip(t("sidebar.channel.newVoice")))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let d = CreateChannel::new(add_key.clone(), ChannelKind::Voice, window, cx);
                        this.open(Dialog::CreateChannel(d), cx);
                    }))
            }),
            cx,
        ));
        for (id, name) in voice {
            let here = self.voice.server.as_deref() == Some(key)
                && self.voice.channel.as_deref() == Some(id.as_str());
            let group = SharedString::from(format!("voice-{id}"));
            let (k, c) = (key.to_owned(), id.clone());
            let hover = th.fill;
            let mut row = div()
                .id(SharedString::from(format!("voice-{id}")))
                .group(group.clone())
                .flex()
                .items_center()
                .gap(S2)
                .h(px(34.))
                .px(S2)
                .rounded(RADIUS_S)
                .cursor_pointer()
                .text_color(if here { th.text } else { th.text_2 })
                .hover(move |s| s.bg(hover))
                .child(icon(
                    "speaker",
                    px(16.),
                    if here { th.live } else { th.text_3 },
                ))
                .child(row_name(name.clone(), here, cx))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_voice(Some((k.clone(), c.clone())));
                    cx.notify();
                }));
            if can_manage {
                row = row.child(
                    div()
                        .invisible()
                        .group_hover(group, |s| s.visible())
                        .child(self.delete_channel_btn(key, &id, &name, true, cx)),
                );
            }
            list = list.child(row);
            list = list.children(self.occupants(key, &id, here, &me, cx));
        }
        list
    }

    fn channel_row(
        &self,
        id: &str,
        active: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let th = theme(cx).clone();
        let hover = th.fill;
        let channel = id.to_owned();
        div()
            .id(SharedString::from(format!("text-{id}")))
            .flex()
            .items_center()
            .gap(S2)
            .h(px(34.))
            .px(S2)
            .rounded(RADIUS_S)
            .cursor_pointer()
            .when(active, |d| d.bg(th.fill))
            .when(!active, move |d| d.hover(move |s| s.bg(hover)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_channel(channel.clone(), window, cx);
            }))
    }

    fn delete_channel_btn(
        &self,
        key: &str,
        id: &str,
        name: &str,
        voice: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (k, c, n) = (key.to_owned(), id.to_owned(), name.to_owned());
        parts::icon_btn(SharedString::from(format!("del-{id}")), "trash", false, cx)
            .size(px(24.))
            .tooltip(tip(tp("sidebar.channel.delete", &[("name", name)])))
            .on_click(cx.listener(move |this, _, _, cx| {
                let confirm = Confirm {
                    title: tp("sidebar.confirm.deleteTitle", &[("name", &n)]),
                    body: if voice {
                        t("sidebar.confirm.deleteVoiceBody")
                    } else {
                        t("sidebar.confirm.deleteTextBody")
                    },
                    action: t("common.delete"),
                    danger: true,
                    then: Then::DeleteChannel {
                        server: k.clone(),
                        channel: c.clone(),
                    },
                };
                this.open(Dialog::Confirm(confirm), cx);
            }))
    }

    /// Who is in a voice channel, with what they do.
    fn occupants(
        &mut self,
        key: &str,
        channel: &str,
        here: bool,
        me: &str,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let Some(state) = self.server(key).and_then(|s| s.state.as_ref()) else {
            return Vec::new();
        };
        let people: Vec<_> = state
            .voices_in(channel)
            .take(100)
            .map(|v| (v.clone(), cut(&state.name_of(&v.user), 64)))
            .collect();
        let mut out = Vec::new();
        for (v, name) in people {
            let user = v.user.clone();
            let mine = user == me;
            let speaking = !v.muted && self.levels.get(&user).copied().unwrap_or(0.0) > 0.02;
            let face = self.face(key, &user);
            let watching = self.watching.contains(&user);
            let mut row = div()
                .id(SharedString::from(format!("occupant-{user}")))
                .flex()
                .items_center()
                .gap(S2)
                .h(px(30.))
                .pl(px(30.))
                .pr(S2)
                .rounded(RADIUS_S)
                .text_size(FS_S)
                .text_color(th.text_2)
                .child(parts::avatar(
                    Face {
                        user: &user,
                        name: &name,
                        picture: face,
                        size: px(22.),
                        online: true,
                        speaking,
                    },
                    cx,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(SharedString::from(name.clone())),
                );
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
                    div()
                        .id(SharedString::from(format!("gag-{user}")))
                        .text_color(th.danger)
                        .tooltip(tip(why))
                        .child(icon("mic-off", px(14.), th.danger)),
                );
            } else if v.deafened {
                row = row.child(
                    div()
                        .id(SharedString::from(format!("deaf-{user}")))
                        .text_color(th.text_3)
                        .tooltip(tip(t("sidebar.occupant.deafened")))
                        .child(icon("headphones-off", px(14.), th.text_3)),
                );
            } else if v.muted {
                row = row.child(
                    div()
                        .id(SharedString::from(format!("mute-{user}")))
                        .text_color(th.text_3)
                        .tooltip(tip(t("sidebar.occupant.muted")))
                        .child(icon("mic-off", px(14.), th.text_3)),
                );
            }
            if v.screen {
                if here && !mine {
                    let u = user.clone();
                    row = row.child(
                        parts::icon_btn(
                            SharedString::from(format!("watch-{user}")),
                            "screen",
                            false,
                            cx,
                        )
                        .size(px(24.))
                        .text_color(if watching { th.live } else { th.text_3 })
                        .tooltip(tip(if watching {
                            tp("sidebar.screen.stopWatching", &[("name", &name)])
                        } else {
                            tp("sidebar.screen.watch", &[("name", &name)])
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_watch(Some(u.clone()));
                            cx.notify();
                        })),
                    );
                } else {
                    let label = match v.viewers.len() {
                        0 => t("people.viewers.none"),
                        n => format!("{} · {n}", t("sidebar.occupant.sharing")),
                    };
                    row = row.child(
                        div()
                            .id(SharedString::from(format!("sharing-{user}")))
                            .text_color(th.live)
                            .tooltip(tip(label))
                            .child(icon("screen", px(14.), th.live)),
                    );
                }
            }
            if here && !mine {
                let u = user.clone();
                let hover = th.fill;
                row = row
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                        this.menu = Some(Menu {
                            at: e.position(),
                            kind: MenuKind::Volume(u.clone()),
                        });
                        cx.notify();
                    }));
            }
            out.push(row.into_any_element());
        }
        out
    }

    /// The call: how it is, where it is, and its buttons.
    fn voice_panel(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let channel = self.voice.channel.clone()?;
        let server = self.voice.server.clone()?;
        let th = theme(cx).clone();
        // Whether the server passes on nothing of this person, and why.
        let me = self.me.clone();
        let silenced = self
            .server(&server)
            .and_then(|s| s.state.as_ref())
            .and_then(|st| st.voice.get(&me))
            .and_then(|v| {
                if v.gagged {
                    Some(t("sidebar.occupant.mutedByModerator"))
                } else if v.listen_only {
                    Some(t("sidebar.voice.listenOnly"))
                } else {
                    None
                }
            });
        let (status, live) = if self.voice.sharing {
            (t("sidebar.voice.sharing"), true)
        } else if self.voice.connected
            && let Some(why) = silenced.clone()
        {
            (why, true)
        } else if self.voice.connected {
            (t("sidebar.voice.connected"), true)
        } else if self
            .server(&server)
            .is_some_and(|s| s.status == ConnStatus::Reconnecting)
        {
            (t("sidebar.voice.reconnecting"), false)
        } else {
            (t("sidebar.voice.connecting"), false)
        };
        let place = self
            .server(&server)
            .map(|s| {
                let name = s
                    .state
                    .as_ref()
                    .and_then(|st| st.channel(&channel))
                    .map(|c| cut(&c.name, 48))
                    .unwrap_or_default();
                format!("{name} · {}", s.name())
            })
            .unwrap_or_default();
        let muted = self.muted;
        let deafened = self.deafened;
        let board = self.server(&server).is_some_and(|s| s.has("sound"));
        let board_open = self.board_open;
        let sharing = self.voice.sharing;
        let mut panel = div()
            .flex_none()
            .mx(S2)
            .mb(S2)
            .p(S3)
            .rounded(RADIUS)
            .bg(th.fill)
            .flex()
            .flex_col()
            .gap(S2)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(FS_S)
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(if live { th.live } else { th.text_2 })
                            .child(status),
                    )
                    .child(
                        div()
                            .text_size(FS_S)
                            .text_color(th.text_3)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(SharedString::from(place)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(S1)
                    .child(
                        parts::icon_btn("mute", if muted { "mic-off" } else { "mic" }, muted, cx)
                            .tooltip(tip(match &silenced {
                                // While nobody can hear us the button says so.
                                Some(why) => why.clone(),
                                None if muted => t("sidebar.voice.unmute"),
                                None => t("sidebar.voice.mute"),
                            }))
                            .on_click(cx.listener(|_, _, window, cx| {
                                window.dispatch_action(Box::new(super::ToggleMute), cx)
                            })),
                    )
                    .child(
                        parts::icon_btn(
                            "deafen",
                            if deafened {
                                "headphones-off"
                            } else {
                                "headphones"
                            },
                            deafened,
                            cx,
                        )
                        .tooltip(tip(if deafened {
                            t("sidebar.voice.undeafen")
                        } else {
                            t("sidebar.voice.deafen")
                        }))
                        .on_click(cx.listener(|_, _, window, cx| {
                            window.dispatch_action(Box::new(super::ToggleDeafen), cx)
                        })),
                    )
                    .child(
                        parts::icon_btn_c(
                            "share",
                            "screen",
                            if sharing { th.live } else { th.text_2 },
                            cx,
                        )
                        .tooltip(tip(if sharing {
                            t("sidebar.voice.stopShare")
                        } else {
                            t("sidebar.voice.share")
                        }))
                        .on_click(cx.listener(|_, _, window, cx| {
                            window.dispatch_action(Box::new(super::ToggleShare), cx)
                        })),
                    )
                    .when(board, |d| {
                        d.child(
                            parts::icon_btn_c(
                                "soundboard",
                                "music",
                                if board_open { th.text } else { th.text_2 },
                                cx,
                            )
                            .tooltip(tip(t("sidebar.voice.soundboard")))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.board_open = !this.board_open;
                                cx.notify();
                            })),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        parts::icon_btn_c("leave", "hangup", th.danger, cx)
                            .tooltip(tip(t("sidebar.voice.leave")))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.send(Cmd::LeaveVoice);
                                cx.notify();
                            })),
                    ),
            )
            .children(self.own_preview(cx))
            .child(self.gate_bar(cx));
        for missing in [&self.voice.no_input, &self.voice.no_output]
            .into_iter()
            .flatten()
        {
            panel = panel.child(parts::hint(cut(missing, 200), cx));
        }
        Some(panel.into_any_element())
    }

    /// When the microphone is sent, how sensitive the gate is, and whether
    /// noise is taken out.
    fn gate_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        use schatter_gate::{MAX_SENSITIVITY, Mode, Settings};
        let gate = self.gate;
        let th = theme(cx).clone();
        let ptt = self.prefs.push_to_talk;
        let mode = if ptt {
            t("native.gate.ptt")
        } else if gate.mode == Mode::Voice {
            t("native.gate.voice")
        } else {
            t("native.gate.always")
        };
        // The mode and how readily it opens on one line, the noise filter
        // on the next.
        let mut row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(S1)
            .text_size(FS_S)
            .child(
                parts::small_btn("gate", mode, parts::Kind::Quiet, cx)
                    .min_w_0()
                    .overflow_hidden()
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.prefs.push_to_talk {
                            this.prefs.push_to_talk = false;
                            this.save_prefs();
                            this.send(Cmd::PushToTalk {
                                on: false,
                                held: false,
                            });
                            cx.notify();
                        } else {
                            window.dispatch_action(Box::new(super::ToggleGate), cx)
                        }
                    })),
            );
        if gate.mode == Mode::Voice && !ptt {
            let sensitivity = gate.sensitivity;
            let steps = div()
                .flex()
                .flex_none()
                .items_center()
                .gap(S1)
                .child(
                    parts::small_btn("less-sensitive", "−", parts::Kind::Quiet, cx)
                        .px(S2)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let sensitivity = sensitivity.saturating_sub(1);
                            this.set_gate(Settings {
                                sensitivity,
                                ..this.gate
                            });
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .text_color(th.text_3)
                        .child(SharedString::from(format!(
                            "{sensitivity}/{MAX_SENSITIVITY}"
                        ))),
                )
                .child(
                    parts::small_btn("more-sensitive", "+", parts::Kind::Quiet, cx)
                        .px(S2)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let sensitivity = (sensitivity + 1).min(MAX_SENSITIVITY);
                            this.set_gate(Settings {
                                sensitivity,
                                ..this.gate
                            });
                            cx.notify();
                        })),
                );
            row = row.child(steps);
        }
        div()
            .flex()
            .flex_col()
            .items_start()
            .child(row.w_full())
            .child(
                parts::small_btn(
                    "clean",
                    if gate.clean {
                        t("native.gate.cleanOn")
                    } else {
                        t("native.gate.cleanOff")
                    },
                    parts::Kind::Quiet,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_gate(Settings {
                        clean: !this.gate.clean,
                        ..this.gate
                    });
                    cx.notify();
                })),
            )
    }

    /// Oneself, at the foot of the column: opens the settings.
    fn me_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let th = theme(cx).clone();
        let name = cut(&self.my_name, 32);
        let me = self.me.clone();
        let face = self.active.clone().and_then(|key| self.face(&key, &me));
        let speaking = self.levels.get(&me).copied().unwrap_or(0.0) > 0.5;
        let hover = th.fill;
        div()
            .id("me")
            .flex_none()
            .h(px(56.))
            .px(S3)
            .flex()
            .items_center()
            .gap(S3)
            .bg(th.surface_rail)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .tooltip(tip(t("sidebar.user.settings")))
            .child(parts::avatar(
                Face {
                    user: &me,
                    name: &name,
                    picture: face,
                    size: px(32.),
                    online: true,
                    speaking,
                },
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(SharedString::from(name)),
            )
            .child(icon("sliders", px(18.), th.text_3))
            .on_click(cx.listener(|_, _, window, cx| {
                window.dispatch_action(Box::new(super::OpenSettings), cx)
            }))
    }

    /// What a server's menu offers, as the web client's does.
    pub(super) fn server_menu(&mut self, key: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(s) = self.server(key) else {
            return Vec::new();
        };
        let mut items = Vec::new();
        let connected = s.status == ConnStatus::Online;
        let owner = s.role() == Role::Owner;
        let managed = s.has("files")
            && s.state.as_ref().is_some_and(|st| {
                st.channels_of(ChannelKind::Text)
                    .any(|c| c.can("manage_messages"))
            });
        let item = |id: &'static str,
                    icon: &'static str,
                    label: String,
                    danger: bool,
                    cx: &mut Context<Self>| {
            parts::menu_item(id, Some(icon), label, danger, cx)
        };
        let k = key.to_owned();
        if connected && s.can_invite() {
            let k = k.clone();
            items.push(
                item("m-invite", "link", t("sidebar.menu.invite"), false, cx)
                    .on_click(cx.listener(move |this, _, _, cx| this.open_invite(k.clone(), cx)))
                    .into_any_element(),
            );
        }
        if connected && managed {
            let k = k.clone();
            items.push(
                item("m-files", "file", t("sidebar.menu.files"), false, cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_files(FileBrowser::new(k.clone(), None), cx)
                    }))
                    .into_any_element(),
            );
        }
        if connected && s.can_manage() && s.has("acl") {
            let k = k.clone();
            items.push(
                item("m-groups", "users", t("sidebar.menu.groups"), false, cx)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let d = super::dialogs::Groups::new(k.clone(), window, cx);
                        this.open(Dialog::Groups(d), cx);
                    }))
                    .into_any_element(),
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
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open(Dialog::Notifications(k.clone()), cx)
                }))
                .into_any_element(),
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
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let d = super::dialogs::Moderation::new(this, k.clone());
                    this.open(Dialog::Moderation(d), cx);
                }))
                .into_any_element(),
            );
        }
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
                items.push(
                    item(id, "plus", label, false, cx)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let d = CreateChannel::new(k.clone(), kind, window, cx);
                            this.open(Dialog::CreateChannel(d), cx);
                        }))
                        .into_any_element(),
                );
            }
        }
        if connected && owner {
            let k = k.clone();
            items.push(
                item(
                    "m-server",
                    "sliders",
                    t("sidebar.menu.serverSettings"),
                    false,
                    cx,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    let d = super::dialogs::ServerSettings::new(this, k.clone(), window, cx);
                    this.open(Dialog::ServerSettings(d), cx);
                }))
                .into_any_element(),
            );
        }
        {
            let k = k.clone();
            items.push(
                item("m-copy", "copy", t("sidebar.menu.copyAddress"), false, cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(k.clone()));
                        this.menu = None;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let name = s.name();
        if connected && s.has("act") && !owner {
            let (k, n) = (k.clone(), name.clone());
            items.push(
                item("m-leave", "logout", t("sidebar.menu.leaveServer"), true, cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let confirm = Confirm {
                            title: tp("sidebar.confirm.leaveTitle", &[("name", &n)]),
                            body: t("sidebar.confirm.leaveBody"),
                            action: t("sidebar.confirm.leave"),
                            danger: true,
                            then: Then::Leave(k.clone()),
                        };
                        this.open(Dialog::Confirm(confirm), cx);
                    }))
                    .into_any_element(),
            );
        }
        let (k, n) = (k.clone(), name);
        items.push(
            item("m-remove", "x", t("sidebar.menu.removeFromList"), true, cx)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let confirm = Confirm {
                        title: tp("sidebar.confirm.removeTitle", &[("name", &n)]),
                        body: t("sidebar.confirm.removeBody"),
                        action: t("common.remove"),
                        danger: true,
                        then: Then::Remove(k.clone()),
                    };
                    this.open(Dialog::Confirm(confirm), cx);
                }))
                .into_any_element(),
        );
        let _ = tn;
        items
    }
}

fn row_name(name: String, strong: bool, cx: &gpui::App) -> impl IntoElement {
    let th = theme(cx);
    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .text_color(if strong { th.text } else { th.text_2 })
        .child(SharedString::from(name))
}

fn section_with_add(
    label: String,
    add: Option<impl IntoElement>,
    cx: &gpui::App,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .pr(S1)
        .child(parts::section(label, cx).flex_1())
        .children(add.map(|a| div().pt(S3).child(a)))
}

pub(super) fn _unused(_: MouseButton) {}
