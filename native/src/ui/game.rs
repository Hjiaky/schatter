//! A game in the window: the Games button in the channel's header that
//! starts one, the tile above the messages that draws it (where a watched
//! screen stands), and the invitation under a message. The
//! game itself runs on a thread of its own (`play.rs`, `crates/game`):
//! its players at this window, or a table on a server that someone invited
//! to with a message. Which games there are is `play::GAMES`: the menu has
//! a row for each. The window only takes its newest picture when it
//! draws, and never waits for it.

use std::time::Duration;

use rune::{Cursor, Cx, El, KeyEvent, Phase, Tx, col, el, row, text};
use schatter_core::wire::{Action, Message};

use super::i18n::{language, t, tn, tp};
use super::parts::{self, Kind, Named, Reach};
use super::theme::*;
use super::{Acting, Client, Menu, MenuKind, cut};
use crate::net::{Cmd, Key, Started, games_off};
use crate::play::{self, GameInfo, Invitation, Play};

/// The height of a line of running text and of small text, as the window
/// had them before (1.618 of the size).
const LINE: f32 = 24.0;
const LINE_S: f32 = 21.0;

/// An invitation under a message, and what can be done about it here.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct RowGame {
    pub server: Key,
    pub table: String,
    pub channel: String,
    /// The game's id, where this program has it, and how many play.
    pub game: &'static str,
    pub seats: u32,
    /// What the row says instead of a button, when there is no joining.
    pub note: Option<String>,
}

impl Client {
    /// The invitation `m` carries on `server`, if its author signed one,
    /// and what this program can do about it. Only a signed one is an
    /// invitation: the server could otherwise invite in anyone's name.
    pub(super) fn row_game(&self, server: &str, m: &Message, verified: bool) -> Option<RowGame> {
        if !verified {
            return None;
        }
        // One for a table in another channel is none.
        let invitation = Invitation::read_in(m.meta.as_deref()?, &m.channel)?;
        let s = self.server(server)?;
        let note = if !s.has("table") {
            Some(t("native.game.noteOff"))
        } else if s.is_guest() {
            Some(t("native.guests.noGames"))
        } else if invitation.playable().is_none() {
            Some(t("native.game.noteMissing"))
        } else if m.author
            == s.state
                .as_ref()
                .map_or_else(|| self.me_on(server), |st| st.me.id.clone())
        {
            Some(t("native.game.noteMine"))
        } else if self.play.as_ref().is_some_and(|p| {
            !p.over && p.server() == Some(server) && p.table() == Some(invitation.table.as_str())
        }) || self
            .waiting
            .as_ref()
            .is_some_and(|w| w.server == server && w.table == invitation.table)
        {
            Some(t("native.game.noteHere"))
        } else {
            None
        };
        Some(RowGame {
            server: server.to_owned(),
            game: invitation.playable().map_or("", |g| g.id),
            seats: invitation.seats,
            table: invitation.table,
            channel: invitation.channel,
            note,
        })
    }

    /// Says when a server starts or stops having tables; a game at one of
    /// its tables ends with them.
    pub(super) fn tables_now(&mut self, server: &str) {
        let Some(on) = self
            .server(server)
            .filter(|s| s.state.is_some())
            .map(|s| s.has("table"))
        else {
            return;
        };
        if self.tables.get(server) == Some(&on) {
            return;
        }
        self.tables.insert(server.to_owned(), on);
        self.trace(|| format!("tables {}", if on { "on" } else { "off" }));
        // Said in these words even if the table's end came first: it is
        // the reason.
        let here = self
            .play
            .as_ref()
            .is_some_and(|p| p.server() == Some(server));
        if !on && here {
            let why = games_off();
            self.trace(|| format!("game ended {why}"));
            if let Some(play) = &mut self.play {
                play.end(&why);
            }
        }
        // Invitations say whether they can be taken up.
        self.rebuild();
    }

    /// The game picked in the Games menu.
    pub(super) fn picked_game(&self) -> &'static GameInfo {
        play::game(self.game_pick).unwrap_or(&play::GAMES[0])
    }

    /// How many play `game` when it is started from here: what was set,
    /// held to what the game takes.
    pub(super) fn seats_for(&self, game: &GameInfo) -> u32 {
        game.seats(self.game_seats.get(game.id).copied().unwrap_or(game.min))
    }

    /// Starts the game picked for its players at this window, or ends the
    /// one there is.
    pub(super) fn toggle_game(&mut self, tx: &mut Tx) {
        if self.play.is_some() {
            self.close_game(tx);
            return;
        }
        // A game here takes the place of a table that waits.
        if self.waiting.take().is_some() {
            self.send(Cmd::LeaveTable);
        }
        let game = self.picked_game();
        match Play::hot_seat(game, self.seats_for(game)) {
            Ok(play) => {
                self.trace(|| format!("game started {} hot-seat", game.id));
                self.open_game(play, tx);
            }
            Err(why) => self.say_notice(why),
        }
    }

    /// Ends the game on screen; one at a table is left.
    pub(super) fn close_game(&mut self, _tx: &mut Tx) {
        // A table whose game has not begun is left too.
        if self.play.is_none() && self.waiting.take().is_some() {
            self.send(Cmd::LeaveTable);
            self.trace(|| "game closed".into());
            self.rebuild();
        }
        if let Some(play) = self.play.take() {
            if play.table().is_some() {
                self.send(Cmd::LeaveTable);
            }
            self.trace(|| "game closed".into());
            self.play_turn = None;
            self.composer.focused = true;
            self.rebuild();
        }
    }

    /// Shows `play` in the panel, in place of a game there was, and gives
    /// it the keys. The window looks at it from then on (`play_tick`).
    fn open_game(&mut self, play: Play, tx: &mut Tx) {
        if let Some(old) = self.play.replace(play)
            && old
                .table()
                .is_some_and(|t| Some(t) != self.play.as_ref().and_then(|p| p.table()))
        {
            self.send(Cmd::LeaveTable);
        }
        self.play_turn = None;
        // A game with words of its own says them in the window's language.
        if let Some(play) = &self.play {
            play.language(i32::from(language() == "de"));
        }
        // The panel is drawn with this change, or was there already.
        tx.focus_when_shown("game-panel", false);
        self.composer.focused = false;
        self.game_keys = true;
        tx.wake_after(Duration::ZERO);
        self.rebuild();
    }

    /// A game at a table started, on the connection's thread.
    pub(super) fn game_started(&mut self, started: Started, tx: &mut Tx) {
        self.trace(|| {
            format!(
                "game started {} table seat={}",
                started.game,
                started.seat.map_or(-1, i64::from)
            )
        });
        let kind = play::Kind::Table {
            game: started.game,
            server: started.server,
            table: started.table,
            seat: started.seat,
            seats: started.seats,
        };
        self.open_game(Play::new(kind, started.handle), tx);
    }

    /// The game at `table` on `server` ended from outside.
    pub(super) fn game_over(&mut self, server: &str, table: &str, why: &str) {
        let ends = self
            .play
            .as_ref()
            .is_some_and(|p| p.server() == Some(server) && p.table() == Some(table) && !p.over);
        if ends {
            self.trace(|| format!("game ended {why}"));
            if let Some(play) = &mut self.play {
                play.end(why);
            }
            self.rebuild();
        }
    }

    /// Invites the channel on screen to the game picked, at a table, or
    /// closes the game there is.
    pub(super) fn invite_game(&mut self, tx: &mut Tx) {
        if self.play.is_some() || self.waiting.is_some() {
            self.close_game(tx);
            return;
        }
        let Some(s) = self.active_server() else {
            return;
        };
        let (Some(channel), server) = (s.selected.clone(), s.key.clone()) else {
            return;
        };
        // No tables in encrypted channels yet, and no button for them.
        if schatter_proto::is_enc_channel(&channel) {
            return;
        }
        if !s.has("table") {
            self.say_notice(t("native.game.off"));
            return;
        }
        if s.is_guest() {
            self.say_notice(t("native.guests.noGames"));
            return;
        }
        let game = self.picked_game();
        self.send(Cmd::Invite {
            server,
            channel,
            game: game.id,
            seats: self.seats_for(game),
        });
    }

    /// Joins the game of `g`'s table, from an invitation to a game this
    /// program has.
    pub(super) fn join_game(&mut self, g: RowGame) {
        let RowGame {
            server,
            table,
            channel,
            game,
            seats,
            ..
        } = g;
        let here = self
            .play
            .as_ref()
            .is_some_and(|p| p.server() == Some(server.as_str()) && p.table() == Some(&table));
        if here {
            return;
        }
        self.trace(|| format!("game joining {table}"));
        self.send(Cmd::JoinTable {
            server,
            table,
            channel,
            game,
            seats,
        });
    }

    /// Joins the newest game in the channel on screen that can be joined.
    pub(super) fn join_newest_game(&mut self) {
        let newest = self.rows.iter().rev().find_map(|row| match row {
            super::chat::Row::Msg(m) => m.game.clone().filter(|g| g.note.is_none()),
            _ => None,
        });
        match newest {
            Some(g) => self.join_game(g),
            None => self.say_notice(t("native.game.noGame")),
        }
    }

    pub(super) fn toggle_game_sound(&mut self) {
        self.game_sound = !self.game_sound;
        let on = self.game_sound;
        self.trace(|| format!("game sounds {}", if on { "on" } else { "off" }));
    }

    /// Takes the game's newest picture and events, and says whether what
    /// is drawn changed. The hub calls it on every poll; while a game is
    /// there it asks to be woken for the next look itself, as often as the
    /// screen is drawn: the game draws on its own thread.
    pub(super) fn play_tick(&mut self, tx: &mut Tx) -> bool {
        let Some(play) = &mut self.play else {
            return false;
        };
        tx.wake_after(Duration::from_millis(16));
        let looked = play.look();
        let turn = play.picture.as_ref().map(|p| (p.seat, p.your_turn));
        let on = self.game_sound;
        let mut lines = Vec::new();
        let mut sounds = Vec::new();
        for event in &looked.events {
            lines.push(match event {
                schatter_game::Event::Log { seat, text } => format!(
                    "game log seat={} {}",
                    seat.map_or(-1, i64::from),
                    cut(text, 256)
                ),
                schatter_game::Event::Finished(text) => format!("game finished {}", cut(text, 256)),
                schatter_game::Event::Stopped(why) => format!("game stopped {}", cut(why, 256)),
                schatter_game::Event::Refused(why) => format!("game refused {}", cut(why, 256)),
                schatter_game::Event::Sound(sound) => {
                    if on {
                        sounds.push(*sound);
                    }
                    format!(
                        "game sound {} {}{}",
                        sound.kind.name(),
                        sound.volume,
                        if on { "" } else { " off" }
                    )
                }
            });
        }
        if turn != self.play_turn {
            if let Some((Some(seat), true)) = turn {
                lines.push(format!("game turn seat={seat}"));
            }
            self.play_turn = turn;
        }
        for sound in sounds {
            self.send(Cmd::GameSound(sound));
        }
        for line in lines {
            self.trace(|| line);
        }
        looked.changed
    }

    /// The Games button in the channel's header: every game, and all
    /// that can be done about one, is behind it (the keys are a shortcut,
    /// not the only way). In the accent while its menu is open or a game is.
    pub(super) fn games_button(&self, key: &str, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let open = matches!(
            &self.menu,
            Some(Menu { at: None, kind: MenuKind::Games(k) }) if k == key
        );
        let lit = open || self.play.is_some() || self.waiting.is_some();
        let k = key.to_owned();
        let width = 320.0;
        let menu = self.menu_here(
            |m| matches!(m, MenuKind::Games(_)),
            H_ICON + S1,
            H_ICON - width,
            width,
            S1,
            cx,
        );
        el().child(
            parts::icon_btn_c(
                "games-menu",
                "gamepad",
                if lit { th.accent } else { th.text_3 },
                th,
            )
            .label(t("games.menu"))
            .named(t("games.menu"))
            .on_press(move |s: &mut Client| {
                s.menu = (!open).then(|| Menu {
                    at: None,
                    kind: MenuKind::Games(k.clone()),
                });
            }),
        )
        .children(menu)
    }

    /// What the Games button offers on `key`, as the web client's does:
    /// the game there is (its sounds, closing it); or the games there are,
    /// a row each, and under the one picked what starts it (inviting the
    /// channel, its players at this window) and for how many; joining the
    /// newest invitation; and where tables are off, why, and for whoever
    /// may, switching them on.
    pub(super) fn games_menu(&self, key: &str, _cx: &mut Cx<Client>) -> Vec<El> {
        let th = &self.th;
        let item = |id: String, label: String| parts::menu_item(id, None, label, false, th).px(S2);
        let head = |label: String| {
            el().px(S2)
                .pt(S2)
                .pb(S1)
                .child(parts::small(label, th.text_3).font(TEXT_S.lh(LINE_S)))
        };
        let hint = |label: String| {
            el().px(S2).pt(S1).pb(S2).child(
                parts::small(label, th.text_3)
                    .font(TEXT_S.lh(LINE_S))
                    .wrap()
                    .w_full(),
            )
        };
        // Sitting at a table whose game has not begun: who is there, and
        // a way to get up.
        if self.play.is_none()
            && let Some(w) = &self.waiting
        {
            return vec![
                head(t(&format!("games.name.{}", w.game))),
                hint(tp(
                    "games.waitingJoin",
                    &[
                        ("here", &w.here.to_string()),
                        ("seats", &w.seats.to_string()),
                    ],
                )),
                item("game-close".into(), t("games.leave")).on_press_tx(|s: &mut Client, tx| {
                    s.menu = None;
                    s.close_game(tx);
                }),
            ];
        }
        if let Some(play) = &self.play {
            return vec![
                head(t(&format!("games.name.{}", play.game()))),
                item(
                    "game-sound-menu".into(),
                    if self.game_sound {
                        t("games.soundTurnOff")
                    } else {
                        t("games.soundTurnOn")
                    },
                )
                .on_press(|s: &mut Client| {
                    s.menu = None;
                    s.toggle_game_sound();
                }),
                item("game-close".into(), t("games.close")).on_press_tx(|s: &mut Client, tx| {
                    s.menu = None;
                    s.close_game(tx);
                }),
            ];
        }
        let mut items = vec![head(t("games.menu"))];
        let Some(s) = self.server(key) else {
            return items;
        };
        // A guest sits at no table; a game at this window needs none.
        let guest = s.is_guest();
        let tables = s.has("table") && !guest;
        let may_switch = s.can_manage() && s.has("table_switch");
        let channel_here = s.state.is_some() && s.selected.is_some();
        let newest = self.rows.iter().rev().find_map(|row| match row {
            super::chat::Row::Msg(m) => m.game.clone().filter(|g| g.note.is_none()),
            _ => None,
        });
        if guest {
            items.push(hint(t("native.guests.noGames")));
        } else if !tables {
            // Said, not hidden: someone invited elsewhere should learn why
            // there is no way to play here.
            items.push(hint(t("games.off")));
            if may_switch {
                let k = key.to_owned();
                items.push(item("tables-on".into(), t("games.switchOn")).on_press(
                    move |s: &mut Client| {
                        s.menu = None;
                        s.act(&k, Action::Tables { on: true }, Acting::Other);
                    },
                ));
            }
        } else if let Some(g) = newest {
            let name = t(&format!("games.name.{}", g.game));
            items.push(
                item(
                    "game-join-newest".into(),
                    tp("games.joinNewestOf", &[("game", &name)]),
                )
                .on_press(move |s: &mut Client| {
                    s.menu = None;
                    s.join_game(g.clone());
                }),
            );
        }
        let picked = self.picked_game();
        for game in &play::GAMES {
            let seats = if game.min == game.max {
                tn("games.seats", i64::from(game.min), &[])
            } else {
                tp(
                    "games.seatsRange",
                    &[
                        ("min", &game.min.to_string()),
                        ("max", &game.max.to_string()),
                    ],
                )
            };
            // `.game`: the name, and how many play at the end of its line.
            let picked_now = game.id == picked.id;
            let id = game.id;
            let line = row()
                .key(format!("game-pick-{id}"))
                .role("menuitemradio")
                .focusable(true)
                .press_on_return()
                .center_y()
                .gap(S2)
                .w_full()
                .min_h(H_ROW)
                .px(S2)
                .radius(RADIUS_S)
                .hover_fill(th.fill_hover)
                .hover_group()
                .cursor(Cursor::Pointer)
                .checked(picked_now)
                .child(
                    text(t(&format!("games.name.{id}")))
                        .font(weight(TEXT_M, MEDIUM))
                        .color(if picked_now { th.accent } else { th.text_2 })
                        .group_color(if picked_now { th.accent } else { th.text })
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(parts::small(seats, th.text_3).nowrap())
                .on_press(move |s: &mut Client| s.game_pick = id);
            if !picked_now {
                items.push(line);
                continue;
            }
            // The one picked stands in a well, with what can be done with it.
            let mut well = col()
                .key("game-picked")
                .my(S1)
                .pb(S1)
                .radius(RADIUS)
                .fill(th.surface_rail)
                .child(line)
                .child(hint(t(&format!("games.about.{}", game.id))));
            if game.max > game.min {
                let n = self.seats_for(game);
                let step =
                    |key: &'static str, sign: &'static str, help: String, to: u32, may: bool| {
                        let b = el()
                            .key(key)
                            .reachable()
                            .center()
                            .size(H_ICON, H_ICON)
                            .radius(RADIUS_S)
                            .hover_fill(th.fill)
                            .cursor(Cursor::Pointer)
                            .child(parts::words(sign, th.text_2))
                            .label(help.clone())
                            .help(help);
                        if may {
                            b.on_press(move |s: &mut Client| {
                                s.game_seats.insert(id, to);
                            })
                        } else {
                            b.disabled(true).opacity(0.4)
                        }
                    };
                well =
                    well.child(
                        row()
                            .center_y()
                            .gap(S1)
                            .px(S2)
                            .pb(S1)
                            .child(
                                parts::small(t("games.players"), th.text_3)
                                    .font(TEXT_S.lh(LINE_S))
                                    .grow(1.0),
                            )
                            .child(step(
                                "game-seats-fewer",
                                "\u{2212}",
                                t("games.fewer"),
                                game.seats(n.saturating_sub(1)),
                                n > game.min,
                            ))
                            .child(
                                row().key("game-seats").min_w(16.0).justify_center().child(
                                    parts::words(n.to_string(), th.text).font(TEXT_M.lh(LINE)),
                                ),
                            )
                            .child(step(
                                "game-seats-more",
                                "+",
                                t("games.more"),
                                game.seats(n + 1),
                                n < game.max,
                            )),
                    );
            }
            if tables && channel_here {
                well = well.child(item("game-invite".into(), t("games.invite")).on_press_tx(
                    |s: &mut Client, tx| {
                        s.menu = None;
                        s.invite_game(tx);
                    },
                ));
            }
            well = well.child(item("game-here".into(), t("games.playHere")).on_press_tx(
                |s: &mut Client, tx| {
                    s.menu = None;
                    s.toggle_game(tx);
                },
            ));
            items.push(well);
        }
        items
    }

    /// The game being played, drawn from its newest picture, where a watched
    /// screen stands (`stage_view`): above the messages, as wide as the
    /// channel and as tall as the stage, the table as large as fits in it.
    /// The channel goes on below, and the members stay beside it.
    pub(super) fn game_panel(&self, cx: &mut Cx<Client>) -> Option<El> {
        let play = self.play.as_ref()?;
        let th = &self.th;
        let picture = play.picture.clone();
        let (view_w, view_h) = picture.as_ref().map_or((1200, 720), |p| p.view);
        let aspect = view_h.max(1) as f32 / view_w.max(1) as f32;
        // As wide as the tile lets it be, and no taller than the web
        // client makes it (`GamePanel.svelte`): 72 % of the window's
        // height, less 96 for what stands around it. The window's height
        // is the root's, known from its first layout on.
        let window_h = cx.layout_size("schatter").map_or(860.0, |size| size[1]);
        let by_height = ((window_h * 0.72 - 96.0) / aspect).max(0.0);
        let id = play.game();
        let game = t(&format!("games.name.{id}"));
        let keys = t(&format!("games.keys.{id}"));
        let name = |server: Option<&str>, user: &str| {
            server
                .and_then(|k| self.server(k))
                .and_then(|s| s.state.as_ref())
                .map_or_else(String::new, |st| cut(&st.name_of(user), 32))
        };
        let (title, status) = match &play.kind {
            play::Kind::HotSeat { players, .. } => (
                tp(
                    "games.hotSeat",
                    &[("game", &game), ("n", &players.to_string())],
                ),
                match (&play.status, &picture) {
                    (Some(status), _) => status.clone(),
                    (None, Some(p)) if p.your_turn => tp(
                        &format!("games.seatTurn.{id}"),
                        &[
                            ("n", &p.seat.map_or(0, |s| s + 1).to_string()),
                            ("keys", &keys),
                        ],
                    ),
                    (None, Some(_)) => t(&format!("games.moving.{id}")),
                    (None, None) => t("games.starting"),
                },
            ),
            play::Kind::Table {
                server,
                seat,
                seats,
                ..
            } => {
                let others: Vec<String> = seats
                    .iter()
                    .enumerate()
                    .filter(|(at, _)| Some(*at as u32) != *seat)
                    .map(|(_, user)| name(Some(server), user))
                    .collect();
                let names = others.join(", ");
                let title = match seat {
                    Some(_) => tp("games.with", &[("game", &game), ("names", &names)]),
                    None => tp("games.watching", &[("game", &game), ("names", &names)]),
                };
                let status = match (&play.status, &picture) {
                    (Some(status), _) => status.clone(),
                    (None, Some(p)) if p.your_turn => {
                        tp(&format!("games.yourTurn.{id}"), &[("keys", &keys)])
                    }
                    (None, Some(_)) => t("games.waiting"),
                    (None, None) => t("games.starting"),
                };
                (title, status)
            }
        };
        let over = play.over;
        let sound = if self.game_sound {
            t("games.soundOn")
        } else {
            t("games.soundOff")
        };
        // The picture is laid out for the size the table was given: known
        // from its first layout on.
        let drawn = picture
            .zip(cx.layout_size("game-table"))
            .map(|(picture, size)| play::paint(&picture, size));
        let table = el()
            .key("game-table")
            .w_full()
            .max_w(by_height)
            .min_w(160.0)
            .aspect_ratio(1.0 / aspect)
            .cursor(Cursor::Crosshair)
            // What the pointer does goes to the game's thread and changes
            // nothing here: the view need not be built again for it.
            .on_pointer_move_local(|s: &mut Client, p, tx| {
                // While it is pressed, the drag says where it is.
                if let (Some(play), false) = (&s.play, p.pressing) {
                    play.input(schatter_game::input::MOVE, p.x, p.y, [p.w, p.h]);
                }
                tx.live_only();
            })
            .on_drag(|s: &mut Client, drag, tx| {
                let kind = match drag.phase {
                    Phase::Down => {
                        tx.focus("game-panel", false);
                        schatter_game::input::DOWN
                    }
                    Phase::Move => schatter_game::input::MOVE,
                    Phase::Up => schatter_game::input::UP,
                };
                if let Some(play) = &s.play {
                    play.input(kind, drag.x, drag.y, [drag.w, drag.h]);
                }
                if drag.phase != Phase::Down {
                    tx.live_only();
                }
            })
            .on_wheel(|s: &mut Client, e, tx| {
                if let Some(play) = &s.play {
                    play.wheel(e.dy, e.precise);
                }
                tx.live_only();
                true
            })
            .children(drawn);
        Some(
            col()
                .key("game-panel")
                .focusable(true)
                // The window gives the keys to the line to write in when
                // nobody holds them: it is told that the game does.
                .on_focus_change(|s: &mut Client, focused, _tx| {
                    s.game_keys = focused;
                    // Keys let go of elsewhere are never heard of here:
                    // they are let go of when the focus leaves.
                    if !focused {
                        for code in std::mem::take(&mut s.game_held) {
                            if let Some(play) = &s.play {
                                play.key_up(code);
                            }
                        }
                    }
                })
                .on_key(|s: &mut Client, event: &KeyEvent, tx| {
                    let m = &event.mods;
                    if m.ctrl || m.alt || m.cmd || m.logo {
                        return false;
                    }
                    match (play::key_code(&event.key), &s.play) {
                        (Some(code), Some(play)) => {
                            play.key(code);
                            if !s.game_held.contains(&code) && s.game_held.len() < 16 {
                                s.game_held.push(code);
                            }
                            tx.live_only();
                            true
                        }
                        _ => false,
                    }
                })
                // A game that goes by how long a key is held (walking) is
                // told when it is let go of.
                .on_key_up(|s: &mut Client, event: &KeyEvent, tx| {
                    let Some(code) = play::key_code(&event.key) else {
                        return false;
                    };
                    let Some(at) = s.game_held.iter().position(|c| *c == code) else {
                        return false;
                    };
                    s.game_held.swap_remove(at);
                    if let Some(play) = &s.play {
                        play.key_up(code);
                    }
                    tx.live_only();
                    true
                })
                // A tile on the stage: its margins, a tile's corner and ground.
                .mx(S5)
                .mb(S2)
                .radius(RADIUS)
                .fill(th.surface_rail)
                .padding(S3)
                .gap(S2)
                .child(
                    row()
                        .center_y()
                        .gap(S2)
                        .child(
                            parts::words(title, th.text_2)
                                .font(TEXT_M.lh(LINE))
                                .wrap()
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0),
                        )
                        // Quiet either way: a toggle, its icon and words
                        // saying how it stands, pressed while the sound is
                        // on, and what a press does said to the pointer.
                        .child(
                            parts::btn_icon(
                                "game-sound",
                                if self.game_sound {
                                    "speaker"
                                } else {
                                    "speaker-off"
                                },
                                sound,
                                Kind::Quiet,
                                th,
                            )
                            .checked(self.game_sound)
                            .help(if self.game_sound {
                                t("games.soundTurnOff")
                            } else {
                                t("games.soundTurnOn")
                            })
                            .on_press(|s: &mut Client| s.toggle_game_sound()),
                        )
                        .child(
                            parts::btn("close-game", t("common.close"), Kind::Plain, th)
                                .on_press_tx(|s: &mut Client, tx| s.close_game(tx)),
                        ),
                )
                .child(row().w_full().justify_center().child(table))
                .child(
                    parts::words(status, if over { th.accent } else { th.text })
                        .font(TEXT_S.lh(LINE_S))
                        .wrap()
                        .w_full(),
                ),
        )
    }
}

/// Under a message that carries an invitation: a button to join, or why
/// there is none.
pub(super) fn invitation(id: &str, game: &RowGame, th: &Theme) -> El {
    match &game.note {
        Some(note) => el()
            .pt(S1)
            .child(parts::small(note.clone(), th.text_3).font(TEXT_S.lh(LINE_S))),
        None => {
            let game = game.clone();
            row().pt(S1).child(
                parts::btn(
                    format!("join-{id}"),
                    t("native.game.join"),
                    Kind::Primary,
                    th,
                )
                .on_press(move |s: &mut Client| s.join_game(game.clone())),
            )
        }
    }
}
