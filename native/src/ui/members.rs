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
            .pb(S3)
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
        for online in [true, false] {
            let these: Vec<&Member> = people.iter().filter(|m| m.online == online).collect();
            if these.is_empty() {
                continue;
            }
            column = column.child(parts::section(
                format!(
                    "{} — {}",
                    if online {
                        t("people.group.online")
                    } else {
                        t("people.group.offline")
                    },
                    these.len()
                ),
                cx,
            ));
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
                let hover = th.fill;
                let name = cut(&m.name, 32);
                column = column.child(
                    div()
                        .id(SharedString::from(format!("member-{}", m.id)))
                        .flex()
                        .items_center()
                        .gap(S2)
                        .h(px(40.))
                        .px(S2)
                        .rounded(RADIUS_S)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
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
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .text_color(if m.online { th.text } else { th.text_2 })
                                        .child(SharedString::from(name.clone())),
                                )
                                .when(timed_out || m.role != Role::Member, |d| {
                                    d.child(parts::hint(
                                        if timed_out {
                                            t("people.timedOut")
                                        } else {
                                            role_label(m.role)
                                        },
                                        cx,
                                    ))
                                }),
                        )
                        .children(swatches.into_iter().map(|c| parts::swatch(c, true, cx)))
                        .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                            this.menu = Some(Menu {
                                at: e.position(),
                                kind: MenuKind::Member {
                                    server: k.clone(),
                                    user: u.clone(),
                                },
                            });
                            if this.server(&k).is_some_and(|s| s.has("presence")) {
                                this.send(Cmd::Request {
                                    server: k.clone(),
                                    request: Request::PresenceGet { user: u.clone() },
                                });
                            }
                            cx.notify();
                        })),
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
        out.push(
            div()
                .flex()
                .items_center()
                .gap(S3)
                .p(S2)
                .child(parts::avatar(
                    Face {
                        user: &m.id,
                        name: &name,
                        picture: face,
                        size: px(48.),
                        online: m.online,
                        speaking: false,
                    },
                    cx,
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(div().font_weight(gpui::FontWeight::MEDIUM).child(
                            SharedString::from(if mine {
                                tp("people.nameYou", &[("name", &name)])
                            } else {
                                name.clone()
                            }),
                        ))
                        .child(parts::hint(format!("{short} · {}", role_label(m.role)), cx)),
                )
                .into_any_element(),
        );
        // How they are connected.
        if presence_on && let Some(p) = &presence {
            let now = time::now_ms();
            let mut lines = vec![];
            match p.online_since {
                Some(since) => {
                    lines.push(format!(
                        "{} {}",
                        t("people.connectedFor"),
                        time::span(now - since)
                    ));
                    match p.active_at {
                        Some(at) if now - at < 60_000 => lines.push(t("people.activeNow")),
                        Some(at) => {
                            lines.push(format!("{} {}", t("people.idleFor"), time::span(now - at)))
                        }
                        None => {}
                    }
                }
                None => lines.push(format!(
                    "{}: {}",
                    t("people.connected"),
                    t("people.notConnected")
                )),
            }
            lines.push(format!(
                "{}: {}",
                t("people.memberSince"),
                time::date(p.joined_at)
            ));
            if p.devices > 0 {
                lines.push(format!("{}: {}", t("people.devices"), p.devices));
            }
            if let Some(v) = &p.voice {
                lines.push(format!(
                    "{} {}",
                    t("people.inVoiceFor"),
                    time::span(now - v.since)
                ));
                if let Some(rtt) = v.rtt.filter(|r| r.is_finite()) {
                    lines.push(format!(
                        "{}: {:.0} ms",
                        t("people.ping"),
                        rtt.clamp(0.0, 100_000.0)
                    ));
                }
                if let Some(l) = v.loss_up.filter(|r| r.is_finite()) {
                    lines.push(format!(
                        "{}: {:.1} %",
                        t("people.lossUp"),
                        (l * 100.0).clamp(0.0, 100.0)
                    ));
                }
                if let Some(l) = v.loss_down.filter(|r| r.is_finite()) {
                    lines.push(format!(
                        "{}: {:.1} %",
                        t("people.lossDown"),
                        (l * 100.0).clamp(0.0, 100.0)
                    ));
                }
                lines.push(format!(
                    "{}: {}/s",
                    t("people.sending"),
                    super::chat::size(v.rate_up)
                ));
                lines.push(format!(
                    "{}: {}/s",
                    t("people.receiving"),
                    super::chat::size(v.rate_down)
                ));
                lines.push(format!(
                    "{}: {}",
                    t("people.sentInAll"),
                    super::chat::size(v.bytes_up)
                ));
                lines.push(format!(
                    "{}: {}",
                    t("people.receivedInAll"),
                    super::chat::size(v.bytes_down)
                ));
            }
            out.push(
                div()
                    .px(S2)
                    .pb(S2)
                    .flex()
                    .flex_col()
                    .text_size(FS_S)
                    .text_color(th.text_2)
                    .children(
                        lines
                            .into_iter()
                            .map(|l| div().child(SharedString::from(l))),
                    )
                    .into_any_element(),
            );
        }
        let (k, u) = (key.to_owned(), user.to_owned());
        let item =
            |id: &str, icon: &'static str, label: String, danger: bool, cx: &mut Context<Self>| {
                parts::menu_item(
                    SharedString::from(format!("{id}-{u}")),
                    Some(icon),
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
                    !blocked,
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
