//! A game in the window: the Games button in the channel's header that
//! starts one, the tile above the messages that draws it (where a watched
//! screen stands), and the invitation under a message. The
//! game itself runs on a thread of its own (`play.rs`, `crates/game`):
//! its players at this window, or a table on a server that someone invited
//! to with a message. Which games there are is `play::GAMES`: the menu has
//! a row for each, and under them, as "Your apps", one for each module of
//! the apps folder (`apps.rs`), as it was read last on the blocking pool.
//! The window only takes its newest picture when it draws, and never
//! waits for it, nor for the disk.

use std::sync::Arc;
use std::time::Duration;

use rune::{Cursor, Cx, El, KeyEvent, Phase, Tx, col, el, row};
use schatter_core::wire::{Action, Message};

use super::i18n::{language, t, tn, tp};
use super::parts::{self, Kind, Named};
use super::theme::*;
use super::{Acting, Client, Menu, MenuKind, cut};
use crate::net::{Cmd, GAMES_OFF, Key, Started};
use crate::play::{self, App, Invitation, Play};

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
    /// The game or app it is for, where this program has it (with that
    /// hash, under that name, for that many), and how many play.
    pub game: Option<App>,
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
        let game = invitation.playable(&self.apps).cloned();
        let note = if !s.has("table") {
            Some(t("native.game.noteOff"))
        } else if game.is_none() {
            // The name it claims, and enough of the hash for two people
            // to tell whether they hold the same file.
            Some(tp(
                "native.game.noteMissing",
                &[
                    ("name", &invitation.name),
                    ("hash", invitation.short_hash()),
                ],
            ))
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
            game,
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
            self.trace(|| format!("game ended {GAMES_OFF}"));
            if let Some(play) = &mut self.play {
                play.end(GAMES_OFF);
            }
        }
        // Invitations say whether they can be taken up.
        self.rebuild();
    }

    /// The game picked in the Games menu: a built-in one, or an app of the
    /// folder as it was listed last.
    pub(super) fn picked_game(&self) -> &App {
        let pick = &self.game_pick;
        self.apps
            .iter()
            .find(|a| a.id() == *pick)
            .unwrap_or(&self.apps[0])
    }

    /// How many play `game` when it is started from here: what was set,
    /// held to what the game takes.
    pub(super) fn seats_for(&self, game: &App) -> u32 {
        game.seats(self.game_seats.get(&game.id()).copied().unwrap_or(game.min))
    }

    /// What the folder holds now: kept as the latest listing, whether the
    /// menu is still open or not. It opens nothing.
    pub(super) fn apps_listed(
        &mut self,
        listing: crate::apps::Listing,
        dir: Result<std::path::PathBuf, String>,
    ) {
        self.apps = play::apps(&listing);
        self.apps_left_out = listing.left_out;
        self.trace(|| {
            let shown = self.apps.iter().filter(|a| a.file().is_some()).count();
            format!("apps in the menu {shown}")
        });
        match dir {
            Ok(dir) => self.apps_dir = Some(dir),
            Err(why) => self.trace(|| format!("apps folder {}", cut(&why, 256))),
        }
        // Invitations say whether they can be taken up.
        self.rebuild();
    }

    /// Starts the game picked for its players at this window (an app for
    /// one, alone), or ends the one there is. A built-in game starts at
    /// once; an app's module is read first, on the blocking pool.
    pub(super) fn toggle_game(&mut self, tx: &mut Tx) {
        if self.play.is_some() {
            self.close_game(tx);
            return;
        }
        let game = self.picked_game().clone();
        self.open_here(game, tx);
    }

    /// Opens `game` at this window, for as many as were set.
    fn open_here(&mut self, game: App, tx: &mut Tx) {
        let players = self.seats_for(&game);
        let Some(wasm) = game.compiled_in() else {
            self.trace(|| format!("app opening {}", game.id()));
            self.app_opening = Some(game.id());
            self.send(Cmd::OpenApp { app: game, players });
            return;
        };
        self.start_here(&game, Arc::from(wasm), players, tx);
    }

    fn start_here(&mut self, game: &App, wasm: Arc<[u8]>, players: u32, tx: &mut Tx) {
        match Play::here(game, wasm, players) {
            Ok(play) => {
                let how = match &play.kind {
                    play::Kind::HotSeat { players: 1, .. } => "alone",
                    _ => "hot-seat",
                };
                self.trace(|| format!("game started {} {how}", game.id()));
                self.open_game(play, tx);
            }
            Err(why) => self.say_notice(why),
        }
    }

    /// An app's module was read: it opens, if it is still the one asked
    /// for and nothing else was opened or closed meanwhile.
    pub(super) fn app_opened(&mut self, app: App, wasm: Arc<[u8]>, players: u32, tx: &mut Tx) {
        if self.app_opening.as_deref() != Some(app.id().as_str()) {
            self.trace(|| format!("app opened late {}", app.id()));
            return;
        }
        self.app_opening = None;
        if self.play.is_some() {
            return;
        }
        self.start_here(&app, wasm, players, tx);
    }

    /// Ends the game on screen; one at a table is left.
    pub(super) fn close_game(&mut self, _tx: &mut Tx) {
        self.app_opening = None;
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
        self.app_opening = None;
        if let Some(old) = self.play.replace(play)
            && old
                .table()
                .is_some_and(|t| Some(t) != self.play.as_ref().and_then(|p| p.table()))
        {
            self.send(Cmd::LeaveTable);
        }
        self.play_turn = None;
        self.play_text.clear();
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
                started.game.id(),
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
        let game = self.picked_game().clone();
        let seats = self.seats_for(&game);
        self.send(Cmd::Invite {
            server,
            channel,
            game,
            seats,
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
        let Some(game) = game else {
            return;
        };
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
        // What an app alone shows in words, once each time it changes: how
        // a test sees it. (A game's moving table would say it every frame.)
        let alone = matches!(play.kind, play::Kind::HotSeat { players: 1, .. });
        if self.trace && alone && looked.changed {
            let said = play
                .picture
                .as_ref()
                .map(|p| play::words(p))
                .unwrap_or_default();
            if said != self.play_text {
                lines.push(format!("game text {}", cut(&said, 1024)));
                self.play_text = said;
            }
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
                // The folder is read as the menu opens, off this thread;
                // the menu shows the last listing until the new one comes.
                if !open {
                    s.send(Cmd::ListApps);
                }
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
        if let Some(play) = &self.play {
            return vec![
                head(app_name(play.game())),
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
        let tables = s.has("table");
        let may_switch = s.can_manage() && s.has("table_switch");
        let channel_here = s.state.is_some() && s.selected.is_some();
        let newest = self.rows.iter().rev().find_map(|row| match row {
            super::chat::Row::Msg(m) => m.game.clone().filter(|g| g.note.is_none()),
            _ => None,
        });
        if !tables {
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
            let name = g.game.as_ref().map(app_name).unwrap_or_default();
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
        let picked = self.picked_game().id();
        let (shipped, folder): (Vec<&App>, Vec<&App>) =
            self.apps.iter().partition(|a| a.shipped().is_some());
        for game in shipped {
            items.extend(self.game_rows(game, game.id() == picked, tables && channel_here));
        }
        // The folder's files, under a heading of their own: each by the
        // name its module claims and its file's name, as plain text, never
        // among the games that came with the program.
        items.push(head(t("native.apps.heading")));
        for game in &folder {
            items.extend(self.game_rows(game, game.id() == picked, tables && channel_here));
        }
        if self.apps_left_out > 0 {
            items.push(hint(tn(
                "native.apps.leftOut",
                self.apps_left_out as i64,
                &[],
            )));
        }
        if folder.is_empty() {
            let path = self
                .apps_dir
                .as_ref()
                .map_or_else(|| "apps".to_owned(), |d| d.display().to_string());
            items.push(hint(tp("native.apps.where", &[("path", &path)])));
        }
        items.push(
            item("apps-folder".into(), t("native.apps.folder")).on_press(|s: &mut Client| {
                s.menu = None;
                s.send(Cmd::ShowAppsFolder);
            }),
        );
        items
    }

    /// The row of `game` in the Games menu; for the one `picked`, what can
    /// be done with it under it: how many play, inviting the channel
    /// (where `invite`, and for two or more), and opening it here (alone
    /// for one, else its players at this window). An app for one only
    /// opens at its row.
    fn game_rows(&self, game: &App, picked: bool, invite: bool) -> Vec<El> {
        let th = &self.th;
        let item = |id: String, label: String| parts::menu_item(id, None, label, false, th).px(S2);
        let hint = |label: String| {
            el().px(S2).pt(S1).pb(S2).child(
                parts::small(label, th.text_3)
                    .font(TEXT_S.lh(LINE_S))
                    .wrap()
                    .w_full(),
            )
        };
        // A folder app's row ends in its file and the first digits of its
        // hash, which are there to be compared: it wraps rather than cut
        // them off.
        let row_item = |id: String, label: String| match game.file() {
            Some(_) => parts::menu_item_wrapped(id, label, th).px(S2),
            None => item(id, label),
        };
        let mut items = Vec::new();
        let id = game.id();
        // A key for the row that tells two files apart, and stays one key.
        let key = match game.shipped() {
            Some(g) => g.id.to_owned(),
            None => format!(
                "app-{}",
                self.apps.iter().position(|a| a.id() == id).unwrap_or(0)
            ),
        };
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
        let label = match game.file() {
            // The first digits of its hash, as an invitation to it is
            // shown to whoever lacks it.
            Some(file) => format!(
                "{}  ·  {}.wasm  ·  {seats}  ·  {}",
                game.name,
                file.file,
                file.short_hash()
            ),
            None => format!("{}  ·  {seats}", app_name(game)),
        };
        if game.file().is_some() && game.max == 1 {
            let game = game.clone();
            items.push(row_item(format!("game-pick-{key}"), label).on_press_tx(
                move |s: &mut Client, tx| {
                    s.menu = None;
                    s.game_pick = game.id();
                    s.open_here(game.clone(), tx);
                },
            ));
            return items;
        }
        if !picked {
            items.push(
                row_item(format!("game-pick-{key}"), label)
                    .on_press(move |s: &mut Client| s.game_pick = id.clone()),
            );
            return items;
        }
        // The one picked: in the accent, with what can be done with it.
        items.push(
            el().key(format!("game-pick-{key}")).px(S2).pt(S2).child(
                parts::words(label, th.accent)
                    .font(TEXT_M.lh(LINE))
                    .wrap()
                    .w_full(),
            ),
        );
        let about = match (game.shipped(), game.file()) {
            (Some(g), _) => t(&format!("games.about.{}", g.id)),
            (None, Some(file)) => file
                .about
                .as_ref()
                .map(|a| a.about.clone())
                .unwrap_or_default(),
            (None, None) => String::new(),
        };
        if !about.is_empty() {
            items.push(hint(about));
        }
        let n = self.seats_for(game);
        if game.max > game.min {
            let step = |key: &'static str, sign: &'static str, help: String, to: u32| {
                let id = id.clone();
                parts::small_btn(key, sign, Kind::Plain, th)
                    .label(help.clone())
                    .help(help)
                    .on_press(move |s: &mut Client| {
                        s.game_seats.insert(id.clone(), to);
                    })
            };
            items.push(
                row()
                    .center_y()
                    .gap(S2)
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
                    ))
                    .child(
                        el().key("game-seats")
                            .child(parts::words(n.to_string(), th.text).font(TEXT_M.lh(LINE))),
                    )
                    .child(step(
                        "game-seats-more",
                        "+",
                        t("games.more"),
                        game.seats(n + 1),
                    )),
            );
        }
        if invite && n >= 2 {
            items.push(item("game-invite".into(), t("games.invite")).on_press_tx(
                |s: &mut Client, tx| {
                    s.menu = None;
                    s.invite_game(tx);
                },
            ));
        }
        let here = if n == 1 {
            t("native.apps.open")
        } else {
            t("games.playHere")
        };
        items.push(
            item("game-here".into(), here).on_press_tx(|s: &mut Client, tx| {
                s.menu = None;
                s.toggle_game(tx);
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
        let app = play.game();
        let game = app_name(app);
        // Words of a built-in game's own; an app has none but these.
        let id = app.shipped().map(|g| g.id);
        let keys = id.map_or_else(String::new, |id| t(&format!("games.keys.{id}")));
        let name = |server: Option<&str>, user: &str| {
            server
                .and_then(|k| self.server(k))
                .and_then(|s| s.state.as_ref())
                .map_or_else(String::new, |st| cut(&st.name_of(user), 32))
        };
        let (title, status) = match &play.kind {
            play::Kind::HotSeat { players: 1, .. } => (
                game.clone(),
                match (&play.status, &picture) {
                    (Some(status), _) => status.clone(),
                    (None, Some(_)) => String::new(),
                    (None, None) => t("games.starting"),
                },
            ),
            play::Kind::HotSeat { players, .. } => (
                tp(
                    "games.hotSeat",
                    &[("game", &game), ("n", &players.to_string())],
                ),
                match (&play.status, &picture, id) {
                    (Some(status), _, _) => status.clone(),
                    (None, Some(p), Some(id)) if p.your_turn => tp(
                        &format!("games.seatTurn.{id}"),
                        &[
                            ("n", &p.seat.map_or(0, |s| s + 1).to_string()),
                            ("keys", &keys),
                        ],
                    ),
                    (None, Some(p), None) if p.your_turn => tp(
                        "native.apps.seatTurn",
                        &[("n", &p.seat.map_or(0, |s| s + 1).to_string())],
                    ),
                    (None, Some(_), Some(id)) => t(&format!("games.moving.{id}")),
                    (None, Some(_), None) => String::new(),
                    (None, None, _) => t("games.starting"),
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
                let status = match (&play.status, &picture, id) {
                    (Some(status), _, _) => status.clone(),
                    (None, Some(p), Some(id)) if p.your_turn => {
                        tp(&format!("games.yourTurn.{id}"), &[("keys", &keys)])
                    }
                    (None, Some(p), None) if p.your_turn => t("native.apps.yourTurn"),
                    (None, Some(_), _) => t("games.waiting"),
                    (None, None, _) => t("games.starting"),
                };
                (title, status)
            }
        };
        let over = play.over;
        // What runs, said where the module cannot draw: an app of the
        // folder by its file, so that it cannot pass for a game of the
        // program or one of its dialogs.
        let from = app.file().map(|file| {
            parts::small(
                tp(
                    "native.apps.from",
                    &[("file", &format!("{}.wasm", file.file))],
                ),
                th.text_3,
            )
            .font(TEXT_S.lh(LINE_S))
            .wrap()
            .w_full()
        });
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
                    let Some(play) = &s.play else {
                        return false;
                    };
                    // A key goes as the key (kind 4) a game knows, and
                    // what it typed as characters (kind 8) for an app that
                    // takes text: both for one press, a letter or Space.
                    // A built-in game gets what it got before apps came.
                    let (code, typed) = play::keys_for(play.game(), &event.key);
                    if code.is_none() && typed.is_empty() {
                        return false;
                    }
                    if let Some(code) = code {
                        play.key(code);
                        if !s.game_held.contains(&code) && s.game_held.len() < 16 {
                            s.game_held.push(code);
                        }
                    }
                    for character in typed {
                        play.text(character);
                    }
                    tx.live_only();
                    true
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
                                .on_press_tx(|s: &mut Client, tx| s.close_game(tx)),
                        ),
                )
                .children(from)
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

/// What a game or app is called in the window: a built-in game in the
/// window's words, an app by the name its module claims.
pub(super) fn app_name(app: &App) -> String {
    match app.shipped() {
        Some(g) => t(&format!("games.name.{}", g.id)),
        None => app.name.clone(),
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
