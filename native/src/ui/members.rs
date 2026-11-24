//! Who is on a server (`Members.svelte`): online and offline, by rank and
//! name, and a card for each with what one may do about them.

use gpui::{AnyElement, Context, IntoElement, SharedString, div, prelude::*, px};
use schatter_core::wire::{Action, Member, Request, Role};

use super::dialogs::{Moderate, ModerateKind};
use super::i18n::{t, tp};
use super::parts::{self, Face};
use super::theme::*;
use super::{Acting, Client, Dialog, Menu, MenuKind, cut, time};
use crate::net::Cmd;

/// The most members drawn in the list; a server can have more, and the
/// rest are not drawn rather than the window standing still.
const MAX_SHOWN: usize = 500;

pub fn role_label(role: Role) -> String {
    t(match role {
        Role::Owner => "people.role.owner",
        Role::Admin => "people.role.admin",
        Role::Mod => "people.role.mod",
        Role::Member => "people.role.member",
    })
}

impl Client {
    pub(super) fn members(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let th = theme(cx).clone();
        let mut column = div()
            .id("members")
            .w(MEMBERS)
            .flex_none()
            .h_full()
            .bg(th.surface_side)
            .px(S2)
            .pt(S3)
            .pb(S4)
            .flex()
            .flex_col()
            .overflow_y_scroll();
        let Some(key) = self.active.clone() else {
            return column;
        };
        let Some(state) = self.server(&key).and_then(|s| s.state.as_ref()) else {
            return column;
        };
        let groups = state.groups.clone();
        let now = time::now_ms();
        let mut people: Vec<Member> = state.members.values().take(20_000).cloned().collect();
        people.sort_by(|a, b| {
            b.role
                .cmp(&a.role)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        let open = match &self.menu {
            Some(Menu {
                at: None,
                kind: MenuKind::Member { user, .. },
            }) => Some(user.clone()),
            _ => None,
        };
        let mut first = true;
        for online in [true, false] {
            let these: Vec<&Member> = people.iter().filter(|m| m.online == online).collect();
            if these.is_empty() {
                continue;
            }
            // `.head`: the label of the group, 16 pixels below the one above.
            column = column.child(
                div()
                    .flex_none()
                    .h(H_ICON)
                    .pl(S2)
                    .flex()
                    .items_center()
                    .when(!first, |d| d.mt(S4))
                    .text_size(FS_S)
                    .text_color(th.text_3)
                    .child(if online {
                        t("people.group.online")
                    } else {
                        t("people.group.offline")
                    }),
            );
            first = false;
            for m in these.into_iter().take(MAX_SHOWN) {
                let face = self.face(&key, &m.id);
                let speaking = self.levels.get(&m.id).copied().unwrap_or(0.0) > 0.02;
                let timed_out = m.muted_until.is_some_and(|u| u > now);
                let swatches: Vec<_> = m
                    .groups
                    .iter()
                    .take(4)
                    .filter_map(|g| groups.iter().find(|x| x.id == *g))
                    .map(|g| g.color.as_deref().and_then(chosen))
                    .collect();
                let (k, u) = (key.clone(), m.id.clone());
                let (hover, text) = (th.fill, th.text);
                let name = cut(&m.name, 32);
                let expanded = open.as_deref() == Some(m.id.as_str());
                let card = if expanded {
                    let user = m.id.clone();
                    self.menu_here(
                        move |kind| matches!(kind, MenuKind::Member { user: u, .. } if *u == user),
                        px(42.),
                        px(0.),
                        MEMBERS - S2 - S2,
                        S2,
                        cx,
                    )
                } else {
                    None
                };
                let label = if timed_out {
                    Some(t("people.timedOut"))
                } else if m.role != Role::Member {
                    Some(role_label(m.role))
                } else {
                    None
                };
                column = column.child(
                    div()
                        .relative()
                        .flex_none()
                        .child(
                            div()
                                .id(SharedString::from(format!("member-{}", m.id)))
                                .flex()
                                .items_center()
                                .gap(S3)
                                .h(H_CONTROL)
                                .px(S2)
                                .rounded(RADIUS_S)
                                .cursor_pointer()
                                .text_color(if m.online { th.text_2 } else { th.text_3 })
                                .when(expanded, |d| d.bg(hover).text_color(text))
                                .hover(move |s| s.bg(hover).text_color(text))
                                .child(parts::avatar(
                                    Face {
                                        user: &m.id,
                                        name: &name,
                                        picture: face,
                                        size: px(28.),
                                        online: m.online,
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
                                )
                                .children(swatches.into_iter().map(|c| parts::swatch(c, true, cx)))
                                .children(label.map(|l| {
                                    div()
                                        .flex_none()
                                        .text_size(FS_S)
                                        .text_color(th.text_3)
                                        .child(l)
                                }))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if expanded {
                                        this.menu = None;
                                        cx.notify();
                                        return;
                                    }
                                    this.menu = Some(Menu {
                                        at: None,
                                        kind: MenuKind::Member {
                                            server: k.clone(),
                                            user: u.clone(),
                                        },
                                    });
                                    this.card_details = false;
                                    if this.server(&k).is_some_and(|s| s.has("presence")) {
                                        this.send(Cmd::Request {
                                            server: k.clone(),
                                            request: Request::PresenceGet { user: u.clone() },
                                        });
                                    }
                                    cx.notify();
                                })),
                        )
                        .children(card),
                );
            }
        }
        column
    }

    /// A member's card: who they are, how they are connected, and what one
    /// may do about them.
    pub(super) fn member_card(
        &mut self,
        key: &str,
        user: &str,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let mut out = Vec::new();
        let face = self.face(key, user);
        let Some(s) = self.server(key) else {
            return out;
        };
        let Some(state) = &s.state else { return out };
        let Some(m) = state.members.get(user).cloned() else {
            return out;
        };
        let me = state.me.clone();
        let mine = m.id == me.id;
        let groups = state.groups.clone();
        let has = |f: &str| s.has(f);
        let (dm, presence_on, moderation, acl) =
            (has("dm"), has("presence"), has("mod"), has("acl"));
        let blocked = s.blocked.iter().any(|b| b == user);
        let presence = s.presence.get(user).cloned();
        let in_voice = state.voice.get(user).cloned();
        let can_manage = s.can_manage();
        let outranks = me.role > m.role;
        let timed_out = m.muted_until.is_some_and(|u| u > time::now_ms());
        let name = cut(&m.name, 32);
        let short = format!(
            "{}·{}",
            m.id.chars().take(4).collect::<String>(),
            m.id.chars().skip(4).take(4).collect::<String>()
        );
        // `.who`: the name, and the short form of the key.
        let _ = face;
        out.push(
            div()
                .pt(S1)
                .px(S3)
                .pb(S2)
                .flex()
                .flex_col()
                .child(
                    div()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(SharedString::from(if mine {
                            tp("people.nameYou", &[("name", &name)])
                        } else {
                            name.clone()
                        })),
                )
                .child(
                    div()
                        .font_family(th.mono.clone())
                        .text_size(FS_S)
                        .text_color(th.text_3)
                        .child(SharedString::from(short)),
                )
                .into_any_element(),
        );
        // How they are connected (`.facts`), and more behind "Details".
        if presence_on && let Some(p) = &presence {
            let now = time::now_ms();
            let mut facts: Vec<(String, String)> = vec![];
            match p.online_since {
                Some(since) => {
                    facts.push((t("people.connectedFor"), time::span(now - since)));
                    let idle = p.active_at.map_or(0, |at| now - at);
                    facts.push((
                        t("people.idleFor"),
                        if idle < 60_000 {
                            t("people.activeNow")
                        } else {
                            time::span(idle)
                        },
                    ));
                }
                None => facts.push((t("people.connected"), t("people.notConnected"))),
            }
            out.push(fact_table(facts, &th).into_any_element());
            let details = self.card_details;
            out.push(
                div()
                    .id("presence-details")
                    .px(S3)
                    .pb(S2)
                    .flex()
                    .items_center()
                    .gap(S1)
                    .text_size(FS_S)
                    .text_color(th.text_2)
                    .cursor_pointer()
                    .child(SharedString::from(if details { "▾" } else { "▸" }))
                    .child(t("people.details"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.card_details = !this.card_details;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            if details {
                let mut more = vec![(t("people.memberSince"), time::date(p.joined_at))];
                if p.online_since.is_some() {
                    more.push((t("people.devices"), p.devices.to_string()));
                }
                if let Some(v) = &p.voice {
                    let percent = |l: Option<f32>| {
                        l.filter(|r| r.is_finite()).map_or("–".to_owned(), |l| {
                            format!("{:.1} %", (l * 100.0).clamp(0.0, 100.0))
                        })
                    };
                    more.push((t("people.inVoiceFor"), time::span(now - v.since)));
                    more.push((
                        t("people.ping"),
                        v.rtt.filter(|r| r.is_finite()).map_or("–".to_owned(), |r| {
                            format!("{:.0} ms", r.clamp(0.0, 100_000.0))
                        }),
                    ));
                    more.push((t("people.lossUp"), percent(v.loss_up)));
                    more.push((t("people.lossDown"), percent(v.loss_down)));
                    more.push((
                        t("people.sending"),
                        format!("{}/s", super::chat::size(v.rate_up)),
                    ));
                    more.push((
                        t("people.receiving"),
                        format!("{}/s", super::chat::size(v.rate_down)),
                    ));
                    more.push((t("people.sentInAll"), super::chat::size(v.bytes_up)));
                    more.push((t("people.receivedInAll"), super::chat::size(v.bytes_down)));
                }
                out.push(fact_table(more, &th).into_any_element());
            }
        }
        let (k, u) = (key.to_owned(), user.to_owned());
        let item =
            |id: &str, _icon: &'static str, label: String, danger: bool, cx: &mut Context<Self>| {
                parts::menu_item(
                    SharedString::from(format!("{id}-{u}")),
                    None,
                    label,
                    danger,
                    cx,
                )
            };
        if dm && !mine {
            let (k, u2) = (k.clone(), u.clone());
            out.push(
                item("card-dm", "send", t("people.message"), false, cx)
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.open_dm(&k, &u2, window, cx)),
                    )
                    .into_any_element(),
            );
        }
        {
            let u2 = u.clone();
            out.push(
                item("card-copy", "copy", t("people.copyIdentity"), false, cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(u2.clone()));
                        this.menu = None;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        if dm && !mine {
            let (k, u2) = (k.clone(), u.clone());
            out.push(
                item(
                    "card-block",
                    "x",
                    if blocked {
                        t("people.unblock")
                    } else {
                        t("people.block")
                    },
                    false,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.send(Cmd::Request {
                        server: k.clone(),
                        request: Request::Block {
                            user: u2.clone(),
                            on: !blocked,
                        },
                    });
                    this.menu = None;
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        // Roles: the owner makes admins, admins make moderators.
        if !mine && me.role == Role::Owner && m.role != Role::Owner {
            let is_admin = m.role == Role::Admin;
            let (k, u2) = (k.clone(), u.clone());
            out.push(
                item(
                    "card-admin",
                    "crown",
                    if is_admin {
                        t("people.removeAdmin")
                    } else {
                        t("people.makeAdmin")
                    },
                    false,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let role = if is_admin { Role::Member } else { Role::Admin };
                    this.act(
                        &k,
                        Action::Role {
                            user: u2.clone(),
                            role,
                        },
                        Acting::Other,
                    );
                    this.menu = None;
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        if !mine && moderation && me.role >= Role::Admin && outranks && m.role <= Role::Mod {
            let is_mod = m.role == Role::Mod;
            let (k, u2) = (k.clone(), u.clone());
            out.push(
                item(
                    "card-mod",
                    "shield",
                    if is_mod {
                        t("people.removeMod")
                    } else {
                        t("people.makeMod")
                    },
                    false,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let role = if is_mod { Role::Member } else { Role::Mod };
                    this.act(
                        &k,
                        Action::Role {
                            user: u2.clone(),
                            role,
                        },
                        Acting::Other,
                    );
                    this.menu = None;
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        // Groups.
        if can_manage && acl && !groups.is_empty() {
            out.push(parts::section(t("people.groups"), cx).into_any_element());
            for g in groups.iter().take(64) {
                let member = m.groups.contains(&g.id);
                let (k, u2, gid) = (k.clone(), u.clone(), g.id.clone());
                out.push(
                    div()
                        .px(S3)
                        .py(S1)
                        .child(
                            parts::check(
                                SharedString::from(format!("card-g-{}-{u}", g.id)),
                                cut(&g.name, 32),
                                member,
                                cx,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.act(
                                        &k,
                                        Action::GroupMember {
                                            group: gid.clone(),
                                            user: u2.clone(),
                                            on: !member,
                                        },
                                        Acting::Other,
                                    );
                                    cx.notify();
                                },
                            )),
                        )
                        .into_any_element(),
                );
            }
        }
        // Moderation, of someone below.
        if !mine && moderation && outranks {
            if let Some(v) = in_voice {
                let (kg, u2) = (k.clone(), u.clone());
                let gagged = v.gagged;
                out.push(
                    item(
                        "card-gag",
                        "mic-off",
                        if gagged {
                            t("people.voiceUnmute")
                        } else {
                            t("people.voiceMute")
                        },
                        false,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.act(
                            &kg,
                            Action::VoiceMute {
                                user: u2.clone(),
                                on: !gagged,
                            },
                            Acting::Other,
                        );
                        this.menu = None;
                        cx.notify();
                    }))
                    .into_any_element(),
                );
                let (k, u2) = (k.clone(), u.clone());
                out.push(
                    item("card-vkick", "hangup", t("people.voiceKick"), true, cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.act(&k, Action::VoiceKick { user: u2.clone() }, Acting::Other);
                            this.menu = None;
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            if timed_out {
                let (k, u2) = (k.clone(), u.clone());
                out.push(
                    item("card-untimeout", "check", t("people.endTimeout"), false, cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.act(
                                &k,
                                Action::Timeout {
                                    user: u2.clone(),
                                    until: None,
                                    reason: None,
                                },
                                Acting::Other,
                            );
                            this.menu = None;
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            for (id, kind, label) in [
                ("card-timeout", ModerateKind::Timeout, t("people.timeOut")),
                ("card-kick", ModerateKind::Kick, t("people.kick")),
                ("card-ban", ModerateKind::Ban, t("people.ban")),
            ] {
                if kind == ModerateKind::Timeout && timed_out {
                    continue;
                }
                let (k, u2, n) = (k.clone(), u.clone(), name.clone());
                out.push(
                    item(id, "shield", label, kind != ModerateKind::Timeout, cx)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let d = Moderate::new(
                                this,
                                k.clone(),
                                u2.clone(),
                                n.clone(),
                                kind,
                                window,
                                cx,
                            );
                            this.open(Dialog::Moderate(d), cx);
                        }))
                        .into_any_element(),
                );
            }
        }
        out
    }

    /// Opens the conversation with someone, asking the server for it if
    /// there is none yet.
    pub(super) fn open_dm(
        &mut self,
        key: &str,
        user: &str,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        let existing = self
            .server(key)
            .and_then(|s| s.state.as_ref())
            .and_then(|st| {
                st.dms
                    .iter()
                    .find(|d| d.peer == user)
                    .map(|d| d.channel.clone())
            });
        if self.active.as_deref() != Some(key) {
            self.go_to(key.to_owned(), cx);
        }
        match existing {
            Some(channel) => self.open_channel(channel, window, cx),
            None => {
                if let Some(s) = self.server_mut(key) {
                    s.acting.insert(format!("dm:{user}"), Acting::Other);
                }
                self.send(Cmd::Request {
                    server: key.to_owned(),
                    request: Request::DmOpen {
                        user: user.to_owned(),
                    },
                });
            }
        }
        cx.notify();
    }
}

/// `.facts`: what is said of someone, the words on the left and the values
/// on the right.
fn fact_table(facts: Vec<(String, String)>, th: &Theme) -> impl IntoElement {
    div()
        .px(S3)
        .pb(S2)
        .flex()
        .flex_col()
        .gap(px(2.))
        .text_size(FS_S)
        .children(facts.into_iter().map(|(what, value)| {
            div()
                .flex()
                .justify_between()
                .gap(S3)
                .child(div().text_color(th.text_2).child(what))
                .child(div().text_color(th.text).child(value))
        }))
}
