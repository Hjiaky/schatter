//! The player of a message's sound or film, as a browser's controls are
//! (`<audio controls>`, `<video controls>` in `Attachments.svelte`): play
//! and pause, the time, a bar to seek on, the volume; a film in the
//! message at most 420 points wide, and large over the whole window, as
//! the picture viewer shows a picture.
//!
//! What moves while it plays (the picture, the time, the bars) is set by
//! the `film` thread into Rune's live values (`crate::film`): the rows of
//! the chat are built again only when it starts, pauses, ends or fails.
//! So are the controls of a film coming and going: they show while the
//! pointer moves over it and for [`crate::film::CONTROLS_STAY`] after, and
//! always while it is held. A menu offers the speeds a browser's does; the
//! large view makes the window full screen, and Escape a window again. The
//! keys are a browser's player's: Space, ← →, ↑ ↓, M and F.

use rune::{
    Align, Color, Cursor, Cx, Drag, El, Key as Pressed, KeyEvent, Phase as DragPhase,
    PointerButton, PointerEvent, Side, Spring, SurfaceFit, Tx, col, el, row, text,
};

use super::i18n::{self, t, tp};
use super::icons::icon;
use super::parts::{self, Named, small};
use super::theme::*;
use super::{Client, Dialog, cut};
use crate::film::{BAR_H, KNOB, LINE_H, Phase, Player, RATES, Slider, Why, clock};

/// The narrowest film in a message whose controls have the volume's slider.
const ROOM_FOR_VOLUME: f32 = 400.0;

/// How the controls of a film come and go: a browser's fade.
const FADE: Spring = Spring::new(0.2, 0.0);

/// The widest a film is drawn in a message: the web's `video { max-width:
/// min(100%, 420px) }`.
pub const FILM_W: f32 = 420.0;

/// How a file of the chat that is being played stands, for its row.
#[derive(Clone)]
pub struct Now {
    pub phase: Phase,
    /// A film's picture, upright.
    pub size: Option<(u32, u32)>,
    /// A film shown without its sound: the sound's format.
    pub mute: Option<String>,
    pub muted: bool,
    pub duration_us: i64,
    pub player: Player,
}

impl std::fmt::Debug for Now {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Now({:?}, {:?}, {:?}, {}, {})",
            self.phase, self.size, self.mute, self.muted, self.duration_us
        )
    }
}

impl PartialEq for Now {
    fn eq(&self, o: &Now) -> bool {
        (
            &self.phase,
            self.size,
            &self.mute,
            self.muted,
            self.duration_us,
        ) == (&o.phase, o.size, &o.mute, o.muted, o.duration_us)
    }
}

/// The film open large.
#[derive(Clone)]
pub struct FilmView {
    /// `message:hash`.
    pub id: String,
    pub name: String,
    pub size: u64,
    pub server: crate::net::Key,
    pub hash: String,
}

/// The words for why a file does not play.
pub fn why_words(why: &Why) -> String {
    match why {
        Why::Format(name) => tp("native.film.format", &[("format", &cut(name, 40))]),
        Why::TooLong => t("native.film.long"),
        Why::TooLarge => t("native.film.tooLarge"),
        Why::Damaged => t("native.film.damaged"),
    }
}

/// The size a film is drawn at in a message: as wide as it is, 420 at
/// most, in its shape (held to one in four either way).
pub fn box_size(size: Option<(u32, u32)>) -> (f32, f32) {
    let (w, h) = size
        .filter(|(w, h)| *w > 0 && *h > 0)
        .map_or((FILM_W, FILM_W * 9.0 / 16.0), |(w, h)| (w as f32, h as f32));
    let width = w.clamp(160.0, FILM_W);
    let shape = (h / w).clamp(0.25, 4.0);
    (width, (width * shape).round())
}

/// Where on a bar `width` wide a drag at `x` points, 0 to 1.
fn part_at(x: f32, width: f32) -> f32 {
    let part = (x - KNOB / 2.0) / (width - KNOB);
    if width > KNOB && part.is_finite() {
        part.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// A bar of the player: a line, the part filled and a knob, all three
/// moved by the `film` thread or by the person.
fn bar(key: String, player: &Player, which: Slider, line: Color, fill: Color, label: String) -> El {
    let b = player.bar(which);
    let (p1, p2, p3) = (player.clone(), player.clone(), player.clone());
    let seek = matches!(which, Slider::Seek | Slider::SeekLarge);
    let top = (BAR_H - LINE_H) / 2.0;
    el().key(key)
        .role("slider")
        .label(label)
        .focusable(true)
        .h(BAR_H)
        .grow(1.0)
        .min_w(48.0)
        .cursor(Cursor::Pointer)
        .live_range_value(&b.value)
        .on_layout(move |_: &mut Client, rect: [f32; 4]| p1.bar(which).layout(rect[2]))
        .child(
            el().pin(Some(0.0), Some(top), Some(0.0), None)
                .h(LINE_H)
                .radius(LINE_H / 2.0)
                .fill(line),
        )
        .child(
            el().pin(Some(0.0), Some(top), None, None)
                .size(0.0, LINE_H)
                .radius(LINE_H / 2.0)
                .fill(fill)
                .live_rect(&b.fill),
        )
        .child(
            el().pin(Some(0.0), Some((BAR_H - KNOB) / 2.0), None, None)
                .size(KNOB, KNOB)
                .radius(KNOB / 2.0)
                .fill(fill)
                .live_offset(&b.knob),
        )
        .on_drag(move |_: &mut Client, drag: &mut Drag, _tx| {
            let part = part_at(drag.x, drag.w);
            if drag.phase == DragPhase::Up && drag.cancelled() {
                return;
            }
            if seek {
                p2.seek_to(part);
            } else {
                p2.set_volume(part);
            }
        })
        .on_step(move |_: &mut Client, by, _tx| {
            if seek {
                p3.seek_by(i64::from(by) * 5_000_000);
            } else {
                let now = p3.bar(which).part();
                p3.set_volume(now + by as f32 * 0.05);
            }
        })
}

/// The controls: play or pause, the time, the bar, the volume, and for a
/// film the way to see it large. `on` is the colour they are drawn in,
/// `large` whether they are the large view's.
pub fn controls(
    key: &str,
    now: &Now,
    large: bool,
    film: Option<FilmView>,
    on: Color,
    th: &Theme,
) -> El {
    controls_in(key, now, large, film, on, th, true)
}

/// [`controls`], with the volume's slider only where `room` says there is
/// room for it (a browser shows it on the speaker's hover where there is
/// not; here the speaker turns the sound off and on, and ↑ ↓ set it).
fn controls_in(
    key: &str,
    now: &Now,
    large: bool,
    film: Option<FilmView>,
    on: Color,
    th: &Theme,
    room: bool,
) -> El {
    let player = &now.player;
    let playing = matches!(now.phase, Phase::Playing | Phase::Loading);
    let button = |k: &str, name: &str| {
        parts::icon_btn_c(format!("{k}-{key}"), name, on, th).hover_fill(on.alpha(0.14))
    };
    let p = player.clone();
    let toggle = button("film-toggle", if playing { "pause" } else { "play" })
        .named(t(if playing {
            "native.film.pause"
        } else {
            "native.film.play"
        }))
        .on_press(move |_: &mut Client| p.toggle());
    // As wide as the longest time it shows, so that it does not move.
    let longest = format!("{} / {}", clock(now.duration_us), clock(now.duration_us));
    let time = text(player.time().get().to_string())
        .font(TEXT_S)
        .color(on)
        .nowrap()
        .w(longest.chars().count() as f32 * 7.6 + 4.0)
        .live_text(player.time());
    let (seek, volume) = if large {
        (Slider::SeekLarge, Slider::VolumeLarge)
    } else {
        (Slider::Seek, Slider::Volume)
    };
    let p = player.clone();
    let mute = button(
        "film-mute",
        if now.muted || now.mute.is_some() {
            "speaker-off"
        } else {
            "speaker"
        },
    )
    .named(t(if now.muted {
        "native.film.unmute"
    } else {
        "native.film.mute"
    }))
    .on_press(move |_: &mut Client| p.toggle_mute());
    let mut out = row()
        .key(format!("film-controls-{key}"))
        .center_y()
        .gap(S1)
        .w_full()
        .child(toggle)
        .child(time)
        .child(bar(
            format!("film-seek-{key}"),
            player,
            seek,
            on.alpha(0.3),
            th.accent,
            t("native.film.seek"),
        ))
        .child(mute);
    if room {
        out = out.child(el().w(if large { 120.0 } else { 56.0 }).child(bar(
            format!("film-volume-{key}"),
            player,
            volume,
            on.alpha(0.3),
            on,
            t("native.film.volume"),
        )));
    }
    // The speeds, in a menu, as a browser's controls have them.
    let (owner, p) = (key.to_owned(), player.clone());
    out = out.child(
        button("film-more", "more")
            .named(t("native.film.speed"))
            .on_press(move |s: &mut Client| {
                if s.film_speeds.as_ref().is_some_and(|(k, _)| *k == owner) {
                    s.close_speeds();
                } else {
                    s.close_speeds();
                    s.film_speeds = Some((owner.clone(), p.clone()));
                    p.hold_controls(true);
                }
            }),
    );
    if let Some(view) = film {
        out = out.child(
            button("film-large", "expand")
                .named(t("native.film.open"))
                .on_press_tx(move |s: &mut Client, tx| s.film_large(&view, tx)),
        );
    }
    // A control of the player has the keys: the player's keys but Space,
    // which presses the control.
    let p = player.clone();
    out.on_key(move |s: &mut Client, e: &KeyEvent, tx: &mut Tx| {
        !matches!(&e.key, Pressed::Text(t) if t == " ") && s.player_key(&p, e, None, tx)
    })
}

/// A film in a message: its picture, the controls over its foot.
pub fn film_box(key: &str, now: &Now, view: FilmView, th: &Theme) -> El {
    let (w, h) = box_size(now.size);
    let large = view.clone();
    let (p1, p2, p3) = (now.player.clone(), now.player.clone(), now.player.clone());
    let mut stage = el()
        .key(format!("film-{key}"))
        .size(w, h)
        .radius(RADIUS_S)
        .clip_rounded(RADIUS_S)
        .fill(Color::BLACK)
        .focusable(true)
        .on_key(move |s: &mut Client, e: &KeyEvent, tx: &mut Tx| {
            s.player_key(&p1, e, Some(&large), tx)
        })
        .on_pointer_move_local(move |_: &mut Client, _: PointerEvent, tx: &mut Tx| {
            p2.pointer_moved();
            tx.live_only();
        })
        .on_hover_change(move |_: &mut Client, on: bool, tx: &mut Tx| {
            if !on {
                p3.pointer_left();
            }
            tx.live_only();
        })
        .child(
            el().size(w, h)
                .pixels_fit(now.player.pixels(), SurfaceFit::Fit),
        );
    if now.phase == Phase::Loading {
        stage = stage.child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .center()
                .child(small(t("chat.loading"), th.on_media)),
        );
    }
    let foot = el()
        .pin(Some(0.0), None, Some(0.0), Some(0.0))
        .px(S1)
        .py(S1)
        .fill(th.media_scrim)
        .live_opacity(now.player.controls().smooth(FADE))
        .child(controls_in(
            key,
            now,
            false,
            Some(view),
            th.on_media,
            th,
            w >= ROOM_FOR_VOLUME,
        ));
    let mut out = col().gap(S1).child(stage.child(foot));
    if let Some(format) = &now.mute {
        out = out.child(
            small(
                tp("native.film.silent", &[("format", &cut(format, 40))]),
                th.text_3,
            )
            .wrap(),
        );
    }
    out.w(w)
}

impl Client {
    /// Takes in how the players stand, when one changed: the rows of the
    /// files that play are built again, the trace told.
    pub(super) fn player_sync(&mut self) {
        use super::chat::Played;
        let looks: Vec<(Player, crate::film::Look)> = self
            .players
            .iter()
            .filter_map(|p| p.look().map(|l| (p.clone(), l)))
            .collect();
        let before = self.more.played.clone();
        // What played before and is no longer a player's is over.
        self.more
            .played
            .retain(|id, p| !matches!(p, Played::Now(_)) || looks.iter().any(|(_, l)| &l.id == id));
        for (player, l) in &looks {
            let entry = match &l.phase {
                Phase::Failed(why) => Played::Failed(why_words(why)),
                phase => Played::Now(Box::new(Now {
                    phase: phase.clone(),
                    size: l.size,
                    mute: l.mute_because.clone(),
                    muted: l.muted,
                    duration_us: l.duration_us,
                    player: player.clone(),
                })),
            };
            if self.more.played.len() >= 32 {
                self.more
                    .played
                    .retain(|id, _| looks.iter().any(|(_, l)| &l.id == id));
            }
            self.more.played.insert(l.id.clone(), entry);
        }
        if self.more.played != before {
            let said = |p: Option<&Played>| match p {
                Some(Played::Now(n)) => match n.phase {
                    Phase::Loading => "loading",
                    Phase::Playing => "playing",
                    Phase::Paused => "paused",
                    Phase::Ended => "done",
                    Phase::Failed(_) => "failed",
                },
                Some(Played::Failed(_)) => "failed",
                Some(Played::Checking) => "checking",
                None => "stopped",
            };
            let mut ids: Vec<&String> = before.keys().chain(self.more.played.keys()).collect();
            ids.sort();
            ids.dedup();
            for id in ids {
                let (was, is) = (said(before.get(id)), said(self.more.played.get(id)));
                if was != is && !(was == "checking" && is == "stopped") {
                    self.trace(|| format!("play {is}"));
                }
            }
            self.rebuild();
        }
        // The large view of a film that is no longer played closes.
        if let Some(Dialog::Film(v)) = &self.dialog
            && looks
                .iter()
                .find(|(_, l)| l.id == v.id)
                .is_none_or(|(_, l)| l.size.is_none() && l.phase != Phase::Loading)
        {
            self.dialog = None;
            self.trace(|| "dialog closed".into());
        }
    }

    /// The keys of the large view, whatever has them: a browser's
    /// player's ([`Client::player_key`]); Escape closes the menu of speeds
    /// first.
    pub(super) fn film_key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        if self.film_speeds.is_some() && matches!(e.key, Pressed::Escape) {
            self.close_speeds();
            return true;
        }
        let Some(Dialog::Film(v)) = &self.dialog else {
            return false;
        };
        let Some(p) = self.players.of(&v.id) else {
            return false;
        };
        self.player_key(&p, e, None, tx)
    }

    /// A browser's keys for the file that plays: Space (and K) plays or
    /// pauses, ← → go five seconds back or on, ↑ ↓ make it louder or
    /// quieter, M turns the sound off or on, F shows the film large and
    /// full screen (`large`, from a film in a message) or back in its
    /// message. Says whether the key was one of them.
    pub(super) fn player_key(
        &mut self,
        p: &Player,
        e: &KeyEvent,
        large: Option<&FilmView>,
        tx: &mut Tx,
    ) -> bool {
        if e.mods.cmd || e.mods.alt || e.mods.ctrl {
            return false;
        }
        match &e.key {
            Pressed::Left => p.seek_by(-5_000_000),
            Pressed::Right => p.seek_by(5_000_000),
            Pressed::Up => p.set_volume(p.bar(Slider::Volume).part() + 0.05),
            Pressed::Down => p.set_volume(p.bar(Slider::Volume).part() - 0.05),
            Pressed::Text(s) if s == " " || s == "k" => p.toggle(),
            Pressed::Text(s) if s == "m" => p.toggle_mute(),
            Pressed::Text(s) if s == "f" => match large {
                Some(view) => self.film_large(view, tx),
                None if matches!(self.dialog, Some(Dialog::Film(_))) => self.close(tx),
                None => return false,
            },
            _ => return false,
        }
        // A key is a move too: the controls show.
        if p.look().is_some_and(|l| l.size.is_some()) {
            p.pointer_moved();
        }
        true
    }

    /// Shows the film `view` large, and the window full screen, as a
    /// browser's full screen shows a film: Escape (or closing it) makes it
    /// a window again. A window that was full screen already stays so.
    pub(super) fn film_large(&mut self, view: &FilmView, tx: &mut Tx) {
        // The server of the rows shown, which a row does not know itself.
        let Some((server, _)) = self.rows_for.clone() else {
            return;
        };
        self.close_speeds();
        self.open(
            Dialog::Film(FilmView {
                server,
                ..view.clone()
            }),
            tx,
        );
        if matches!(self.dialog, Some(Dialog::Film(_))) && !self.window_full.get() {
            tx.set_full_screen(true);
            self.film_full = true;
            self.trace(|| "film full screen".into());
        }
    }

    /// From the window's turn: once the large view is gone, however it
    /// went, the window it made full screen is a window again.
    pub(super) fn film_turn(&mut self, tx: &mut Tx) {
        if self.film_full && !matches!(self.dialog, Some(Dialog::Film(_))) {
            self.film_full = false;
            tx.set_full_screen(false);
            self.trace(|| "film window".into());
        }
        // A menu of speeds whose file no longer plays goes.
        if self
            .film_speeds
            .as_ref()
            .is_some_and(|(_, p)| p.look().is_none())
        {
            self.close_speeds();
        }
    }

    pub(super) fn close_speeds(&mut self) {
        if let Some((_, p)) = self.film_speeds.take() {
            p.hold_controls(false);
        }
    }

    /// The menu of speeds, over the button that opened it (`Playback
    /// speed` in a browser's menu of a player): the eight it offers, the one
    /// it plays at ticked.
    pub(super) fn film_speeds_view(&self) -> Option<El> {
        let (key, player) = self.film_speeds.as_ref()?;
        let look = player.look()?;
        let th = &self.th;
        let items = RATES.iter().map(|&rate| {
            let words = if rate == 1.0 {
                t("native.film.normal")
            } else {
                i18n::localized(&rate.to_string())
            };
            let on = look.rate == rate;
            let p = player.clone();
            parts::menu_item(format!("film-rate-{rate}"), None, words, false, th)
                .checked(on)
                .children(on.then(|| {
                    row()
                        .grow(1.0)
                        .justify_end()
                        .child(icon("check", 16.0, th.text))
                }))
                .on_press(move |s: &mut Client| {
                    p.set_rate(rate);
                    s.trace(|| format!("film speed {rate}"));
                    s.close_speeds();
                })
        });
        Some(
            parts::popover(th)
                .key("film-speeds")
                .min_w(160.0)
                .child(
                    row()
                        .px(S3)
                        .py(S1)
                        .child(small(t("native.film.speed"), th.text_3)),
                )
                .children(items)
                .raise()
                .on_background_press(|_: &mut Client| {})
                .on_any_press(
                    |s: &mut Client, _: PointerButton, p: PointerEvent, _: &mut Tx| {
                        if p.x < 0.0 || p.y < 0.0 || p.x > p.w || p.y > p.h {
                            s.close_speeds();
                        }
                    },
                )
                .anchored(format!("film-more-{key}"), Side::Top, Align::End, S1),
        )
    }

    /// The film large, over the whole window, as the viewer shows a
    /// picture.
    pub(super) fn film_view(&self, v: &FilmView, _cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let on_media = th.on_media;
        let now = match self.more.played.get(&v.id) {
            Some(super::chat::Played::Now(n)) => (**n).clone(),
            _ => return el(),
        };
        let tool = |key: &str, name: &str, words: String| {
            parts::icon_btn_c(key.to_owned(), name, on_media, th)
                .hover_fill(on_media.alpha(0.14))
                .named(words)
        };
        let (server, hash, name, size) = (v.server.clone(), v.hash.clone(), v.name.clone(), v.size);
        let header = row()
            .center_y()
            .gap(S3)
            .py(S2)
            .pl(S4)
            .pr(S2)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .child(
                        text(cut(&v.name, 200))
                            .font(weight(TEXT_M, MEDIUM))
                            .color(on_media)
                            .truncate(),
                    )
                    .child(small(super::chat::size(v.size), on_media.alpha(0.72))),
            )
            .child(
                tool(
                    "film-download",
                    "download",
                    tp("chat.file.download", &[("name", &v.name)]),
                )
                .on_press_tx(move |s: &mut Client, tx| {
                    s.save_file(server.clone(), hash.clone(), name.clone(), size, tx)
                }),
            )
            .child(
                tool("film-close", "x", t("common.close"))
                    .on_press_tx(|s: &mut Client, tx| s.close(tx)),
            );
        let stage = el()
            .key("film-stage")
            .grow(1.0)
            .min_h(0.0)
            .w_full()
            .child(
                el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .pixels_fit(now.player.pixels(), SurfaceFit::Fit),
            )
            .on_press({
                let p = now.player.clone();
                move |_: &mut Client| p.toggle()
            });
        let foot = row()
            .px(S4)
            .py(S2)
            .live_opacity(now.player.controls().smooth(FADE))
            .child(controls("large", &now, true, None, on_media, th));
        col()
            .key("film-view")
            .role("dialog")
            .label(v.name.clone())
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .fill(th.media.alpha(0.92))
            .modal_tx(false, |s: &mut Client, tx| s.close(tx))
            // The keys of a browser's player, whatever in it has them (a
            // modal view keeps them from the window's own).
            .focusable(true)
            .on_key({
                let p = now.player.clone();
                move |s: &mut Client, e: &KeyEvent, tx: &mut Tx| s.player_key(&p, e, None, tx)
            })
            .on_pointer_move_local({
                let p = now.player.clone();
                move |_: &mut Client, _: PointerEvent, tx: &mut Tx| {
                    p.pointer_moved();
                    tx.live_only();
                }
            })
            .on_hover_change({
                let p = now.player.clone();
                move |_: &mut Client, on: bool, tx: &mut Tx| {
                    if !on {
                        p.pointer_left();
                    }
                    tx.live_only();
                }
            })
            .child(header.live_opacity(now.player.controls().smooth(FADE)))
            .child(stage)
            .child(foot)
            .children(now.mute.as_ref().map(|f| {
                row().px(S4).pb(S2).child(small(
                    tp("native.film.silent", &[("format", &cut(f, 40))]),
                    on_media.alpha(0.72),
                ))
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_film_is_drawn_at_the_web_clients_size_in_its_shape() {
        assert_eq!(box_size(Some((1920, 1080))), (420.0, 236.0));
        assert_eq!(box_size(Some((320, 240))), (320.0, 240.0));
        // Upright, as tall as its shape says (the web does not hold it).
        assert_eq!(box_size(Some((1080, 1920))), (420.0, 747.0));
        // A shape no film has is held to one in four.
        assert_eq!(box_size(Some((4000, 2))), (420.0, 105.0));
        assert_eq!(box_size(Some((2, 4000))), (160.0, 640.0));
        assert_eq!(box_size(None), (420.0, 236.0));
        assert_eq!(box_size(Some((0, 5))), (420.0, 236.0));
    }

    #[test]
    fn a_bar_is_followed_by_its_knob_whatever_the_numbers() {
        assert_eq!(part_at(6.0, 112.0), 0.0);
        assert_eq!(part_at(106.0, 112.0), 1.0);
        assert_eq!(part_at(56.0, 112.0), 0.5);
        assert_eq!(part_at(f32::NAN, 112.0), 0.0);
        assert_eq!(part_at(50.0, 0.0), 0.0);
    }
}
