//! A game in the window: the Games button in the channel's header that
//! starts one, the tile above the messages that draws it (where a watched
//! screen stands), and the invitation under a message. The
//! game itself runs on a thread of its own (`play.rs`, `crates/game`):
//! two players at this window, or a table on a server that someone invited
//! to with a message. The window only takes its newest picture when it
//! draws, and never waits for it.

use std::time::Duration;

use rune::{Cursor, Cx, El, KeyEvent, Phase, Tx, col, el, row};
use schatter_core::wire::{Action, Message};

use super::i18n::{t, tp};
use super::parts::{self, Kind};
use super::theme::*;
use super::{Acting, Client, Menu, MenuKind, cut};
use crate::net::{Cmd, GAMES_OFF, Key, Started};
use crate::play::{self, Invitation, Play};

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
        let invitation = m.meta.as_deref().and_then(Invitation::read)?;
        let s = self.server(server)?;
        let note = if !s.has("table") {
            Some(t("native.game.noteOff"))
        } else if !invitation.playable() {
            Some(t("native.game.noteMissing"))
        } else if m.author == self.me {
            Some(t("native.game.noteMine"))
        } else if self.play.as_ref().is_some_and(|p| {
            !p.over && p.server() == Some(server) && p.table() == Some(invitation.table.as_str())
        }) {
            Some(t("native.game.noteHere"))
        } else {
            None
        };
        Some(RowGame {
            server: server.to_owned(),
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
            self.trace(|| format!("game ended {GAMES_OFF}"));
            if let Some(play) = &mut self.play {
                play.end(GAMES_OFF);
            }
        }
        // Invitations say whether they can be taken up.
        self.rebuild();
    }

    /// Starts a game of pool for two at this window, or ends the one there
    /// is.
    pub(super) fn toggle_pool(&mut self, tx: &mut Tx) {
        if self.play.is_some() {
            self.close_game(tx);
            return;
        }
        match Play::hot_seat() {
            Ok(play) => {
                self.trace(|| "game started pool hot-seat".into());
                self.open_game(play, tx);
            }
            Err(why) => self.say_notice(why),
        }
    }

    /// Ends the game on screen; one at a table is left.
    pub(super) fn close_game(&mut self, _tx: &mut Tx) {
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
                "game started pool table seat={}",
                started.seat.map_or(-1, i64::from)
            )
        });
        let kind = play::Kind::Table {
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

    /// Invites the channel on screen to a game of pool at a table, or
    /// closes the game there is.
    pub(super) fn invite_pool(&mut self, tx: &mut Tx) {
        if self.play.is_some() {
            self.close_game(tx);
            return;
        }
        let Some(s) = self.active_server() else {
            return;
        };
        let (Some(channel), server) = (s.selected.clone(), s.key.clone()) else {
            return;
        };
        if !s.has("table") {
            self.say_notice(t("native.game.off"));
            return;
        }
        self.send(Cmd::Invite { server, channel });
    }

    /// Joins the game of `table` on `server`, from an invitation.
    pub(super) fn join_game(&mut self, server: Key, table: String, channel: String) {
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
        });
    }

    /// Joins the newest game in the channel on screen that can be joined.
    pub(super) fn join_newest_game(&mut self) {
        let newest = self.rows.iter().rev().find_map(|row| match row {
            super::chat::Row::Msg(m) => m.game.clone().filter(|g| g.note.is_none()),
            _ => None,
        });
        match newest {
            Some(g) => self.join_game(g.server, g.table, g.channel),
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
        let lit = open || self.play.is_some();
        let k = key.to_owned();
        let width = 280.0;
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
            .help(t("games.menu"))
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
    /// the game there is (its sounds, closing it), or starting one (inviting
    /// the channel, joining the newest invitation, two at this window), and
    /// where tables are off, why, and for whoever may, switching them on.
    pub(super) fn games_menu(&self, key: &str, _cx: &mut Cx<Client>) -> Vec<El> {
        let th = &self.th;
        let item =
            |id: &'static str, label: String| parts::menu_item(id, None, label, false, th).px(S2);
        let mut items = vec![
            el().px(S2)
                .pt(S2)
                .pb(S1)
                .child(parts::small(t("games.pool"), th.text_3).font(TEXT_S.lh(LINE_S))),
        ];
        if self.play.is_some() {
            items.push(
                item(
                    "game-sound-menu",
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
            );
            items.push(
                item("game-close", t("games.close")).on_press_tx(|s: &mut Client, tx| {
                    s.menu = None;
                    s.toggle_pool(tx);
                }),
            );
            return items;
        }
        let Some(s) = self.server(key) else {
            return items;
        };
        let tables = s.has("table");
        let may_switch = s.can_manage() && s.has("table_switch");
        let channel_here = s.state.is_some() && s.selected.is_some();
        let newest = self.rows.iter().rev().find_map(|row| match row {
            super::chat::Row::Msg(m) => m.game.clone().filter(|g| g.note.is_none()),
            _ => None,
        });
        if tables {
            if channel_here {
                items.push(item("game-invite", t("games.invite")).on_press_tx(
                    |s: &mut Client, tx| {
                        s.menu = None;
                        s.invite_pool(tx);
                    },
                ));
            }
            if let Some(g) = newest {
                items.push(item("game-join-newest", t("games.joinNewest")).on_press(
                    move |s: &mut Client| {
                        s.menu = None;
                        s.join_game(g.server.clone(), g.table.clone(), g.channel.clone());
                    },
                ));
            }
        } else {
            // Said, not hidden: someone invited elsewhere should learn why
            // there is no way to play here.
            items.push(
                el().px(S2).pt(S1).pb(S2).child(
                    parts::small(t("games.off"), th.text_3)
                        .font(TEXT_S.lh(LINE_S))
                        .wrap()
                        .w_full(),
                ),
            );
            if may_switch {
                let k = key.to_owned();
                items.push(item("tables-on", t("games.switchOn")).on_press(
                    move |s: &mut Client| {
                        s.menu = None;
                        s.act(&k, Action::Tables { on: true }, Acting::Other);
                    },
                ));
            }
        }
        items.push(
            item("game-here", t("games.playHere")).on_press_tx(|s: &mut Client, tx| {
                s.menu = None;
                s.toggle_pool(tx);
            }),
        );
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
        let aim = t("native.game.aim");
        let name = |server: Option<&str>, user: &str| {
            server
                .and_then(|k| self.server(k))
                .and_then(|s| s.state.as_ref())
                .map_or_else(String::new, |st| cut(&st.name_of(user), 32))
        };
        let (title, status) = match &play.kind {
            play::Kind::HotSeat => (
                t("native.game.hotSeat"),
                match (&play.status, &picture) {
                    (Some(status), _) => status.clone(),
                    (None, Some(p)) if p.your_turn => tp(
                        "native.game.seatTurn",
                        &[
                            ("n", &p.seat.map_or(0, |s| s + 1).to_string()),
                            ("aim", &aim),
                        ],
                    ),
                    (None, Some(_)) => t("native.game.rolling"),
                    (None, None) => t("native.game.starting"),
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
                    Some(_) => tp("native.game.with", &[("names", &names)]),
                    None => tp("native.game.watching", &[("names", &names)]),
                };
                let status = match (&play.status, &picture) {
                    (Some(status), _) => status.clone(),
                    (None, Some(p)) if p.your_turn => tp("native.game.yourShot", &[("aim", &aim)]),
                    (None, Some(_)) => t("native.game.waiting"),
                    (None, None) => t("native.game.starting"),
                };
                (title, status)
            }
        };
        let over = play.over;
        let sound = if self.game_sound {
            t("native.game.soundOn")
        } else {
            t("native.game.soundOff")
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
                .on_focus_change(|s: &mut Client, focused, _tx| s.game_keys = focused)
                .on_key(|s: &mut Client, event: &KeyEvent, tx| {
                    let m = &event.mods;
                    if m.ctrl || m.alt || m.cmd || m.logo {
                        return false;
                    }
                    match (play::key_code(&event.key), &s.play) {
                        (Some(code), Some(play)) => {
                            play.key(code);
                            tx.live_only();
                            true
                        }
                        _ => false,
                    }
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
                        .child(
                            parts::btn(
                                "game-sound",
                                sound,
                                if self.game_sound {
                                    Kind::Quiet
                                } else {
                                    Kind::Plain
                                },
                                th,
                            )
                            .on_press(|s: &mut Client| s.toggle_game_sound()),
                        )
                        .child(
                            parts::btn("close-game", t("common.close"), Kind::Plain, th)
                                .on_press_tx(|s: &mut Client, tx| s.toggle_pool(tx)),
                        ),
                )
                .child(row().w_full().justify_center().child(table))
                .child(
                    parts::words(status, if over { th.accent } else { th.text })
                        .font(TEXT_M.lh(LINE))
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
                .on_press(move |s: &mut Client| {
                    s.join_game(
                        game.server.clone(),
                        game.table.clone(),
                        game.channel.clone(),
                    );
                }),
            )
        }
    }
}
