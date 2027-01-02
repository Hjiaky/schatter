//! Who is on a server (`Members.svelte`): online and offline, by rank and
//! name, and a card for each with what one may do about them.

use rune::{Align, Cursor, Cx, El, ScrollSpec, Side, TextEdit, Tx, col, el, row, text, text_input};
use schatter_core::State;
use schatter_core::wire::MAX_POKE_TEXT;
use schatter_core::wire::{Action, Member, Request, Role};

use super::dialogs::{Moderate, ModerateKind};
use super::i18n::{t, tp};
use super::parts::{self, Face, Kind, Named, Reach, small};
use super::theme::*;
use super::{Acting, Client, Dialog, Menu, MenuKind, cut, time};
use crate::net::Cmd;

/// Whose card is open, and what it stands beside.
pub struct Card {
    pub server: String,
    pub user: String,
    pub anchor: CardAnchor,
    /// Asked for (a press, a key) and kept until it is put away; a card
    /// that opened as the pointer rested goes when the pointer does.
    pub pinned: bool,
}

/// What a card stands beside: an element of the window by its key (a row
/// that stays where it is), or a place pressed, as `[x, y, w, h]` in the
/// window (on a message, which scrolls).
pub enum CardAnchor {
    Key(String),
    Rect([f32; 4]),
}

/// What a card opened from a person's menu stands beside: the element the
/// menu was opened on, as the web's does (`showCard` of `PersonCard`), or,
/// where there is none (a mention inside a message's text is a run of text
/// and no element), the place the menu was opened at.
fn menu_card_anchor(by: Option<&str>, at: (f32, f32)) -> CardAnchor {
    match by {
        Some(k) => CardAnchor::Key(k.to_owned()),
        None => CardAnchor::Rect([at.0, at.1, 1.0, 1.0]),
    }
}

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
    pub(super) fn members(&self, _cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let mut column = super::material::edge(
            col()
                .key("members")
                // `<aside>` on the web: a landmark, which F6 goes to.
                .role("complementary")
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
        // Whose card stands by their row, and whether it was asked for.
        let open = self
            .card
            .as_ref()
            .filter(|c| {
                c.server == key
                    && matches!(&c.anchor, CardAnchor::Key(k) if k.starts_with("member-"))
            })
            .map(|c| (c.user.clone(), c.pinned));
        // Whose menu was opened on their row (a right click).
        let menu_of = match &self.menu {
            Some(Menu {
                at: Some(_),
                kind: MenuKind::Member { server, user, .. },
            }) if *server == key => Some(user.as_str()),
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
                // The arrow turns a quarter when they are open (`.chev`);
                // pointed at, it and the words are lit, with no fill.
                Part::Guests => head
                    .key("members-guests")
                    .gap(S2)
                    .cursor(Cursor::Pointer)
                    .hover_group()
                    .child(
                        small("›", th.text_3)
                            .group_color(th.text)
                            .rotate(if guests_open {
                                std::f32::consts::FRAC_PI_2
                            } else {
                                0.0
                            }),
                    )
                    .child(
                        small(format!("{} — {all}", t("people.group.guests")), th.text_3)
                            .group_color(th.text),
                    )
                    .on_press(|s: &mut Client| {
                        s.prefs.guests_open = !s.prefs.guests_open;
                        s.save_prefs();
                        s.trace(|| format!("guests {}", s.prefs.guests_open));
                    }),
            };
            if !first {
                head = head.mt(S4);
            }
            // The guests sit at the foot of the column (`margin-top: auto`):
            // what room is left goes above them.
            if part == Part::Guests {
                column = column.child(rune::spacer());
            }
            column = column.child(head);
            first = false;
            if part == Part::Guests && !guests_open {
                continue;
            }
            for m in these.into_iter().take(MAX_SHOWN) {
                let face = self.face(&key, &m.id);
                let speaking = self.levels.get(&m.id).copied().unwrap_or(0.0) > super::SPEAKS;
                let timed_out = m.muted_until.is_some_and(|u| u > now);
                let swatches: Vec<_> = m
                    .groups
                    .iter()
                    .take(4)
                    .filter_map(|g| groups.iter().find(|x| x.id == *g))
                    .map(|g| (g.color.as_deref().and_then(chosen), cut(&g.name, 32)))
                    .collect();
                let (k, u) = (key.clone(), m.id.clone());
                let name = cut(&m.name, 32);
                let expanded = open.as_ref().is_some_and(|(u, _)| *u == m.id);
                let pinned = open.as_ref().is_some_and(|(u, p)| *u == m.id && *p);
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
                let row_key = format!("member-{}", m.id);
                let mut line = row()
                    .key(row_key.clone())
                    .reachable()
                    // Says whether their card or their menu is open.
                    .expanded(expanded || menu_of == Some(m.id.as_str()))
                    // and that a press opens a card (`aria-haspopup`).
                    .has_popup(rune::HasPopup::Dialog)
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
                            bot: m.bot,
                        },
                        th,
                    ))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .child(
                                text(name.clone())
                                    .font(if shared.contains(&m.id) {
                                        TEXT_M.lh(18.0)
                                    } else {
                                        TEXT_M
                                    })
                                    .color(colour)
                                    .group_color(th.text)
                                    .truncate()
                                    .help_when_truncated(name),
                            )
                            // Another person here has this name: the start
                            // of the key, under the name. Beside it, it
                            // left of the name a letter.
                            .children(shared.contains(&m.id).then(|| {
                                text(super::chat::short_id(&m.id))
                                    .font(TEXT_S.mono().lh(16.0))
                                    .color(th.text_3)
                                    .truncate()
                                    .help(t("people.sameName"))
                            })),
                    )
                    .children(
                        swatches
                            .into_iter()
                            // The group's name where its colour is.
                            .map(|(c, group)| parts::swatch(c, true, th).help(group)),
                    )
                    .children(m.bot.then(|| small(t("people.bot"), th.text_3).nowrap()))
                    .children(label.map(|l| small(l, th.text_3).nowrap()))
                    // The press that closes the card decides here too: on
                    // release it would find it closed and open it again.
                    // One that only passed by is kept.
                    .press_on_down()
                    .on_press({
                        let (k, u) = (k.clone(), u.clone());
                        move |s: &mut Client| {
                            if pinned {
                                s.card = None;
                                return;
                            }
                            let anchor = CardAnchor::Key(format!("member-{u}"));
                            s.open_card(&k, &u, anchor);
                        }
                    })
                    .on_secondary_press({
                        let (k, u, row_key) = (k.clone(), u.clone(), row_key.clone());
                        move |s: &mut Client, p, _tx| {
                            s.open_person_menu(&k, &u, (p.x, p.y), Some(&row_key));
                        }
                    });
                column = column.child(super::card::rests(line, &k, &u, &row_key));
            }
        }
        column
    }

    /// Opens someone's card (`people.toggle` on the web), beside what it
    /// was opened on: their row in the list of members, their place in a
    /// voice channel, or what was pressed on a message, a mention, a screen
    /// or a poke. Only of a member: of anyone else there is nothing to say
    /// and nothing to do. Their menu, open on someone else, goes.
    pub(super) fn open_card(&mut self, key: &str, user: &str, anchor: CardAnchor) {
        self.open_card_as(key, user, anchor, true);
    }

    /// [`Self::open_card`], kept (`pinned`) or only passing by, as the
    /// pointer rested. Of anyone the server's messages name: someone who
    /// is no longer a member has a card that says so.
    pub(super) fn open_card_as(&mut self, key: &str, user: &str, anchor: CardAnchor, pinned: bool) {
        let Some(state) = self.server(key).and_then(|s| s.state.as_ref()) else {
            return;
        };
        if !schatter_proto::is_hex(user, 64) {
            return;
        }
        let name = cut(&state.name_of(user), 32);
        self.trace(|| {
            if pinned {
                format!("card {name}")
            } else {
                format!("card rest {name}")
            }
        });
        self.menu = None;
        self.copied = None;
        self.card = Some(Card {
            server: key.to_owned(),
            user: user.to_owned(),
            anchor,
            pinned,
        });
        self.card_poke = None;
        self.rest.stop();
        if pinned {
            self.ask_presence(key, user);
        }
    }

    /// When someone was last active, asked for once for a card that was
    /// asked for; one that only passes by costs the server nothing.
    pub(super) fn ask_presence(&mut self, key: &str, user: &str) {
        let asks = self.server(key).is_some_and(|s| {
            s.may_ask_presence(user)
                && s.state
                    .as_ref()
                    .and_then(|st| st.members.get(user))
                    .is_some_and(|m| m.online)
        });
        if asks {
            self.send(Cmd::Request {
                server: key.to_owned(),
                request: Request::PresenceGet {
                    user: user.to_owned(),
                },
            });
        }
    }

    /// Opens someone's menu (`people.openMenu`) at the point of a right
    /// click; a card of someone else does not stay under it.
    pub(super) fn open_person_menu(
        &mut self,
        key: &str,
        user: &str,
        at: (f32, f32),
        anchor: Option<&str>,
    ) {
        let Some(state) = self.server(key).and_then(|s| s.state.as_ref()) else {
            return;
        };
        if !schatter_proto::is_hex(user, 64) {
            return;
        }
        let name = cut(&state.name_of(user), 32);
        self.trace(|| format!("person menu {name}"));
        // A card that only passed by, or somebody else's, does not stay
        // under the menu.
        if self
            .card
            .as_ref()
            .is_some_and(|c| c.server != key || c.user != user || !c.pinned)
        {
            self.card = None;
        }
        self.rest.stop();
        self.menu = Some(Menu {
            at: Some(at),
            kind: MenuKind::Member {
                server: key.to_owned(),
                user: user.to_owned(),
                anchor: anchor.map(str::to_owned),
            },
        });
        self.card_details = false;
    }

    /// A person's key as their card has it (`UserCard.svelte`): sixteen
    /// signs in four groups, since eight can be ground out, the whole key on
    /// hover, and a quiet button that copies the whole key and says so.
    pub(super) fn key_line(&self, user: &str) -> El {
        let th = &self.th;
        let done = self.copied.as_deref() == Some("card-key-copy");
        let (sign, colour, words) = if done {
            ("check", th.accent, t("common.copied"))
        } else {
            ("copy", th.text_3, t("people.copyIdentity"))
        };
        let whole = user.to_owned();
        row()
            .center_y()
            .gap(S1)
            .child(
                text(parts::fingerprint(user))
                    .key("card-key")
                    .font(TEXT_S.mono())
                    .color(th.text_3)
                    .nowrap()
                    .help(user.to_owned()),
            )
            .child(
                parts::icon_btn_sized("card-key-copy", sign, 14.0, colour, th)
                    .size(24.0, 24.0)
                    .my(-2.0)
                    .named(words)
                    // Not on the way of Tab, which starts at what one does
                    // with them: the menu has the same.
                    .tab_index(-1)
                    .on_press_tx(move |c: &mut Client, tx| {
                        c.trace(|| "copied key".to_owned());
                        tx.copy(whole.clone());
                        c.copied = Some("card-key-copy".into());
                    }),
            )
    }

    /// The card that is open, if one is (`PersonCard.svelte` with
    /// `UserCard.svelte`): their picture on a band, name, key, role and
    /// groups, what they are doing, and what one does most with them.
    pub(super) fn card_view(&self, cx: &mut Cx<Client>) -> Option<El> {
        let th = &self.th;
        let card = self.card.as_ref()?;
        let (key, user) = (card.server.as_str(), card.user.as_str());
        let s = self.server(key)?;
        let state = s.state.as_ref()?;
        let mine = user == state.me.id;
        // Of someone who is no longer a member: what is known of them.
        let m = state.members.get(user).or(mine.then_some(&state.me));
        let online = m.is_some_and(|m| m.online);
        let now = time::now_ms();
        let name = match m {
            Some(m) => cut(&m.name, 32),
            None => {
                let known = state.name_of(user);
                // Neither a member nor a former name: the start of the key.
                if known.chars().eq(user.chars().take(8)) {
                    format!("{known}…")
                } else {
                    cut(&known, 32)
                }
            }
        };
        let saved_as = (!mine)
            .then(|| crate::store::saved_as(&self.contacts, user, &state.name_of(user)))
            .flatten();
        let in_voice = state.voice.get(user).and_then(|v| {
            let channel = v.channel.as_deref()?;
            Some((v.clone(), state.channel(channel).map(|c| cut(&c.name, 32))))
        });
        // In the call one is in: their volume is one's own to set.
        let together = !mine
            && self.voice.server.as_deref() == Some(key)
            && in_voice
                .as_ref()
                .is_some_and(|(v, _)| v.channel == self.voice.channel);
        let speaking = together && self.levels.get(user).copied().unwrap_or(0.0) > 0.02;
        let (status, live) = match &in_voice {
            Some((v, Some(channel))) => (
                tp(
                    if v.screen {
                        "people.status.sharing"
                    } else if speaking {
                        "people.status.speaking"
                    } else {
                        "people.status.inVoice"
                    },
                    &[("channel", channel)],
                ),
                true,
            ),
            Some((_, None)) => (t("people.status.voice"), true),
            None if m.is_none() => (t("people.status.gone"), false),
            None if !online => (t("people.status.notConnected"), false),
            None => {
                let idle = s
                    .presence
                    .get(user)
                    .and_then(|p| p.active_at)
                    .map_or(0, |at| now.saturating_sub(at));
                if idle >= 60_000 {
                    (
                        tp("people.status.idle", &[("time", &time::span(idle))]),
                        false,
                    )
                } else {
                    (t("people.status.online"), false)
                }
            }
        };
        let role = match m {
            Some(m) if m.muted_until.is_some_and(|u| u > now) => Some(t("people.timedOut")),
            Some(m) if m.role > Role::Regular => Some(role_label(m.role)),
            _ => None,
        };
        let swatches: Vec<_> = m
            .map(|m| m.groups.as_slice())
            .unwrap_or_default()
            .iter()
            .take(8)
            .filter_map(|g| state.groups.iter().find(|x| x.id == *g))
            .map(|g| {
                parts::swatch(g.color.as_deref().and_then(chosen), true, th).help(cut(&g.name, 32))
            })
            .collect();

        // `.band`: their picture, or the one their key works out to, to
        // the card's edges; the disc rides its lower edge.
        let band = el()
            .key("card-band")
            .w_full()
            .h(96.0)
            .fill(th.surface_rail)
            .child(self.card_picture(key, user, (300.0, 96.0)));
        let who = col()
            .min_w(0.0)
            .grow(1.0)
            .gap(2.0)
            .mt(32.0 + S1)
            .child(name_line(
                // To be copied, as on the web (`.selectable`).
                parts::selection_with_menu(
                    text(if mine {
                        tp("people.nameYou", &[("name", &name)])
                    } else {
                        name.clone()
                    })
                    .font(weight(TEXT_L, MEDIUM).lh(26.0))
                    .color(th.text)
                    .truncate(),
                    "card-name",
                    th,
                ),
                (!mine).then(|| self.contacts.contains_key(user)),
                th,
            ))
            .children(saved_as.map(|saved| {
                let said = tp("people.contactAs", &[("name", saved)]);
                small(said.clone(), th.text_3)
                    .key("card-saved-as")
                    .truncate()
                    .help_when_truncated(said)
            }))
            .child(
                row()
                    .center_y()
                    .gap(S2)
                    .child(self.key_line(user))
                    .children(
                        self.is_bot(key, user)
                            .then(|| small(t("people.bot"), th.text_3).nowrap()),
                    )
                    .children(role.map(|r| small(r, th.text_3).nowrap()))
                    .children(swatches)
                    // What does not fit beside the key goes under it,
                    // inside the card.
                    .flex_wrap(),
            );
        let header = row()
            .items_start()
            .gap(S3)
            .mt(-32.0)
            .min_w(0.0)
            .child(
                // `.rides`: a ring of the card's ground where it rides the band.
                el().radius(32.0)
                    .fill(th.surface)
                    .box_shadow(rune::Shadow {
                        spread: 2.0,
                        color: th.surface,
                        ..rune::Shadow::default()
                    })
                    .child(parts::avatar(
                        Face {
                            user,
                            name: &name,
                            picture: self.face(key, user),
                            size: 64.0,
                            online: online || m.is_none(),
                            speaking,
                            bot: self.is_bot(key, user),
                        },
                        th,
                    )),
            )
            .child(who);

        // `.actions`: the buttons share the row evenly, in equal columns
        // (the web's `flex: 1 1 0`), and one whose words need more takes
        // it from the others rather than let them run out of it.
        let mut shared: Vec<El> = Vec::new();
        if mine {
            shared.push(
                parts::btn_shared("card-profile", t("people.editProfile"), Kind::Plain, th)
                    .on_press_tx(|c: &mut Client, tx| c.open_profile(tx)),
            );
            if s.has("cases_switch") {
                let k = key.to_owned();
                let waiting = if s.has("cases") {
                    self.held(key).map_or(0, |h| h.n)
                } else {
                    0
                };
                let mut b =
                    parts::btn_shared("card-collection", t("people.collection"), Kind::Plain, th)
                        .on_press_tx(move |c: &mut Client, tx| {
                            c.card = None;
                            c.open_collection(k.clone(), tx);
                        });
                if waiting > 0 {
                    // Rides the button's corner (`docs/design/identity.md`,
                    // edge controls): it takes none of the words' room.
                    b = b.child(
                        parts::count(waiting, th)
                            .label(super::i18n::tn("cases.waiting", i64::from(waiting), &[]))
                            .pin(None, Some(-H_COUNT / 2.0), Some(-H_COUNT / 4.0), None)
                            .box_shadow(rune::Shadow {
                                spread: 2.0,
                                color: th.surface,
                                ..rune::Shadow::default()
                            }),
                    );
                }
                shared.push(b);
            }
        } else {
            // Who may not start a conversation with them is not offered it.
            let reach = s.may_reach(user);
            if m.is_some() && s.has("dm") && reach {
                let (k, u) = (key.to_owned(), user.to_owned());
                shared.push(
                    parts::btn_shared("card-dm", t("people.message"), Kind::Primary, th)
                        .on_press_tx(move |c: &mut Client, tx| {
                            c.card = None;
                            c.open_dm(&k, &u, tx);
                        }),
                );
            }
            if s.has("poke") && online && reach {
                let u = user.to_owned();
                let open = self.card_poke.as_ref().is_some_and(|(who, _)| who == user);
                shared.push(
                    parts::btn_shared("card-poke", t("people.poke"), Kind::Plain, th)
                        // The line for why opens under it, and says so.
                        .expanded(open)
                        .on_press(move |c: &mut Client| {
                            if c.card_poke.is_some() {
                                c.card_poke = None;
                                return;
                            }
                            let mut line = TextEdit::new("");
                            line.focused = true;
                            c.card_poke = Some((u.clone(), line));
                        }),
                );
            }
        }
        // The rest is in the menu, under this button.
        let more_open = matches!(
            &self.menu,
            Some(Menu { at: None, kind: MenuKind::Member { user: u, .. } }) if u == user
        );
        let (k, u) = (key.to_owned(), user.to_owned());
        let mut actions = row().gap(S2).child(shared_columns(shared));
        // The menu's button at the right end, also where nothing stands
        // before it: the columns, empty, hold the room.
        let more = el()
            .key("card-more")
            .role("button")
            .has_popup(rune::HasPopup::Menu)
            .expanded(more_open)
            .focusable(true)
            .press_on_return()
            .center()
            .size(H_CONTROL, H_CONTROL)
            .radius(RADIUS_S)
            .hover_fill(th.fill)
            .hover_group()
            .cursor(Cursor::Pointer)
            .child(super::icons::icon_hover("more", 18.0, th.text_3, th.text))
            .named(tp("people.more", &[("name", &name)]))
            .press_on_down()
            .on_press(move |c: &mut Client| {
                if more_open {
                    c.menu = None;
                    return;
                }
                c.menu = Some(Menu {
                    at: None,
                    kind: MenuKind::Member {
                        server: k.clone(),
                        user: u.clone(),
                        anchor: None,
                    },
                });
                c.card_details = false;
            });
        actions = actions.child(more);

        let mut body = col()
            .px(S4)
            .pb(S4)
            .gap(S3)
            .min_w(0.0)
            .child(header)
            .child(
                parts::words(status, if live { th.live } else { th.text_2 })
                    .key("card-status")
                    .wrap(),
            )
            .child(actions);
        // A line for why a poke, which may stay empty.
        if let Some((_, line)) = self.card_poke.as_ref().filter(|(who, _)| who == user) {
            body = body.child(
                row()
                    .gap(S2)
                    .child(
                        row().grow(1.0).min_w(0.0).child(parts::input(
                            text_input(line, TEXT_M)
                                .key("card-poke-text")
                                .single_line()
                                .placeholder(t("people.poke.placeholder"), th.text_3)
                                .label(t("people.poke.placeholder"))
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
                        parts::btn("card-poke-send", t("native.poke.send"), Kind::Primary, th)
                            .on_press(|s: &mut Client| s.poke_go()),
                    ),
            );
        }
        // Their volume, in the call one is in with them.
        if together {
            let volume = self.prefs.volumes.get(user).copied().unwrap_or(1.0);
            let percent = (volume * 100.0).round() as i32;
            let (u, u2) = (user.to_owned(), user.to_owned());
            let said = tp(
                "sidebar.volume.label",
                &[("name", &name), ("percent", &percent.to_string())],
            );
            body = body.child(parts::field(
                said.clone(),
                parts::slider("card-volume", volume / 2.0, th)
                    .label(said)
                    .on_drag(move |c: &mut Client, drag: &mut rune::Drag, _tx| {
                        c.set_volume(&u, parts::slider_part(drag.x, drag.w) * 2.0);
                    })
                    .on_step(move |c: &mut Client, by, _tx| {
                        let now = c.prefs.volumes.get(&u2).copied().unwrap_or(1.0);
                        c.set_volume(&u2, now + by as f32 * 0.05);
                    }),
                th,
            ));
        }
        let float = parts::float(true, th)
            .key("person-card")
            .focusable(true)
            .role("dialog")
            .label(tp("people.card.label", &[("name", &name)]))
            .w(super::card::CARD_WIDTH)
            // What is inside is cut to its corners, not the card itself,
            // whose ring and shadow are drawn outside them.
            .child(col().w_full().clip_rounded(RADIUS).child(band).child(body))
            .raise()
            .on_background_press(|_: &mut Client| {})
            // A press anywhere else puts it away, and still does what it
            // would; one in its menu leaves it. One inside keeps a card
            // that only passed by.
            .on_any_press(|c: &mut Client, _, p: rune::PointerEvent, _: &mut Tx| {
                let outside = p.x < 0.0 || p.y < 0.0 || p.x > p.w || p.y > p.h;
                if !outside {
                    c.pin_card();
                } else if !matches!(
                    &c.menu,
                    Some(Menu {
                        kind: MenuKind::Member { .. },
                        ..
                    })
                ) {
                    c.card = None;
                }
            });
        // Beside its person where there is room, to the right first; else
        // to the left; else below, or above; never past the window's
        // sides. The arrow points at them.
        let float = self.dress_card(Client::card_hover(float), card, cx);
        let window_w = cx.layout_size("schatter").map_or(f32::INFINITY, |s| s[0]);
        let at = |a: Option<[f32; 4]>| {
            a.map_or(Side::Right, |a| {
                super::card::card_side(a, super::card::CARD_WIDTH, window_w)
            })
        };
        let gap = super::card::CARD_GAP;
        Some(match &card.anchor {
            CardAnchor::Key(k) => {
                let side = at(cx.window_layout(k));
                float.anchored(k.clone(), side, Align::Start, gap)
            }
            CardAnchor::Rect([x, y, w, h]) => {
                let side = at(Some([*x, *y, w.max(1.0), h.max(1.0)]));
                el().key("card-at")
                    .absolute(*x, *y)
                    .size(w.max(1.0), h.max(1.0))
                    .child(float.anchored("card-at", side, Align::Start, gap))
            }
        })
    }

    /// Someone's volume, kept and passed on, in steps of five per cent.
    fn set_volume(&mut self, user: &str, volume: f32) {
        let v = if volume.is_finite() {
            ((volume.clamp(0.0, 2.0)) * 20.0).round() / 20.0
        } else {
            1.0
        };
        if self.prefs.volumes.get(user) == Some(&v) {
            return;
        }
        self.prefs.volumes.insert(user.to_owned(), v);
        self.save_prefs();
        self.send(Cmd::SetVolume {
            user: user.to_owned(),
            volume: v,
        });
    }

    /// Saves someone as a contact, or lets go of them: on this device and
    /// for this person alone, so nothing is sent.
    fn toggle_contact(&mut self, key: &str, user: &str) {
        self.menu = None;
        let Some(state) = self.server(key).and_then(|s| s.state.as_ref()) else {
            return;
        };
        let name = crate::names::to_save(user, &state.name_of(user));
        let saving = !self.contacts.contains_key(user);
        // Read anew: a list that did not read is not written over.
        let changed = self.store.contacts().and_then(|mut all| {
            if saving {
                all.insert(user.to_owned(), name);
            } else {
                all.remove(user);
            }
            self.store.save_contacts(&all).map(|()| all)
        });
        match changed {
            Ok(all) => self.contacts = all,
            Err(why) => {
                log::warn!("{why}");
                self.say_notice(t(if saving {
                    "people.contactNotKept"
                } else {
                    "people.contactNotRemoved"
                }));
            }
        }
        self.trace(|| format!("contacts {}", self.contacts.len()));
    }

    /// Someone's menu (the web's person menu): their card, their key, how
    /// they are connected, and what one may do about them.
    pub(super) fn person_menu(&self, key: &str, user: &str, from_card: bool) -> Vec<El> {
        let th = &self.th;
        let mut out = Vec::new();
        let Some(s) = self.server(key) else {
            return out;
        };
        let Some(state) = &s.state else { return out };
        let m = state.members.get(user).cloned();
        let me = state.me.clone();
        let (k, u) = (key.to_owned(), user.to_owned());
        let item = |id: &str, label: String, danger: bool| {
            parts::menu_item(format!("{id}-{u}"), None, label, danger, th)
        };
        if !from_card && self.card.is_none() {
            let (k, u2) = (k.clone(), u.clone());
            out.push(item("card-show", t("people.showCard"), false).on_press(
                move |c: &mut Client| {
                    // Beside the element the menu was opened on; where
                    // there is none (a mention inside a message), where
                    // the pointer was.
                    let at = c.menu.as_ref().and_then(|m| m.at).unwrap_or((0.0, 0.0));
                    let by = c.menu.as_ref().and_then(|m| match &m.kind {
                        MenuKind::Member { anchor, .. } => anchor.as_deref(),
                        _ => None,
                    });
                    let anchor = menu_card_anchor(by, at);
                    c.open_card(&k, &u2, anchor);
                },
            ));
        }
        {
            let u2 = u.clone();
            out.push(
                item(
                    "card-copy",
                    if self.copied.as_deref() == Some("card-copy") {
                        t("common.copied")
                    } else {
                        t("people.copyIdentity")
                    },
                    false,
                )
                .on_press_tx(move |this: &mut Client, tx| {
                    // The menu stays, and its entry says so, as the web's.
                    tx.copy(u2.clone());
                    this.copied = Some("card-copy".into());
                }),
            );
        }
        let mine = user == me.id;
        let contact = {
            let (k, u2) = (k.clone(), u.clone());
            item(
                "card-contact",
                if self.contacts.contains_key(user) {
                    t("people.removeContact")
                } else {
                    t("people.saveContact")
                },
                false,
            )
            .on_press(move |this: &mut Client| this.toggle_contact(&k, &u2))
        };
        // Of someone who is no longer a member there is nothing more to do.
        let Some(m) = m else {
            out.extend((!mine).then_some(contact));
            return out;
        };
        let groups = state.groups.clone();
        let has = |f: &str| s.has(f);
        let (dm, presence_on, moderation, acl) =
            (has("dm"), s.may_ask_presence(user), has("mod"), has("acl"));
        let blocked = s.blocked.iter().any(|b| b == user);
        let presence = s.presence.get(user).cloned();
        let in_voice = state.voice.get(user).cloned();
        let can_manage = s.can_manage();
        let knows_bots = s.has("bot");
        let outranks = me.role > m.role;
        let regular = has_regular(state);
        let timed_out = m.muted_until.is_some_and(|u| u > time::now_ms());
        let name = cut(&m.name, 32);
        // How they are connected (`.facts`), behind "Connection details".
        if presence_on {
            let details = self.card_details;
            out.push(
                item("presence-details", t("people.connection"), false)
                    .child(el().grow(1.0))
                    .child(
                        el().rotate(if details {
                            0.0
                        } else {
                            -std::f32::consts::FRAC_PI_2
                        })
                        .child(super::icons::icon("chevron", 14.0, th.text_3)),
                    )
                    .on_press(|s: &mut Client| s.card_details = !s.card_details),
            );
        }
        if presence_on
            && self.card_details
            && let Some(p) = &presence
        {
            let now = time::now_ms();
            let mut facts: Vec<(String, String, Option<String>)> = vec![];
            match p.online_since {
                Some(since) => {
                    facts.push((
                        t("people.connectedFor"),
                        time::span(now.saturating_sub(since)),
                        None,
                    ));
                    let idle = p.active_at.map_or(0, |at| now.saturating_sub(at));
                    facts.push((
                        t("people.idleFor"),
                        if idle < 60_000 {
                            t("people.activeNow")
                        } else {
                            time::span(idle)
                        },
                        None,
                    ));
                }
                None => facts.push((t("people.connected"), t("people.notConnected"), None)),
            }
            // The day, and on hover the whole date with its time.
            facts.push((
                t("people.memberSince"),
                time::date(p.joined_at),
                Some(time::full(p.joined_at)),
            ));
            if p.online_since.is_some() {
                facts.push((t("people.devices"), p.devices.to_string(), None));
            }
            let mut well = col()
                .key("presence")
                .w_full()
                .mt(2.0)
                .mb(S1)
                .px(S3)
                .py(S2)
                .gap(S1)
                .radius(RADIUS_S)
                .fill(th.surface_rail)
                .border(1.0, th.line());
            if p.voice.is_some() {
                well = well.child(small(t("people.facts.connection"), th.text_3));
            }
            well = well.child(fact_table_with(facts, th));
            if let Some(v) = &p.voice {
                let percent = |l: Option<f32>| {
                    l.filter(|r| r.is_finite()).map_or("–".to_owned(), |l| {
                        format!("{:.1} %", (l * 100.0).clamp(0.0, 100.0))
                    })
                };
                let both = |up: String, down: String| format!("↑ {up}   ↓ {down}");
                well = well
                    .child(small(t("people.facts.voice"), th.text_3).mt(S2))
                    .child(fact_table(
                        vec![
                            (
                                t("people.inVoiceFor.short"),
                                time::span(now.saturating_sub(v.since)),
                            ),
                            (
                                t("people.ping"),
                                v.rtt.filter(|r| r.is_finite()).map_or("–".to_owned(), |r| {
                                    format!("{:.0} ms", r.clamp(0.0, 100_000.0))
                                }),
                            ),
                            (
                                t("people.loss.short"),
                                both(percent(v.loss_up), percent(v.loss_down)),
                            ),
                            (
                                t("people.rate.short"),
                                both(
                                    format!("{}/s", super::chat::size(v.rate_up)),
                                    format!("{}/s", super::chat::size(v.rate_down)),
                                ),
                            ),
                            (
                                t("people.total.short"),
                                both(
                                    super::chat::size(v.bytes_up),
                                    super::chat::size(v.bytes_down),
                                ),
                            ),
                        ],
                        th,
                    ));
            }
            out.push(well);
        }
        out.extend((!mine).then_some(contact));
        // Their conversation with us, where there is one: quiet, or heard
        // again. What comes in is still counted.
        let talk = state.dms.iter().find(|d| d.peer == user);
        if dm
            && !mine
            && s.has("read")
            && let Some(talk) = talk
        {
            let quiet = s.level(&talk.channel) == "none";
            let (k, scope) = (k.clone(), talk.channel.clone());
            out.push(
                item(
                    "card-dm-mute",
                    if quiet {
                        t("people.dmUnmute")
                    } else {
                        t("people.dmMute")
                    },
                    false,
                )
                .on_press(move |this: &mut Client| {
                    this.send(Cmd::Request {
                        server: k.clone(),
                        request: Request::NotifySet {
                            scope: scope.clone(),
                            level: (!quiet).then(|| "none".to_owned()),
                        },
                    });
                    this.menu = None;
                }),
            );
        }
        if dm && !mine {
            let (k, u2) = (k.clone(), u.clone());
            out.push(
                item(
                    "card-block",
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
        // Roles: the owner makes admins, admins make moderators.
        if !mine && me.role == Role::Owner && m.role != Role::Owner {
            let is_admin = m.role == Role::Admin;
            let (k, u2) = (k.clone(), u.clone());
            out.push(
                item(
                    "card-admin",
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
        // Whether they are a program: an admin's word, about someone below.
        if !mine && knows_bots && me.role >= Role::Admin && outranks {
            let is_bot = m.bot;
            let (k, u2) = (k.clone(), u.clone());
            out.push(
                item(
                    "card-bot",
                    if is_bot {
                        t("people.removeBot")
                    } else {
                        t("people.makeBot")
                    },
                    false,
                )
                .on_press(move |this: &mut Client| {
                    this.act(
                        &k,
                        Action::Bot {
                            user: u2.clone(),
                            on: !is_bot,
                        },
                        Acting::Other,
                    );
                    this.menu = None;
                }),
            );
        }
        // Groups.
        if can_manage && acl && !groups.is_empty() {
            out.push(
                row()
                    .px(S3)
                    .pt(S2)
                    .child(small(t("people.groups"), th.text_3)),
            );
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
        // Cases to give.
        if !mine {
            out.extend(self.card_cases(key, user));
        }
        // Moderation, of someone below.
        if !mine && moderation && outranks {
            if let Some(v) = in_voice {
                let (kg, u2) = (k.clone(), u.clone());
                let gagged = v.gagged;
                out.push(
                    item(
                        "card-gag",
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
                out.push(item("card-vkick", t("people.voiceKick"), false).on_press(
                    move |this: &mut Client| {
                        this.act(&k, Action::VoiceKick { user: u2.clone() }, Acting::Other);
                        this.menu = None;
                    },
                ));
            }
            if timed_out {
                let (k, u2) = (k.clone(), u.clone());
                out.push(
                    item("card-untimeout", t("people.endTimeout"), false).on_press(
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
                out.push(item(id, label, kind != ModerateKind::Timeout).on_press_tx(
                    move |this: &mut Client, tx| {
                        let d = Moderate::new(this, k.clone(), u2.clone(), n.clone(), kind);
                        this.open(Dialog::Moderate(d), tx);
                    },
                ));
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
                text(title.clone())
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
                // Said as it comes, by who pokes.
                parts::float(true, th)
                    .role("alert")
                    .label(title.clone())
                    .child(
                        row()
                            .center_y()
                            .gap(S3)
                            .py(S3)
                            .pr(S3)
                            .pl(S4)
                            .child({
                                // Who poked opens their card, and their menu.
                                let face = format!("poke-face-{}-{}", s.key, p.id);
                                let (k, u, k2, u2) =
                                    (s.key.clone(), p.from.clone(), s.key.clone(), p.from.clone());
                                let anchor = face.clone();
                                let anchor2 = face.clone();
                                let held = self.card_by(&face);
                                let face_el = el()
                                    .key(face.clone())
                                    .cursor(Cursor::Pointer)
                                    .expanded(held.is_some())
                                    .has_popup(rune::HasPopup::Dialog)
                                    .child(parts::avatar(
                                        Face {
                                            user: &p.from,
                                            name: &name,
                                            picture: self.face(&s.key, &p.from),
                                            size: 32.0,
                                            online: true,
                                            speaking: false,
                                            bot: self.is_bot(&s.key, &p.from),
                                        },
                                        th,
                                    ))
                                    .press_on_down()
                                    .on_press(move |c: &mut Client| {
                                        // A card asked for closes on a second
                                        // press; one that passed by is kept.
                                        if held == Some(true) {
                                            c.card = None;
                                        } else {
                                            c.open_card(&k, &u, CardAnchor::Key(anchor.clone()));
                                        }
                                    })
                                    .on_secondary_press({
                                        let (k2, u2) = (k2.clone(), u2.clone());
                                        move |c: &mut Client, p, _tx| {
                                            c.open_person_menu(
                                                &k2,
                                                &u2,
                                                (p.x, p.y),
                                                Some(&anchor2),
                                            );
                                        }
                                    });
                                super::card::rests(face_el, &k2, &u2, &face)
                            })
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
        // Laid at the top of the window by `top_floats`.
        any.then_some(list)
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
    fact_table_with(
        facts
            .into_iter()
            .map(|(what, value)| (what, value, None))
            .collect(),
        th,
    )
}

/// [`fact_table`], a value with more to it on hover (the whole date).
fn fact_table_with(facts: Vec<(String, String, Option<String>)>, th: &Theme) -> El {
    col()
        .px(S3)
        .pb(S2)
        .gap(2.0)
        .children(facts.into_iter().map(|(what, value, more)| {
            let value = small(value, th.text);
            row()
                .justify_between()
                .gap(S3)
                .child(small(what, th.text_2))
                .child(match more {
                    Some(more) => value.help(more),
                    None => value,
                })
        }))
}

/// The name on a card and, for a contact, the check beside it (`contact`:
/// `None` on one's own card). The check has a place at the card's edge that
/// is kept free without one too: no name reaches it, so what stands there
/// is the program's word and not the name's.
fn name_line(name: El, contact: Option<bool>, th: &Theme) -> El {
    let place = contact.map(|on| {
        let place = el().key("card-contact-place").size(H_COUNT, H_COUNT);
        if !on {
            return place;
        }
        place
            .key("card-contact")
            .center()
            .radius(H_COUNT / 2.0)
            .fill(th.accent)
            .role("image")
            .child(super::icons::icon("check", 12.0, th.on_accent))
            .named(t("people.contact"))
    });
    row()
        .w_full()
        .min_w(0.0)
        .center_y()
        .gap(S2)
        .child(row().grow(1.0).min_w(0.0).child(name))
        .children(place)
}

/// The card's buttons, in equal columns (the web's `flex: 1 1 0`).
fn shared_columns(shared: Vec<El>) -> El {
    el().key("card-shared")
        .grow(1.0)
        .min_w(0.0)
        .equal_columns(shared.len().max(1))
        .gap(S2)
        .children(shared)
}

#[cfg(test)]
mod tests {
    /// The card's buttons stay inside it whatever their words: where a
    /// part is narrower than they are, they take a second line in it.
    #[test]
    fn the_cards_buttons_keep_inside_it() {
        // Rune hands a view its state as it is kept.
        #[allow(clippy::trivially_copy_pass_by_ref)]
        fn view(german: &bool, _: &mut rune::Cx<bool>) -> El {
            let th = Theme::new(&super::super::theme::Look::default(), false);
            let (a, b) = if *german {
                ("Profil bearbeiten", "Sammlung")
            } else {
                ("Edit profile", "Collection")
            };
            let shared = vec![
                parts::btn_shared("a", a, Kind::Plain, &th),
                parts::btn_shared("b", b, Kind::Plain, &th),
            ];
            // As wide as the card's body.
            let inner = super::super::card::CARD_WIDTH - 2.0 * S4;
            col().child(
                el().w(inner).child(
                    row()
                        .w_full()
                        .gap(S2)
                        .child(shared_columns(shared))
                        .child(el().key("m").size(H_CONTROL, H_CONTROL)),
                ),
            )
        }
        let inner = super::super::card::CARD_WIDTH - 2.0 * S4;
        fn english() -> bool {
            false
        }
        fn german() -> bool {
            true
        }
        for (german, start) in [(false, english as fn() -> bool), (true, german)] {
            let spec = rune::AppSpec::new("card", (600.0, 300.0), start, view);
            let mut rt =
                rune::App::new(spec).headless_runtime((600.0, 300.0), rune::Env::default());
            rt.frame(0.0);
            let [a, b, m] = ["a", "b", "m"].map(|k| rt.presented(k).unwrap().0);
            assert_eq!(m[0] + m[2], inner, "{german}: {m:?}");
            assert_eq!(a[2], b[2], "{german}");
            assert!(b[0] + b[2] <= m[0], "{german}: {b:?} {m:?}");
            // Two lines only where one does not fit.
            assert_eq!(a[3] > H_CONTROL, german, "{german}: {a:?}");
            assert_eq!(a[3], b[3], "{german}");
        }
    }

    use super::*;

    /// The check is beside the name and only on a contact's card, and its
    /// place is out of reach of every name, also where there is no check.
    #[test]
    fn no_name_reaches_the_place_of_the_contacts_check() {
        fn view(on: &Option<bool>, _: &mut rune::Cx<Option<bool>>) -> El {
            let th = Theme::new(&super::super::theme::Look::default(), false);
            let name = text("✅".repeat(32)).key("name").truncate();
            col().child(el().w(190.0).child(name_line(name, *on, &th)))
        }
        let starts: [fn() -> Option<bool>; 3] = [|| None, || Some(false), || Some(true)];
        for start in starts {
            let spec = rune::AppSpec::new("name", (600.0, 300.0), start, view);
            let mut rt =
                rune::App::new(spec).headless_runtime((600.0, 300.0), rune::Env::default());
            rt.frame(0.0);
            let name = rt.presented("name").unwrap().0;
            let check = rt.presented("card-contact").map(|p| p.0);
            assert_eq!(check.is_some(), start() == Some(true));
            let room = if start().is_some() {
                190.0 - H_COUNT - S2
            } else {
                190.0
            };
            assert!(name[0] + name[2] <= room, "{:?}: {name:?}", start());
            if let Some(check) = check {
                assert_eq!(check[0], 190.0 - H_COUNT);
            }
        }
    }

    fn member(i: usize, online: bool) -> Member {
        Member {
            id: format!("{i:064x}"),
            name: format!("Name {}", 30_000 - i),
            role: Role::Member,
            online,
            gone: false,
            bot: false,
            muted_until: None,
            groups: Vec::new(),
            avatar: None,
            card: None,
            skin: None,
            dm_key: None,
        }
    }

    #[test]
    fn a_card_from_a_menu_stands_by_the_element_the_menu_was_opened_on() {
        match menu_card_anchor(Some("member-ab"), (10.0, 20.0)) {
            CardAnchor::Key(k) => assert_eq!(k, "member-ab"),
            CardAnchor::Rect(_) => panic!("stood where the pointer was"),
        }
        // A mention in a message's text has no element: the pointer's place.
        match menu_card_anchor(None, (10.0, 20.0)) {
            CardAnchor::Rect(r) => assert_eq!(r, [10.0, 20.0, 1.0, 1.0]),
            CardAnchor::Key(_) => panic!("no element to stand by"),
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
