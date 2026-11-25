//! A game in the window: the Games button in the channel's header that
//! starts one, the tile above the messages that draws it (where a watched
//! screen stands), and the invitation under a message. The
//! game itself runs on a thread of its own (`play.rs`, `crates/game`):
//! two players at this window, or a table on a server that someone invited
//! to with a message. The window only takes its newest picture when it
//! draws, and never waits for it.

use std::time::Duration;

use gpui::{
    AnyElement, ClickEvent, Context, Focusable, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ScrollWheelEvent, SharedString, WeakEntity, Window, canvas, div,
    prelude::*, px,
};
use schatter_core::wire::{Action, Message};

use super::i18n::{t, tp};
use super::parts::{self, Kind};
use super::theme::*;
use super::{Acting, Client, InvitePool, Menu, MenuKind, ToggleGameSound, TogglePool, cut};
use crate::net::{Cmd, GAMES_OFF, Key, Started};
use crate::play::{self, Invitation, Play};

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
    pub(super) fn toggle_pool(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.play.is_some() {
            self.close_game(window, cx);
            return;
        }
        match Play::hot_seat() {
            Ok(play) => {
                self.trace(|| "game started pool hot-seat".into());
                self.open_game(play, cx);
                window.focus(&self.play_focus);
            }
            Err(why) => self.say_notice(why),
        }
    }

    /// Ends the game on screen; one at a table is left.
    pub(super) fn close_game(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(play) = self.play.take() {
            if play.table().is_some() {
                self.send(Cmd::LeaveTable);
            }
            self.trace(|| "game closed".into());
            self.play_turn = None;
            let composer = self.composer.read(cx).focus_handle(cx);
            window.focus(&composer);
            self.rebuild();
        }
    }

    /// Shows `play` in the panel, in place of a game there was.
    fn open_game(&mut self, play: Play, cx: &mut Context<Self>) {
        if let Some(old) = self.play.replace(play)
            && old
                .table()
                .is_some_and(|t| Some(t) != self.play.as_ref().and_then(|p| p.table()))
        {
            self.send(Cmd::LeaveTable);
        }
        self.play_turn = None;
        self.play_count += 1;
        self.focus_game = true;
        let count = self.play_count;
        // The game draws on its own thread: look at it as often as the
        // screen is drawn, while it is there.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let go_on = this
                    .update(cx, |this, cx| this.look_at_game(count, cx))
                    .unwrap_or(false);
                if !go_on {
                    return;
                }
            }
        })
        .detach();
        self.rebuild();
    }

    /// A game at a table started, on the connection's thread.
    pub(super) fn game_started(&mut self, started: Started, cx: &mut Context<Self>) {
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
        self.open_game(Play::new(kind, started.handle), cx);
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
    pub(super) fn invite_pool(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.play.is_some() {
            self.close_game(window, cx);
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

    /// Takes the game's newest picture and events; false once the game is
    /// gone or replaced.
    fn look_at_game(&mut self, count: u64, cx: &mut Context<Self>) -> bool {
        if count != self.play_count {
            return false;
        }
        let Some(play) = &mut self.play else {
            return false;
        };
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
        if looked.changed {
            cx.notify();
        }
        true
    }

    /// The Games button in the channel's header: every game, and all
    /// that can be done about one, is behind it (the keys are a shortcut,
    /// not the only way). In the accent while its menu is open or a game is.
    pub(super) fn games_button(&mut self, key: &str, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let open = matches!(
            &self.menu,
            Some(Menu { at: None, kind: MenuKind::Games(k) }) if k == key
        );
        let lit = open || self.play.is_some();
        let k = key.to_owned();
        let width = px(280.);
        let menu = self.menu_here(
            |m| matches!(m, MenuKind::Games(_)),
            H_ICON + S1,
            H_ICON - width,
            width,
            S1,
            cx,
        );
        div()
            .relative()
            .flex_none()
            .child(
                parts::icon_btn_c(
                    "games-menu",
                    "gamepad",
                    if lit { th.accent } else { th.text_3 },
                    cx,
                )
                .tooltip(parts::tip(t("games.menu")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.menu = (!open).then(|| Menu {
                        at: None,
                        kind: MenuKind::Games(k.clone()),
                    });
                    cx.notify();
                })),
            )
            .children(menu)
            .into_any_element()
    }

    /// What the Games button offers on `key`, as the web client's does:
    /// the game there is (its sounds, closing it), or starting one (inviting
    /// the channel, joining the newest invitation, two at this window), and
    /// where tables are off, why, and for whoever may, switching them on.
    pub(super) fn games_menu(&mut self, key: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = theme(cx).clone();
        let item = |id: &'static str, label: String, cx: &mut Context<Self>| {
            parts::menu_item(id, None, label, false, cx).px(S2)
        };
        let mut items = vec![
            div()
                .px(S2)
                .pt(S2)
                .pb(S1)
                .text_size(FS_S)
                .text_color(th.text_3)
                .child(t("games.pool"))
                .into_any_element(),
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
                    cx,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.menu = None;
                    window.dispatch_action(Box::new(ToggleGameSound), cx);
                }))
                .into_any_element(),
            );
            items.push(
                item("game-close", t("games.close"), cx)
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.menu = None;
                        window.dispatch_action(Box::new(TogglePool), cx);
                    }))
                    .into_any_element(),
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
                items.push(
                    item("game-invite", t("games.invite"), cx)
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.menu = None;
                            window.dispatch_action(Box::new(InvitePool), cx);
                        }))
                        .into_any_element(),
                );
            }
            if let Some(g) = newest {
                items.push(
                    item("game-join-newest", t("games.joinNewest"), cx)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.menu = None;
                            this.join_game(g.server.clone(), g.table.clone(), g.channel.clone());
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
        } else {
            // Said, not hidden: someone invited elsewhere should learn why
            // there is no way to play here.
            items.push(
                div()
                    .px(S2)
                    .pt(S1)
                    .pb(S2)
                    .text_size(FS_S)
                    .text_color(th.text_3)
                    .child(t("games.off"))
                    .into_any_element(),
            );
            if may_switch {
                let k = key.to_owned();
                items.push(
                    item("tables-on", t("games.switchOn"), cx)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.menu = None;
                            this.act(&k, Action::Tables { on: true }, Acting::Other);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
        }
        items.push(
            item("game-here", t("games.playHere"), cx)
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.menu = None;
                    window.dispatch_action(Box::new(TogglePool), cx);
                }))
                .into_any_element(),
        );
        items
    }

    /// The game being played, drawn from its newest picture, where a watched
    /// screen stands (`stage_view`): above the messages, as wide as the
    /// channel and as tall as the stage, the table as large as fits in it.
    /// The channel goes on below, and the members stay beside it.
    pub(super) fn game_panel(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let play = self.play.as_ref()?;
        let th = theme(cx).clone();
        let picture = play.picture.clone();
        let area = play.area.clone();
        let (view_w, view_h) = picture.as_ref().map_or((1200, 720), |p| p.view);
        let aspect = view_h.max(1) as f32 / view_w.max(1) as f32;
        let viewport = window.viewport_size();
        let mut others = f32::from(RAIL) + f32::from(SIDEBAR);
        if self.prefs.members_open {
            others += f32::from(MEMBERS);
        }
        // The stage's height, less its padding, the header, the line of
        // status and the gaps between them.
        let by_width =
            f32::from(viewport.width) - others - 2.0 * f32::from(S5) - 2.0 * f32::from(S3);
        let by_height = (f32::from(STAGE) - 2.0 * f32::from(S3) - 40.0 - 22.0 - 16.0) / aspect;
        let width = by_width.min(by_height).max(160.0);
        let height = width * aspect;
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
        let pointer = |kind: i32| {
            move |this: &mut Self, x: f32, y: f32| {
                if let Some(play) = &this.play {
                    play.input(kind, x, y, 0);
                }
            }
        };
        let (moved, pressed, released) = (
            pointer(schatter_game::input::MOVE),
            pointer(schatter_game::input::DOWN),
            pointer(schatter_game::input::UP),
        );
        let sound = if self.game_sound {
            t("native.game.soundOn")
        } else {
            t("native.game.soundOff")
        };
        Some(
            div()
                .id("game")
                .track_focus(&self.play_focus)
                .key_context("Game")
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    let m = &event.keystroke.modifiers;
                    if m.control || m.alt || m.platform {
                        return;
                    }
                    if let (Some(code), Some(play)) =
                        (play::key_code(&event.keystroke.key), &this.play)
                    {
                        play.key(code);
                        cx.stop_propagation();
                    }
                }))
                // A tile on the stage: its margins, a tile's corner and ground.
                .flex_none()
                .mx(S5)
                .mb(S2)
                .rounded(RADIUS)
                .bg(th.surface_rail)
                .p(S3)
                .flex()
                .flex_col()
                .gap(S2)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(S2)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(th.text_2)
                                .child(SharedString::from(title)),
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
                                cx,
                            )
                            .on_click(cx.listener(
                                |_, _: &ClickEvent, window, cx| {
                                    window.dispatch_action(Box::new(ToggleGameSound), cx)
                                },
                            )),
                        )
                        .child(
                            parts::btn("close-game", t("common.close"), Kind::Plain, cx).on_click(
                                cx.listener(|_, _: &ClickEvent, window, cx| {
                                    window.dispatch_action(Box::new(TogglePool), cx)
                                }),
                            ),
                        ),
                )
                .child(
                    div().flex().justify_center().child(
                        div()
                            .id("game-table")
                            .w(px(width))
                            .h(px(height))
                            .flex_none()
                            .cursor_crosshair()
                            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, _| {
                                moved(this, e.position.x.into(), e.position.y.into());
                            }))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                                    window.focus(&this.play_focus);
                                    pressed(this, e.position.x.into(), e.position.y.into());
                                    cx.stop_propagation();
                                }),
                            )
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(move |this, e: &MouseUpEvent, _, _| {
                                    released(this, e.position.x.into(), e.position.y.into());
                                }),
                            )
                            .on_scroll_wheel(cx.listener(|this, e: &ScrollWheelEvent, _, _| {
                                if let Some(play) = &this.play {
                                    play.wheel(e.delta);
                                }
                            }))
                            .child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, (), window, cx| {
                                        if let Some(picture) = &picture {
                                            play::paint(picture, bounds, &area, window, cx);
                                        }
                                    },
                                )
                                .size_full(),
                            ),
                    ),
                )
                .child(
                    div()
                        .text_color(if over { th.accent } else { th.text })
                        .child(SharedString::from(status)),
                )
                .into_any_element(),
        )
    }
}

/// Under a message that carries an invitation: a button to join, or why
/// there is none.
pub(super) fn invitation(
    id: &str,
    game: &RowGame,
    this: WeakEntity<Client>,
    cx: &mut gpui::App,
) -> AnyElement {
    let th = theme(cx).clone();
    match &game.note {
        Some(note) => div()
            .pt(S1)
            .text_size(FS_S)
            .text_color(th.text_3)
            .child(SharedString::from(note.clone()))
            .into_any_element(),
        None => {
            let game = game.clone();
            div()
                .pt(S1)
                .flex()
                .child(
                    parts::btn(
                        SharedString::from(format!("join-{id}")),
                        t("native.game.join"),
                        Kind::Primary,
                        cx,
                    )
                    .on_click(move |_, _, cx| {
                        let game = game.clone();
                        let _ = this.update(cx, |this, cx| {
                            this.join_game(game.server, game.table, game.channel);
                            cx.notify();
                        });
                    }),
                )
                .into_any_element()
        }
    }
}
