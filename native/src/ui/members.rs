//! Who is on a server (`Members.svelte`): online and offline, by rank and
//! name, and a card for each with what one may do about them.

use rune::{Cursor, Cx, El, ScrollSpec, TextEdit, Tx, col, row, text, text_input};
use schatter_core::State;
use schatter_core::wire::MAX_POKE_TEXT;
use schatter_core::wire::{Action, Member, Request, Role};

use super::dialogs::{Moderate, ModerateKind};
use super::i18n::{t, tp};
use super::parts::{self, Face, Kind, Reach, small};
use super::theme::*;
use super::{Acting, Client, Dialog, Menu, MenuKind, cut, time};
use crate::net::Cmd;

/// The most members drawn in the list; a server can have more, and the
/// rest are not drawn rather than the window standing still.
const MAX_SHOWN: usize = 500;

/// Higher roles first, then by name whatever its case, then by key. Names
/// are compared letter by letter, not lowercased into new strings for each
/// comparison.
fn by_rank_and_name(a: &Member, b: &Member) -> std::cmp::Ordering {
    fn lower(m: &Member) -> impl Iterator<Item = char> + '_ {
        m.name.chars().flat_map(char::to_lowercase)
    }
    b.role
        .cmp(&a.role)
        .then_with(|| lower(a).cmp(lower(b)))
        .then_with(|| a.id.cmp(&b.id))
}

/// A part of the list: those online, those not, and, where the server has
/// the role `regular`, everyone below it, folded at the foot.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Part {
    Online,
    Offline,
    Guests,
}

/// Whether the server tells guests from members: it lists the feature, or
/// it is from just before the feature was named and someone bears the role
/// (`hasRegular` on the web). On any other nobody is a guest, and taking a
/// role away makes someone a plain member again.
pub fn has_regular(state: &State) -> bool {
    state.server.has("regular") || state.members.values().any(|m| m.role == Role::Regular)
}

impl Part {
    fn holds(self, m: &Member, regular: bool) -> bool {
        let guest = regular && m.role < Role::Regular;
        match self {
            Part::Online => m.online && !guest,
            Part::Offline => !m.online && !guest,
            Part::Guests => guest,
        }
    }

    /// Guests who are online come first; everyone else by rank and name.
    fn order(self, a: &Member, b: &Member) -> std::cmp::Ordering {
        match self {
            Part::Guests => b.online.cmp(&a.online),
            _ => std::cmp::Ordering::Equal,
        }
        .then_with(|| by_rank_and_name(a, b))
    }
}

/// The first `n` of a part of the list, in the order they are listed, and
/// how many it has in all: chosen from all of them, not from the first so
/// many by key, and in time that grows with their number, not with its
/// square.
fn first_shown<'a>(
    members: impl Iterator<Item = &'a Member>,
    part: Part,
    regular: bool,
    n: usize,
) -> (Vec<&'a Member>, usize) {
    let mut these: Vec<&Member> = members.filter(|m| part.holds(m, regular)).collect();
    let all = these.len();
    if n == 0 {
        return (Vec::new(), all);
    }
    if these.len() > n {
        these.select_nth_unstable_by(n - 1, |a, b| part.order(a, b));
        these.truncate(n);
    }
    these.sort_by(|a, b| part.order(a, b));
    (these, all)
}

/// What taking the role of an admin or a moderator away leaves someone
/// with: a member in good standing where the server has that role.
fn demoted(regular: bool) -> Role {
    if regular { Role::Regular } else { Role::Member }
}

/// What may be done about someone's standing as a member (`regular`), by
/// `me` to someone of `theirs`: make them one, take it away, or nothing.
/// Moderators and above, about someone below them, where the server has
/// the role.
fn regular_step(regular: bool, me: Role, theirs: Role) -> Option<Role> {
    if !regular || me < Role::Mod || theirs >= me {
        return None;
    }
    match theirs {
        Role::Member => Some(Role::Regular),
        Role::Regular => Some(Role::Member),
        _ => None,
    }
}

pub fn role_label(role: Role) -> String {
    t(match role {
        Role::Owner => "people.role.owner",
        Role::Admin => "people.role.admin",
        Role::Mod => "people.role.mod",
        Role::Member | Role::Unknown => "people.role.member",
        Role::Regular => "people.role.regular",
    })
}

impl Client {
    pub(super) fn members(&self, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let mut column = super::material::edge(
            col()
                .key("members")
                .w(MEMBERS)
                .h_full()
                .fill(th.surface_side),
            super::material::Edge::Left,
            th,
        )
        .px(S2)
        .pt(S3)
        .pb(S4)
        .scroll(ScrollSpec::default());
        let Some(key) = self.active.clone() else {
            return column;
        };
        let Some(state) = self.server(&key).and_then(|s| s.state.as_ref()) else {
            return column;
        };
        let groups = &state.groups;
        let shared = self.shared_of(state);
        let now = time::now_ms();
        let open = match &self.menu {
            Some(Menu {
                at: None,
                kind: MenuKind::Member { user, .. },
            }) => Some(user.clone()),
            _ => None,
        };
        let mut first = true;
        let regular = has_regular(state);
        let guests_open = self.prefs.guests_open;
        for part in [Part::Online, Part::Offline, Part::Guests] {
            let (these, all) = first_shown(state.members.values(), part, regular, MAX_SHOWN);
            if all == 0 {
                continue;
            }
            // `.head`: the label of the group, 16 pixels below the one above.
            let mut head = row().h(H_ICON).pl(S2).center_y();
            head = match part {
                Part::Online => head.child(small(t("people.group.online"), th.text_3)),
                Part::Offline => head.child(small(t("people.group.offline"), th.text_3)),
                // `.fold`: a button that opens and shuts them, with how
                // many there are.
                Part::Guests => head
                    .key("members-guests")
                    .gap(S1)
                    .cursor(Cursor::Pointer)
                    .child(small(if guests_open { "▾" } else { "▸" }, th.text_3))
                    .child(small(
                        format!("{} — {all}", t("people.group.guests")),
                        th.text_3,
                    ))
                    .on_press(|s: &mut Client| {
                        s.prefs.guests_open = !s.prefs.guests_open;
                        s.save_prefs();
                        s.trace(|| format!("guests {}", s.prefs.guests_open));
                    }),
            };
            if !first {
                head = head.mt(S4);
            }
            column = column.child(head);
            first = false;
            if part == Part::Guests && !guests_open {
                continue;
            }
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
                let name = cut(&m.name, 32);
                let expanded = open.as_deref() == Some(m.id.as_str());
                let card = if expanded {
                    let user = m.id.clone();
                    self.menu_here(
                        move |kind| matches!(kind, MenuKind::Member { user: u, .. } if *u == user),
                        42.0,
                        0.0,
                        MEMBERS - S2 - S2,
                        S2,
                        cx,
                    )
                } else {
                    None
                };
                let label = if timed_out {
                    Some(t("people.timedOut"))
                } else if m.role > Role::Regular {
                    Some(role_label(m.role))
                } else {
                    None
                };
                // The name is lit while the line is pointed at or open.
                let colour = if expanded {
                    th.text
                } else if m.online {
                    th.text_2
                } else {
                    th.text_3
                };
                let mut line = row()
                    .key(format!("member-{}", m.id))
                    .reachable()
                    .center_y()
                    .gap(S3)
                    .h(H_CONTROL)
                    .px(S2)
                    .radius(RADIUS_S)
                    .cursor(Cursor::Pointer)
                    .hover_fill(th.fill)
                    .hover_group();
                if expanded {
                    line = line.fill(th.fill);
                }
                line = line
                    .child(parts::avatar(
                        Face {
                            user: &m.id,
                            name: &name,
                            picture: face,
                            size: 28.0,
                            online: m.online,
                            speaking,
                        },
                        th,
                    ))
                    .child(
                        text(name)
                            .font(TEXT_M)
                            .color(colour)
                            .group_color(th.text)
                            .truncate()
                            .grow(1.0)
                            .min_w(0.0),
                    )
                    // Another person here has this name: the start of the key.
                    .children(
                        shared
                            .contains(&m.id)
                            .then(|| super::chat::name_tag(super::chat::short_id(&m.id), th)),
                    )
                    .children(swatches.into_iter().map(|c| parts::swatch(c, true, th)))
                    .children(label.map(|l| small(l, th.text_3).nowrap()))
                    // The press that closes the card decides here too: on
                    // release it would find it closed and open it again.
                    .press_on_down()
                    .on_press(move |s: &mut Client| {
                        if expanded {
                            s.menu = None;
                            return;
                        }
                        s.open_card(&k, &u, None);
                    });
                column = column.child(col().child(line).children(card));
            }
        }
        column
    }

    /// Opens someone's card: in its place in the list of members, or hung
    /// from a point of the window (`at`): from their name or picture on a
    /// message, a mention of them (`use:person` on the web), or a screen. Only of a member: of anyone else there is nothing to say
    /// and nothing to do.
    pub(super) fn open_card(&mut self, key: &str, user: &str, at: Option<(f32, f32)>) {
        let Some(s) = self.server(key) else {
            return;
        };
        let Some(member) = s.state.as_ref().and_then(|st| st.members.get(user)) else {
            return;
        };
        let presence = s.has("presence");
        let name = cut(&member.name, 32);
        self.trace(|| format!("card {name}"));
        self.menu = Some(Menu {
            at,
            kind: MenuKind::Member {
                server: key.to_owned(),
                user: user.to_owned(),
            },
        });
        self.card_details = false;
        self.card_poke = None;
        if presence {
            self.send(Cmd::Request {
                server: key.to_owned(),
                request: Request::PresenceGet {
                    user: user.to_owned(),
                },
            });
        }
    }

    /// A member's card: who they are, how they are connected, and what one
    /// may do about them.
    pub(super) fn member_card(&self, key: &str, user: &str, _cx: &mut Cx<Client>) -> Vec<El> {
        let th = &self.th;
        let mut out = Vec::new();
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
        let poke = has("poke") && m.online && !mine;
        let blocked = s.blocked.iter().any(|b| b == user);
        let presence = s.presence.get(user).cloned();
        let in_voice = state.voice.get(user).cloned();
        let can_manage = s.can_manage();
        let outranks = me.role > m.role;
        let regular = has_regular(state);
        let timed_out = m.muted_until.is_some_and(|u| u > time::now_ms());
        let name = cut(&m.name, 32);
        let short = format!(
            "{}·{}",
            m.id.chars().take(4).collect::<String>(),
            m.id.chars().skip(4).take(4).collect::<String>()
        );
        out.extend(self.card_band(key, user));
        // `.who`: the name, and the short form of the key.
        out.push(
            col()
                .pt(S1)
                .px(S3)
                .pb(S2)
                .child(
                    parts::words(
                        if mine {
                            tp("people.nameYou", &[("name", &name)])
                        } else {
                            name.clone()
                        },
                        th.text,
                    )
                    .truncate(),
                )
                // The whole key on hover, as the web client's card has it.
                .child(
                    text(short)
                        .key("card-key")
                        .font(TEXT_S.mono())
                        .color(th.text_3)
                        .help(m.id.clone()),
                ),
        );
        // How they are connected (`.facts`), and more behind "Details".
        if presence_on && let Some(p) = &presence {
            let now = time::now_ms();
            let mut facts: Vec<(String, String)> = vec![];
            match p.online_since {
                Some(since) => {
                    facts.push((
                        t("people.connectedFor"),
                        time::span(now.saturating_sub(since)),
                    ));
                    let idle = p.active_at.map_or(0, |at| now.saturating_sub(at));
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
            out.push(fact_table(facts, th));
            let details = self.card_details;
            out.push(
                row()
                    .key("presence-details")
                    .px(S3)
                    .pb(S2)
                    .center_y()
                    .gap(S1)
                    .cursor(Cursor::Pointer)
                    .child(small(if details { "▾" } else { "▸" }, th.text_2))
                    .child(small(t("native.people.details"), th.text_2))
                    .on_press(|s: &mut Client| s.card_details = !s.card_details),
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
                    more.push((
                        t("people.inVoiceFor"),
                        time::span(now.saturating_sub(v.since)),
                    ));
                    more.push((
                        t("people.ping"),
                        v.rtt.filter(|r| r.is_finite()).map_or("–".to_owned(), |r| {
                            format!("{:.0} ms", r.clamp(0.0, 100_000.0))
                        }),
                    ));
                    more.push((t("native.people.lossUp"), percent(v.loss_up)));
                    more.push((t("native.people.lossDown"), percent(v.loss_down)));
                    more.push((
                        t("people.sending"),
                        format!("{}/s", super::chat::size(v.rate_up)),
                    ));
                    more.push((
                        t("people.receiving"),
                        format!("{}/s", super::chat::size(v.rate_down)),
                    ));
                    more.push((t("native.people.sentInAll"), super::chat::size(v.bytes_up)));
                    more.push((
                        t("native.people.receivedInAll"),
                        super::chat::size(v.bytes_down),
                    ));
                }
                out.push(fact_table(more, th));
            }
        }
        let (k, u) = (key.to_owned(), user.to_owned());
        // Words only; the icon each has on the web is named beside it.
        let item = |id: &str, _icon: &'static str, label: String, danger: bool| {
            parts::menu_item(format!("{id}-{u}"), None, label, danger, th)
        };
        if dm && !mine {
            let (k, u2) = (k.clone(), u.clone());
            out.push(
                item("card-dm", "send", t("people.message"), false)
                    .on_press_tx(move |s: &mut Client, tx| s.open_dm(&k, &u2, tx)),
            );
        }
        // Poke: first the word, then a line for why, which may stay empty.
        if poke {
            match self.card_poke.as_ref().filter(|(who, _)| who == user) {
                None => {
                    let u2 = u.clone();
                    out.push(item("card-poke", "bell", t("people.poke"), false).on_press(
                        move |s: &mut Client| {
                            let mut line = TextEdit::new("");
                            line.focused = true;
                            s.card_poke = Some((u2.clone(), line));
                        },
                    ));
                }
                Some((_, line)) => out.push(
                    row()
                        .gap(S2)
                        .px(S2)
                        .py(S1)
                        .child(
                            row().grow(1.0).min_w(0.0).child(parts::input(
                                text_input(line, TEXT_M)
                                    .key("card-poke-text")
                                    .single_line()
                                    .placeholder(t("people.poke.placeholder"), th.text_3)
                                    .on_edit(rune::edit_access(|s: &mut Client| {
                                        s.edit(|s| s.card_poke.as_mut().map(|(_, line)| line))
                                    }))
                                    .on_input_change(|s: &mut Client, _tx| {
                                        if let Some((_, line)) = &mut s.card_poke {
                                            parts::cap(line, MAX_POKE_TEXT);
                                        }
                                    })
                                    .on_submit(|s: &mut Client, _tx| s.poke_go()),
                                th,
                            )),
                        )
                        .child(
                            parts::btn("card-poke-send", t("people.poke.send"), Kind::Primary, th)
                                .on_press(|s: &mut Client| s.poke_go()),
                        ),
                ),
            }
        }
        {
            let u2 = u.clone();
            out.push(
                item("card-copy", "copy", t("people.copyIdentity"), false).on_press_tx(
                    move |this: &mut Client, tx| {
                        tx.copy(u2.clone());
                        this.say_notice(t("common.copied"));
                        this.menu = None;
                    },
                ),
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
                )
                .on_press(move |this: &mut Client| {
                    this.send(Cmd::Request {
                        server: k.clone(),
                        request: Request::Block {
                            user: u2.clone(),
                            on: !blocked,
                        },
                    });
                    this.menu = None;
                }),
            );
        }
        out.extend(self.card_cases(key, user));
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
                )
                .on_press(move |this: &mut Client| {
                    let role = if is_admin {
                        demoted(regular)
                    } else {
                        Role::Admin
                    };
                    this.act(
                        &k,
                        Action::Role {
                            user: u2.clone(),
                            role,
                        },
                        Acting::Other,
                    );
                    this.menu = None;
                }),
            );
        }
        // Moderators and above say who is a member in good standing.
        if !mine && let Some(role) = regular_step(regular, me.role, m.role) {
            let (k, u2) = (k.clone(), u.clone());
            out.push(
                item(
                    "card-regular",
                    "user",
                    if role == Role::Regular {
                        t("people.makeRegular")
                    } else {
                        t("people.removeRegular")
                    },
                    false,
                )
                .on_press(move |this: &mut Client| {
                    this.act(
                        &k,
                        Action::Role {
                            user: u2.clone(),
                            role,
                        },
                        Acting::Other,
                    );
                    this.menu = None;
                }),
            );
        }
        if !mine
            && moderation
            && me.role >= Role::Admin
            && outranks
            && matches!(m.role, Role::Member | Role::Regular | Role::Mod)
        {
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
                )
                .on_press(move |this: &mut Client| {
                    let role = if is_mod { demoted(regular) } else { Role::Mod };
                    this.act(
                        &k,
                        Action::Role {
                            user: u2.clone(),
                            role,
                        },
                        Acting::Other,
                    );
                    this.menu = None;
                }),
            );
        }
        // Groups.
        if can_manage && acl && !groups.is_empty() {
            out.push(parts::section(t("people.groups"), th));
            for g in groups.iter().take(64) {
                let member = m.groups.contains(&g.id);
                let (k, u2, gid) = (k.clone(), u.clone(), g.id.clone());
                out.push(
                    col().px(S3).py(S1).child(
                        parts::check(format!("card-g-{}-{u}", g.id), cut(&g.name, 32), member, th)
                            .on_press(move |s: &mut Client| {
                                s.act(
                                    &k,
                                    Action::GroupMember {
                                        group: gid.clone(),
                                        user: u2.clone(),
                                        on: !member,
                                    },
                                    Acting::Other,
                                );
                            }),
                    ),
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
                    )
                    .on_press(move |this: &mut Client| {
                        this.act(
                            &kg,
                            Action::VoiceMute {
                                user: u2.clone(),
                                on: !gagged,
                            },
                            Acting::Other,
                        );
                        this.menu = None;
                    }),
                );
                let (k, u2) = (k.clone(), u.clone());
                out.push(
                    item("card-vkick", "hangup", t("people.voiceKick"), true).on_press(
                        move |this: &mut Client| {
                            this.act(&k, Action::VoiceKick { user: u2.clone() }, Acting::Other);
                            this.menu = None;
                        },
                    ),
                );
            }
            if timed_out {
                let (k, u2) = (k.clone(), u.clone());
                out.push(
                    item("card-untimeout", "check", t("people.endTimeout"), false).on_press(
                        move |this: &mut Client| {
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
                        },
                    ),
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
                    item(id, "shield", label, kind != ModerateKind::Timeout).on_press_tx(
                        move |this: &mut Client, tx| {
                            let d = Moderate::new(this, k.clone(), u2.clone(), n.clone(), kind);
                            this.open(Dialog::Moderate(d), tx);
                        },
                    ),
                );
            }
        }
        out
    }

    /// Sends the poke written in the open card, as the web client does
    /// (`ServerConn.poke`): only where the server has pokes, and only a
    /// line it would take.
    fn poke_go(&mut self) {
        let Some((to, line)) = self.card_poke.take() else {
            return;
        };
        let Some(key) = self.active.clone() else {
            return;
        };
        let Some(s) = self.server(&key).filter(|s| s.has("poke")) else {
            return;
        };
        let Some(text) = super::poke_line(&line.text) else {
            return self.say_notice(t("people.poke.badText"));
        };
        let name = s
            .state
            .as_ref()
            .map_or_else(String::new, |st| cut(&st.name_of(&to), 32));
        self.trace(|| format!("poke to {name} {text}"));
        self.send(Cmd::Poke {
            server: key,
            to,
            text,
        });
    }

    /// The pokes that came and are not dismissed (`Pokes.svelte`): at the
    /// top of the window, over whatever is looked at, of every server.
    pub(super) fn pokes_view(&self) -> Option<El> {
        let th = &self.th;
        let several = self.servers.len() > 1;
        let mut list = col().gap(S2).w(420.0);
        let mut any = false;
        for news in self.case_news() {
            any = true;
            list = list.child(news);
        }
        // Each server keeps a few; no more than eight are drawn in all.
        for (s, p) in self
            .servers
            .iter()
            .flat_map(|s| s.pokes.iter().map(move |p| (s, p)))
            .take(8)
        {
            any = true;
            let name = s
                .state
                .as_ref()
                .map_or_else(String::new, |st| cut(&st.name_of(&p.from), 32));
            let title = if several {
                tp(
                    "people.poke.titleOn",
                    &[("name", &name), ("server", &s.name())],
                )
            } else {
                tp("people.poke.titleHere", &[("name", &name)])
            };
            let mut words = col().gap(S1).grow(1.0).min_w(0.0).child(
                text(title)
                    .font(weight(TEXT_M, MEDIUM))
                    .color(th.text)
                    .truncate(),
            );
            if !p.text.is_empty() {
                // As it was written: nothing in it is read as markup.
                words = words.child(parts::words(cut(&p.text, MAX_POKE_TEXT), th.text_2).wrap());
            }
            let (k, id) = (s.key.clone(), p.id.clone());
            list = list.child(
                parts::float(true, th).child(
                    row()
                        .center_y()
                        .gap(S3)
                        .py(S3)
                        .pr(S3)
                        .pl(S4)
                        .child(parts::avatar(
                            Face {
                                user: &p.from,
                                name: &name,
                                picture: self.face(&s.key, &p.from),
                                size: 32.0,
                                online: true,
                                speaking: false,
                            },
                            th,
                        ))
                        .child(words)
                        .child(
                            parts::btn(
                                format!("poke-dismiss-{}-{}", s.key, p.id),
                                t("sidebar.dismiss"),
                                Kind::Quiet,
                                th,
                            )
                            .on_press(move |c: &mut Client| {
                                if let Some(s) = c.server_mut(&k) {
                                    s.pokes.retain(|p| p.id != id);
                                }
                                // Seen, here as behind the bell.
                                c.inbox.mark_read(&crate::inbox::poke_key(&k, &id));
                            }),
                        ),
                ),
            );
        }
        any.then(|| {
            row()
                .key("pokes")
                .pin(Some(0.0), Some(S4), Some(0.0), None)
                .justify_center()
                .child(list)
        })
    }

    /// Opens the conversation with someone, asking the server for it if
    /// there is none yet.
    pub(super) fn open_dm(&mut self, key: &str, user: &str, tx: &mut Tx) {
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
            self.go_to(key.to_owned(), tx);
        }
        match existing {
            Some(channel) => self.open_channel(channel, tx),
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
    }
}

/// `.facts`: what is said of someone, the words on the left and the values
/// on the right.
fn fact_table(facts: Vec<(String, String)>, th: &Theme) -> El {
    col()
        .px(S3)
        .pb(S2)
        .gap(2.0)
        .children(facts.into_iter().map(|(what, value)| {
            row()
                .justify_between()
                .gap(S3)
                .child(small(what, th.text_2))
                .child(small(value, th.text))
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(i: usize, online: bool) -> Member {
        Member {
            id: format!("{i:064x}"),
            name: format!("Name {}", 30_000 - i),
            role: Role::Member,
            online,
            gone: false,
            muted_until: None,
            groups: Vec::new(),
            avatar: None,
            card: None,
            skin: None,
        }
    }

    // fix-09: R15-6, who is listed is chosen from everyone.
    #[test]
    fn someone_online_is_listed_whatever_their_key() {
        let mut all: Vec<Member> = (0..20_001).map(|i| member(i, false)).collect();
        // The last by key is the one online.
        all[20_000].online = true;
        let online = first_shown(all.iter(), Part::Online, false, MAX_SHOWN).0;
        assert_eq!(online.len(), 1);
        assert_eq!(online[0].id, all[20_000].id);
        // Those listed are the first in the order shown, in that order.
        let offline = first_shown(all.iter(), Part::Offline, false, MAX_SHOWN).0;
        assert_eq!(offline.len(), MAX_SHOWN);
        let mut expected: Vec<&Member> = all.iter().filter(|m| !m.online).collect();
        expected.sort_by(|a, b| by_rank_and_name(a, b));
        assert!(offline.iter().zip(&expected).all(|(a, b)| a.id == b.id));
        // Case does not decide, and a higher role comes first.
        let mut a = member(1, true);
        a.name = "bob".into();
        let mut b = member(2, true);
        b.name = "Alice".into();
        let mut c = member(3, true);
        c.name = "zed".into();
        c.role = Role::Admin;
        let order: Vec<&str> = first_shown([&a, &b, &c].into_iter(), Part::Online, false, 10)
            .0
            .iter()
            .map(|m| m.name.as_str())
            .collect();
        assert_eq!(order, ["zed", "Alice", "bob"]);
    }

    #[test]
    fn guests_are_folded_at_the_foot_only_where_the_server_has_the_role() {
        let mut guest_on = member(1, true);
        guest_on.name = "zoe".into();
        let mut guest_off = member(2, false);
        guest_off.name = "adam".into();
        let mut regular_on = member(3, true);
        regular_on.role = Role::Regular;
        let mut mod_off = member(4, false);
        mod_off.role = Role::Mod;
        // A role this program does not know ranks below everyone.
        let mut unknown = member(5, true);
        unknown.role = Role::Unknown;
        unknown.name = "yann".into();
        let all = [&guest_on, &guest_off, &regular_on, &mod_off, &unknown];
        let ids = |part, regular| -> Vec<&str> {
            first_shown(all.into_iter(), part, regular, 10)
                .0
                .iter()
                .map(|m| m.name.as_str())
                .collect()
        };
        // Without the role everybody is listed as online or not.
        assert_eq!(ids(Part::Online, false).len(), 3);
        assert_eq!(ids(Part::Offline, false).len(), 2);
        assert!(ids(Part::Guests, false).is_empty());
        // With it: members and above above, guests below, online first.
        assert_eq!(ids(Part::Online, true), [regular_on.name.as_str()]);
        assert_eq!(ids(Part::Offline, true), [mod_off.name.as_str()]);
        assert_eq!(ids(Part::Guests, true), ["zoe", "yann", "adam"]);
        // How many there are is said of all of them, not of those drawn.
        let (shown, count) = first_shown(all.into_iter(), Part::Guests, true, 1);
        assert_eq!((shown.len(), count), (1, 3));
        assert_eq!(shown[0].name, "zoe");
    }

    #[test]
    fn standing_is_given_and_taken_by_those_above_where_the_server_has_it() {
        use Role::*;
        // Not where the server has no such role.
        assert_eq!(regular_step(false, Owner, Member), None);
        // Moderators and above, about someone below them.
        assert_eq!(regular_step(true, Mod, Member), Some(Regular));
        assert_eq!(regular_step(true, Mod, Regular), Some(Member));
        assert_eq!(regular_step(true, Admin, Member), Some(Regular));
        assert_eq!(regular_step(true, Regular, Member), None);
        assert_eq!(regular_step(true, Member, Member), None);
        // Nothing about one's equals, those above, or a role not known.
        assert_eq!(regular_step(true, Mod, Mod), None);
        assert_eq!(regular_step(true, Mod, Admin), None);
        assert_eq!(regular_step(true, Owner, Admin), None);
        assert_eq!(regular_step(true, Owner, Unknown), None);
        // Taking a higher role away leaves a member where there are guests.
        assert_eq!(demoted(true), Regular);
        assert_eq!(demoted(false), Member);
    }
}
