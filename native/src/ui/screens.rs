//! The screens being watched (`ScreenStage.svelte`, `ScreenTile.svelte`):
//! over the messages, on black, one large or several beside each other,
//! each with who it is, who watches, and ways to make it large, to fill the
//! screen and to stop.
//!
//! The pictures are the stage's (`crate::stage`): Rune draws the newest of
//! each by itself whenever one is set, so nothing here looks for them.
//!
//! Also the people of a voice channel (`VoiceStage.svelte`), above what is
//! written there: around a fire, and in front of the screens they watch.

use std::time::{Duration, Instant};

use rune::{Cursor, Cx, El, ImageFilter, SurfaceFit, Tx, col, el, row, text};
use schatter_core::wire::ChannelKind;

use super::i18n::{t, tp};
use super::icons::icon;
use super::parts::{self, Kind, Named, Reach, small};
use super::theme::*;
use super::{Client, cut, isolated};
use crate::net::Cmd;

impl Client {
    pub(super) fn stage_view(&self, _cx: &mut Cx<Client>) -> Option<El> {
        // Those in windows of their own are not here.
        let here = self.watched_here();
        // Everyone whose camera is on stands under the screens, small;
        // where there is no screen, the live ones take its place.
        let (mut large, mut small) = self.cameras_placed(!here.is_empty());
        if here.is_empty() && large.is_empty() && small.is_empty() {
            return None;
        }
        if self.stage_full {
            small.clear();
            if let Some(one) = &self.stage_focus {
                large.retain(|user| crate::net::camera_key(user) == *one);
            }
        }
        if here.is_empty() {
            let mut stage = col().w_full().gap(S2);
            stage = if self.stage_full {
                stage.key("stage-full").h_full().fill(self.th.media)
            } else {
                stage.key("stage-cameras").px(S5).pb(S2)
            };
            return Some(
                stage
                    .children((!large.is_empty()).then(|| self.cameras_large(&large)))
                    .children((!small.is_empty()).then(|| self.cameras_small(&small))),
            );
        }
        let several = here.len() > 1;
        let users: Vec<String> = match &self.stage_focus {
            Some(user) if here.contains(user) => vec![user.clone()],
            _ => here,
        };
        // Up to three beside each other; more stand in two rows.
        let per_row = if users.len() > 3 {
            users.len().div_ceil(2)
        } else {
            users.len()
        };
        let mut rows = col().w_full().gap(S2);
        // `.stage`: the tiles, with the channel's margins, each of the shape
        // of its picture and together no higher than `STAGE`; filling the
        // screen, the whole window on black.
        let full = self.stage_full;
        rows = if full {
            rows.key("stage-full").h_full().fill(self.th.media)
        } else {
            rows.key("stage-screens").px(S5).pb(S2)
        };
        let down = users.len().div_ceil(per_row.max(1)).max(1) as f32;
        let most = (STAGE - S2 * (down - 1.0)) / down;
        for users in users.chunks(per_row.max(1)) {
            let mut tiles = row().w_full().gap(S2);
            tiles = if full {
                tiles.grow(1.0).min_h(0.0)
            } else {
                tiles.items_center().justify_center()
            };
            for user in users {
                let tile = self.tile(user, several);
                tiles = tiles.child(if full {
                    tile.grow(1.0).min_w(0.0)
                } else {
                    let shape = shape_of(self.stage.newest(user).map(|(_, w, h)| (w, h)));
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .max_w(most * shape)
                        .child(tile.w_full().aspect_ratio(shape))
                });
            }
            rows = rows.child(tiles);
        }
        Some(rows.children((!small.is_empty()).then(|| self.cameras_small(&small))))
    }

    /// Whose screen it is, and what the share is called, if its sharer
    /// said: words of theirs, as text, in the sentence the web client puts
    /// them into.
    pub(super) fn screen_words(&self, user: &str) -> (String, Option<String>) {
        let state = self.voice_server_state();
        let name = state.map(|s| cut(&s.name_of(user), 64)).unwrap_or_default();
        let caption = state
            .and_then(|s| s.voice.get(user))
            .and_then(|v| v.title.as_deref())
            .map(|title| {
                tp(
                    "voice.title.showing",
                    &[("name", &name), ("title", &isolated(&cut(title, 64)))],
                )
            });
        (name, caption)
    }

    fn tile(&self, user: &str, several: bool) -> El {
        let th = &self.th;
        let (name, caption) = self.screen_words(user);
        let (viewers, viewers_tip) = self.viewers_of(user);
        // The controls lie over the picture and go away when the pointer
        // rests (`ScreenTile.svelte`).
        let awake = self.stage_wake.is_some();
        let shown = if awake { 1.0 } else { 0.0 };
        let narrow = self.stage_narrow.contains(user);
        let screen = match self.stage.newest(user) {
            // The largest box of the picture's shape that the tile has room
            // for. Its picture is made as large as the window's pixels
            // there (`crate::stage`), so that Rune draws it pixel for
            // pixel: the nearest texel is the one, and the cheapest.
            Some((pixels, w, h)) => {
                self.stage.in_view(user);
                let filter = if self.stage.at_drawn_size(user) {
                    ImageFilter::Nearest
                } else {
                    ImageFilter::Linear
                };
                let u5 = user.to_owned();
                let ratio = w.max(1) as f32 / h.max(1) as f32;
                // In a tile of its own shape it is the tile (see `in_tile`).
                let fills = !self.stage_full && (ratio / shape_of(Some((w, h))) - 1.0).abs() < 0.02;
                let place = if fills {
                    el().w_full().h_full().pixels_fit(&pixels, SurfaceFit::Fill)
                } else {
                    el().aspect_fit(ratio).pixels_fit(&pixels, SurfaceFit::Fit)
                };
                place.image_filter(filter).on_layout_tx(
                    move |s: &mut Client, rect: [f32; 4], tx| {
                        let scale = tx.scale();
                        s.stage.drawn_at(&u5, rect[2] * scale, rect[3] * scale);
                        s.trace(|| {
                            format!(
                                "tile {} {:.0},{:.0} {:.0}x{:.0} scale={scale}",
                                super::cut_id(&u5),
                                rect[0],
                                rect[1],
                                rect[2],
                                rect[3]
                            )
                        });
                    },
                )
            }
            None => small(t("voice.tile.waiting"), th.on_media).opacity(0.7),
        };
        let focused = self.stage_focus.as_deref() == Some(user);
        let sound = self.screen_sound.contains(user).then(|| {
            let volume = self.prefs.screen_volumes.get(user).copied();
            let muted = self.screen_muted.contains(user);
            let (u, u2) = (user.to_owned(), user.to_owned());
            sound_controls(
                user,
                &name,
                (volume.unwrap_or(1.0), muted, self.deafened),
                narrow,
                th,
                move |s: &mut Client, volume| s.set_screen_volume(&u, volume),
                move |s: &mut Client| s.mute_screen(&u2),
            )
        });
        let u2 = user.to_owned();
        let (u3, u4) = (user.to_owned(), user.to_owned());
        let full = self.stage_full;
        let badge = |key: String| {
            row()
                .key(key)
                .px(S2)
                .py(S1)
                .radius(RADIUS_S)
                .fill(th.media_scrim)
        };
        let mut buttons = row();
        // One button for all the screens on the full screen together;
        // where one of them stands alone on it, back to all of them.
        if several && (!full || focused) {
            buttons = buttons.child(
                parts::icon_btn_c(format!("focus-{user}"), "tiles", th.on_media, th)
                    .fill(th.media_scrim)
                    .named(t("voice.tile.allFull"))
                    .on_press_tx(move |s: &mut Client, tx| {
                        if s.stage_full {
                            s.stage_focus = None;
                        } else {
                            s.fill_screen(None, true, tx);
                        }
                    }),
            );
        }
        let u6 = user.to_owned();
        buttons = buttons
            .children(self.size_button(user, &name))
            .child(
                parts::icon_btn_c(format!("apart-{user}"), "popout", th.on_media, th)
                    .fill(th.media_scrim)
                    .named(t("voice.tile.apart"))
                    .on_press_tx(move |s: &mut Client, tx| s.take_apart(&u6, tx)),
            )
            .child(
                parts::icon_btn_c(format!("full-{user}"), "expand", th.on_media, th)
                    .fill(th.media_scrim)
                    .named(if full {
                        t("voice.tile.leaveFull")
                    } else {
                        t("voice.tile.fullScreen")
                    })
                    .on_press_tx(move |s: &mut Client, tx| {
                        let on = !s.stage_full;
                        s.fill_screen(Some(u3.clone()), on, tx)
                    }),
            )
            .child(
                parts::icon_btn_c(format!("stop-{user}"), "x", th.on_media, th)
                    .fill(th.media_scrim)
                    .named(tp("voice.tile.stopWatchingLabel", &[("name", &name)]))
                    .on_press(move |s: &mut Client| s.toggle_watch(Some(u2.clone()))),
            );
        let note = super::sizes::note(self.size_seen(user), user, &name, th);
        let buttons = buttons.opacity(shown).on_layout_tx(traced("buttons", user));
        let count = badge(format!("viewers-{user}"))
            .center_y()
            .gap(S1)
            .help(viewers_tip)
            .child(icon("eye", 14.0, th.on_media))
            .child(small(viewers.len().to_string(), th.on_media));
        let sound = sound.map(|s| s.opacity(shown).on_layout_tx(traced("sound", user)));
        // Cut where it would run over the picture or the sound, whole on hover.
        let whole = caption.unwrap_or(name);
        let named = badge(format!("name-{user}"))
            .help(whole.clone())
            .min_w(0.0)
            .opacity(shown)
            .child(small(whole, th.on_media).truncate().max_w(360.0));
        let bars = if narrow {
            // One above the other and close to the edge: the buttons alone
            // are as wide as a phone's screen among three others.
            [
                col()
                    .pin(Some(S1), Some(S1), Some(S1), None)
                    .gap(S1)
                    .child(buttons.w_full().flex_wrap().justify_end())
                    .child(row().child(count))
                    .children(note),
                col()
                    .pin(Some(S1), None, Some(S1), Some(S1))
                    .gap(S1)
                    .child(row().w_full().child(named))
                    .children(sound.map(|s| s.w_full())),
            ]
        } else {
            [
                row()
                    .pin(Some(S3), Some(S3), Some(S3), None)
                    .items_start()
                    .justify_between()
                    .child(col().items_start().gap(S1).child(count).children(note))
                    .child(buttons.gap(S1)),
                row()
                    .pin(Some(S3), None, Some(S3), Some(S3))
                    .items_end()
                    .justify_between()
                    .gap(S2)
                    .child(named.shrink())
                    .children(sound),
            ]
        };
        let u7 = user.to_owned();
        el().radius(RADIUS)
            .clip_rounded(RADIUS)
            .fill(th.media)
            .center()
            .cursor(tile_cursor(full, awake))
            .on_layout_tx(move |s: &mut Client, [x, y, w, h], tx| {
                let id = super::cut_id(&u7);
                s.trace(|| format!("tile-box {id} {x:.0},{y:.0} {w:.0}x{h:.0}"));
                if (w < NARROW) == s.stage_narrow.contains(&u7) {
                    tx.live_only();
                } else if w < NARROW {
                    s.stage_narrow.insert(u7.clone());
                } else {
                    s.stage_narrow.remove(&u7);
                }
            })
            .on_pointer_move_local(|s: &mut Client, _p, tx| s.wake_stage(tx))
            .on_hover_change(|s: &mut Client, over, _tx| {
                if !over {
                    s.stage_wake = None;
                }
            })
            // The second press of two fills the screen with it, or goes
            // back, as on the web.
            .on_double_press_tx(move |s: &mut Client, tx| {
                let on = !s.stage_full;
                s.fill_screen(Some(u4.clone()), on, tx)
            })
            .child(screen)
            .children(bars)
    }

    /// Mutes the sound of `user`'s screen, or lets it be heard again.
    pub(super) fn mute_screen(&mut self, user: &str) {
        let muted = !self.screen_muted.remove(user);
        if muted {
            self.screen_muted.insert(user.to_owned());
        }
        let volume = self.prefs.screen_volumes.get(user).copied().unwrap_or(1.0);
        self.send(Cmd::SetScreenVolume {
            user: user.to_owned(),
            volume: if muted { 0.0 } else { volume },
        });
    }

    /// The volume of a screen's sound, 0 to 200 % in steps of 5; moving it
    /// takes the mute away, as the web's slider does.
    pub(super) fn set_screen_volume(&mut self, user: &str, volume: f32) {
        let v = stepped_volume(volume);
        let was_muted = self.screen_muted.remove(user);
        if !was_muted && self.prefs.screen_volumes.get(user).copied().unwrap_or(1.0) == v {
            return;
        }
        if self.prefs.screen_volumes.len() < 512 || self.prefs.screen_volumes.contains_key(user) {
            self.prefs.screen_volumes.insert(user.to_owned(), v);
        }
        self.save_prefs();
        self.send(Cmd::SetScreenVolume {
            user: user.to_owned(),
            volume: v,
        });
    }

    /// Who watches `user`'s screen: their names (cut) and what the count
    /// says to the pointer that rests on it (`Viewers.svelte`).
    pub(super) fn viewers_of(&self, user: &str) -> (Vec<String>, String) {
        let viewers: Vec<String> = self
            .voice_server_state()
            .and_then(|s| s.voice.get(user).map(|v| (s, v)))
            .map(|(s, v)| {
                v.viewers
                    .iter()
                    .take(50)
                    .map(|w| cut(&s.name_of(w), 32))
                    .collect()
            })
            .unwrap_or_default();
        let tip = if viewers.is_empty() {
            t("people.viewers.none")
        } else {
            tp("people.viewers.watching", &[("names", &viewers.join(", "))])
        };
        (viewers, tip)
    }

    /// The pointer moved over the screens: their controls show.
    pub(super) fn wake_stage(&mut self, tx: &mut Tx) {
        // Where they show already, nothing is drawn again for it.
        if self.stage_wake.replace(Instant::now()).is_some() {
            tx.live_only();
        }
    }

    /// Hides the controls of the screens once the pointer has rested; asks
    /// to be woken for it, once at a time. Whether it changed what is drawn.
    pub(super) fn stage_rest(&mut self, tx: &mut Tx) -> bool {
        let Some(at) = self.stage_wake else {
            return false;
        };
        let rested = at.elapsed();
        if rested >= STAGE_REST {
            self.stage_wake = None;
            return true;
        }
        let clock = tx.clock();
        if clock + 0.001 >= self.stage_wake_due {
            let left = STAGE_REST - rested;
            tx.wake_after(left);
            self.stage_wake_due = clock + left.as_secs_f64();
        }
        false
    }

    /// One's own share, small, in the voice panel: a click opens it large
    /// and live; who watches it is counted in its corner.
    pub(super) fn own_preview(&self, _cx: &mut Cx<Client>) -> Option<El> {
        let (pixels, w, h) = self.stage.newest(crate::net::OWN_SCREEN)?;
        let th = &self.th;
        let width = 216.0;
        let height = (width * h as f32 / (w as f32).max(1.0)).min(160.0);
        let me = self.me_on(self.voice.server.as_deref().unwrap_or_default());
        let (viewers, tip) = self.viewers_of(&me);
        Some(
            col()
                .key("own-preview")
                .radius(RADIUS_S)
                .clip_rounded(RADIUS_S)
                .fill(th.media)
                .cursor(Cursor::Pointer)
                .role("button")
                .focusable(true)
                .press_on_return()
                .label(t("voice.preview.openLabel"))
                .help(t("voice.preview.open"))
                .on_press(|s: &mut Client| s.own_large = true)
                .child(
                    el().size(width, height)
                        .pixels_fit(&pixels, SurfaceFit::Fit)
                        .child(
                            el().pin(Some(S2), Some(S2), None, None).child(
                                row()
                                    .key("own-viewers")
                                    .px(S2)
                                    .py(S1)
                                    .radius(RADIUS_S)
                                    .fill(th.media_scrim)
                                    .center_y()
                                    .gap(S1)
                                    .help(tip)
                                    .child(icon("eye", 14.0, th.on_media))
                                    .child(small(viewers.len().to_string(), th.on_media)),
                            ),
                        ),
                ),
        )
    }

    /// One's own share, large and live, in a dialog of its own
    /// (`SharePreview.svelte`): over the window until it is closed.
    pub(super) fn own_large_view(&self, _cx: &mut Cx<Client>) -> Option<El> {
        if !self.own_large {
            return None;
        }
        let th = &self.th;
        let me = self.me_on(self.voice.server.as_deref().unwrap_or_default());
        let (_, tip) = self.viewers_of(&me);
        let picture = match self.stage.newest(crate::net::OWN_SCREEN) {
            Some((pixels, w, h)) => el()
                .aspect_fit(w.max(1) as f32 / h.max(1) as f32)
                .pixels_fit(&pixels, SurfaceFit::Fit)
                .w_full(),
            None => small(t("voice.tile.waiting"), th.on_media).opacity(0.7),
        };
        let panel = parts::float_r(true, RADIUS_L, th)
            .key("own-large")
            .w(920.0)
            .shrink()
            .max_h(720.0)
            .padding(S5)
            .gap(S4)
            .child(
                row()
                    .center_y()
                    .gap(S2)
                    .child(
                        text(t("voice.preview.title"))
                            .font(weight(TEXT_M, MEDIUM))
                            .color(th.text)
                            .grow(1.0)
                            .shrink(),
                    )
                    .child(
                        row()
                            .key("own-large-viewers")
                            .center_y()
                            .gap(S1)
                            .help(tip)
                            .child(icon("eye", 14.0, th.text_3))
                            .child(small(self.viewers_of(&me).0.len().to_string(), th.text_3)),
                    )
                    .child(
                        parts::icon_btn("own-large-close", "x", false, th)
                            .size(28.0, 28.0)
                            .named(t("common.close"))
                            .on_press(|s: &mut Client| s.own_large = false),
                    ),
            )
            .child(
                el().w_full()
                    .radius(RADIUS_S)
                    .clip_rounded(RADIUS_S)
                    .fill(th.media)
                    .center()
                    .child(picture),
            )
            .modal_tx(true, |s: &mut Client, _tx| s.own_large = false);
        Some(
            super::material::veil(
                row()
                    .key("own-large-veil")
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)),
                th,
            )
            .center()
            .padding(S4)
            .child(panel),
        )
    }
}

/// The volume of a screen's sound, and muting it (`ScreenTile.svelte`):
/// the number, a slider from 0 to 200 % in steps of 5, the speaker. In
/// whatever window (`S`) the screen is: `set` is told how loud, `mute`
/// that the speaker was pressed.
pub(super) fn sound_controls<S: 'static>(
    user: &str,
    name: &str,
    (volume, muted, deafened): (f32, bool, bool),
    narrow: bool,
    th: &Theme,
    set: impl Fn(&mut S, f32) + Clone + 'static,
    mute: impl Fn(&mut S) + 'static,
) -> El {
    let percent = (volume * 100.0).round() as i32;
    let tip = tp(
        "voice.tile.volume",
        &[("name", name), ("percent", &percent.to_string())],
    );
    let step = set.clone();
    row()
        .center_y()
        .gap(S1)
        .px(S1)
        .radius(RADIUS_S)
        .fill(th.media_scrim)
        // (The slider says it too, to the pointer that rests on it.)
        .children((!narrow).then(|| {
            small(
                tp("voice.tile.percent", &[("percent", &percent.to_string())]),
                th.on_media,
            )
        }))
        .child(
            if narrow {
                parts::slider(format!("svol-{user}"), volume / 2.0, th)
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
            } else {
                parts::slider(format!("svol-{user}"), volume / 2.0, th).w(88.0)
            }
            .label(tip.clone())
            .help(tip)
            .on_drag(move |s: &mut S, drag: &mut rune::Drag, _tx| {
                set(s, parts::slider_part(drag.x, drag.w) * 2.0);
            })
            .on_step(move |s: &mut S, by, _tx| step(s, volume + by as f32 * 0.05)),
        )
        .child(
            parts::icon_btn_c(
                format!("smute-{user}"),
                // Deafened, nothing of it is heard either.
                if muted || deafened {
                    "speaker-off"
                } else {
                    "speaker"
                },
                if muted { th.danger } else { th.on_media },
                th,
            )
            .named(if muted {
                tp("voice.tile.unmuteLabel", &[("name", name)])
            } else {
                tp("voice.tile.muteLabel", &[("name", name)])
            })
            .on_press(move |s: &mut S| mute(s)),
        )
}

/// Narrower than this, what lies over a screen does not fit side by side:
/// how many watch it and its five buttons, its name and its sound.
const NARROW: f32 = 260.0;

/// Says where a part of `user`'s tile was laid out, for the tests.
fn traced(part: &'static str, user: &str) -> impl Fn(&mut Client, [f32; 4], &mut Tx) + 'static {
    let id = super::cut_id(user).to_owned();
    move |s, [x, y, w, h], _| {
        s.trace(|| format!("tile-{part} {id} {x:.0},{y:.0} {w:.0}x{h:.0}"));
    }
}

/// How long the pointer rests on a screen before its controls go.
/// The pointer over a screen: on the full screen it is hidden once it has
/// rested, with the controls (`.tile.full:not(.active)`, `ScreenTile.svelte`).
pub(super) fn tile_cursor(full: bool, awake: bool) -> Cursor {
    if full && !awake {
        Cursor::Hidden
    } else {
        Cursor::Default
    }
}

/// Width over height of a screen's tile: the picture's, held to what has room
/// for the buttons over it, and what is as good as 16:9 is that, or a tile
/// would move by a pixel with each size its picture comes in. Before the
/// first picture nobody knows, and most screens are 16:9.
fn shape_of(picture: Option<(u32, u32)>) -> f32 {
    let wide = 16.0 / 9.0;
    let Some((w, h)) = picture else { return wide };
    let shape = (w.max(1) as f32 / h.max(1) as f32).clamp(0.75, 3.0);
    if (shape / wide - 1.0).abs() < 0.02 {
        wide
    } else {
        shape
    }
}

/// Under the count of who watches, clear of the buttons on the other side.
pub(super) fn under_count(note: El) -> El {
    el().pin(Some(S3), Some(S3 + H_SMALL + S1), None, None)
        .child(note)
}

pub(super) const STAGE_REST: Duration = Duration::from_millis(2500);

// ------------------------------------------------------- the voice stage

/// The fire, five lines of nine letters (`VoiceStage.svelte`). It burns
/// low while people sit there, and high while one of them speaks; with
/// nobody there it only glows.
const LOGS: &str = " ==###== ";
const EMBERS: [&str; 4] = ["         ", "         ", "         ", "   .,.   "];
const LOW: [[&str; 4]; 3] = [
    ["         ", "         ", "    )    ", "   (|/   "],
    ["         ", "         ", "   (     ", "   \\|)   "],
    ["         ", "         ", "    ,    ", "   (|)   "],
];
const HIGH: [[&str; 4]; 3] = [
    ["    )    ", "   ( )   ", "  ) ( (  ", " ( \\|/ ) "],
    ["   (     ", "   ) )   ", "  ( ) )  ", " ) \\|/ ( "],
    ["     )   ", "  ( (    ", " ( ) ( ) ", "  )\\|/(  "],
];

/// How the fire burns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fire {
    Embers,
    Low,
    High,
}

impl Fire {
    /// Its picture at frame `frame` (any number: taken modulo three).
    pub fn art(self, frame: usize) -> String {
        let lines = match self {
            Fire::Embers => EMBERS,
            Fire::Low => LOW[frame % 3],
            Fire::High => HIGH[frame % 3],
        };
        let mut out = lines.join("\n");
        out.push('\n');
        out.push_str(LOGS);
        out
    }

    /// How long a frame of it stands, where it moves.
    pub fn period(self) -> Option<Duration> {
        match self {
            Fire::Embers => None,
            Fire::Low => Some(Duration::from_millis(520)),
            Fire::High => Some(Duration::from_millis(180)),
        }
    }
}

/// People drawn on the stage at most: who is beyond them is not seated.
const MAX_ON_STAGE: usize = 100;
/// Seats in front of one screen, and the size of a face there.
const FRONT: usize = 6;
const FRONT_DISC: f32 = 32.0;
/// Columns of seats on either side of the fire, at most, however wide.
const MAX_RINGS: usize = 8;
/// A screen on the stage, 16:9.
const TV_W: f32 = 184.0;
const TV_H: f32 = TV_W * 9.0 / 16.0;

/// The sizes the stage is laid out in, from its width (`size`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seating {
    pub first: f32,
    pub step: f32,
    pub disc: f32,
    pub dy: f32,
    /// Columns on each side.
    pub rings: usize,
}

impl Seating {
    pub fn for_width(width: f32) -> Seating {
        let width = if width.is_finite() {
            width.max(0.0)
        } else {
            0.0
        };
        let (first, step, disc, dy) = if width < 420.0 {
            (66.0, 58.0, 32.0, 60.0)
        } else {
            (100.0, 80.0, 40.0, 70.0)
        };
        let fit = ((width / 2.0 - first - step / 2.0) / step).floor() + 1.0;
        let rings = if fit > 1.0 {
            (fit as usize).min(MAX_RINGS)
        } else {
            1
        };
        Seating {
            first,
            step,
            disc,
            dy,
            rings,
        }
    }

    pub fn seats(&self) -> usize {
        self.rings * 6
    }

    pub fn height(&self) -> f32 {
        2.0 * self.dy + self.disc + 24.0
    }

    /// Where seat `i` stands: the middle of its top, from the room's left.
    /// Columns of three on either side, the nearest first; the outer two
    /// of a column lean in a little, an arc and not a queue.
    pub fn place(&self, i: usize, width: f32) -> (f32, f32) {
        let side = if i % 2 == 1 { 1.0 } else { -1.0 };
        let slot = i / 2;
        let row = [0.0, -1.0, 1.0][slot % 3];
        let lean = if row == 0.0 { 0.0 } else { 10.0 };
        let x = self.first + (slot / 3) as f32 * self.step - lean;
        (width / 2.0 + side * x, self.dy + row * self.dy)
    }
}

/// Who sits where: in front of each screen whoever in the channel watches
/// it (at one screen only, at most [`FRONT`], the last seat a count), and
/// around the fire everyone else who is not counted at a screen.
#[derive(Debug, Default, PartialEq)]
pub struct Seated {
    /// A screen's sharer, who sits in front of it, and how many more.
    pub screens: Vec<(String, Vec<String>, usize)>,
    pub fire: Vec<String>,
}

/// `people`: who is in the channel, in the order they are shown, and for
/// each whether they share and who watches them. Only the first
/// [`MAX_ON_STAGE`] are seated.
pub fn seat(people: &[(String, bool, Vec<String>)]) -> Seated {
    let people = &people[..people.len().min(MAX_ON_STAGE)];
    let mut taken = std::collections::HashSet::new();
    let mut over = std::collections::HashSet::new();
    let mut out = Seated::default();
    for (sharer, screen, viewers) in people {
        if !screen {
            continue;
        }
        let folk: Vec<&String> = people
            .iter()
            .map(|(u, _, _)| u)
            .filter(|u| *u != sharer && !taken.contains(*u) && viewers.contains(u))
            .collect();
        taken.extend(folk.iter().map(|u| (*u).clone()));
        let shown = if folk.len() > FRONT {
            FRONT - 1
        } else {
            folk.len()
        };
        over.extend(folk[shown..].iter().map(|u| (*u).clone()));
        out.screens.push((
            sharer.clone(),
            folk[..shown].iter().map(|u| (*u).clone()).collect(),
            folk.len() - shown,
        ));
    }
    out.fire = people
        .iter()
        .map(|(u, _, _)| u)
        .filter(|u| !taken.contains(*u) && !over.contains(*u))
        .cloned()
        .collect();
    out
}

impl Client {
    /// Whether this client is in the voice channel `channel` of `key`.
    fn here(&self, key: &str, channel: &str) -> bool {
        self.voice.server.as_deref() == Some(key) && self.voice.channel.as_deref() == Some(channel)
    }

    pub(super) fn speaks(&self, user: &str, muted: bool) -> bool {
        !muted && self.levels.get(user).copied().unwrap_or(0.0) > 0.02
    }

    /// The fire of the voice channel looked at, where its stage is shown.
    pub(super) fn stage_fire(&self) -> Option<Fire> {
        let (key, channel) = self.rows_for.as_ref()?;
        let state = self.server(key)?.state.as_ref()?;
        if state.channel(channel)?.kind != ChannelKind::Voice {
            return None;
        }
        let here = self.here(key, channel);
        if here && !(self.watched_here().is_empty() && self.cameras.is_empty()) {
            return None;
        }
        let mut people = state.voices_in(channel).take(MAX_ON_STAGE).peekable();
        people.peek()?;
        let speaking = here && people.any(|v| self.speaks(&v.user, v.muted));
        Some(if speaking { Fire::High } else { Fire::Low })
    }

    /// The people in a voice channel, on the page of what is written there
    /// (`VoiceStage.svelte`): around a fire drawn in letters, and in front
    /// of each shared screen whoever watches it. From here one joins and
    /// starts watching; a watched screen takes the room instead.
    pub(super) fn voice_stage(
        &self,
        key: &str,
        c: &schatter_core::wire::Channel,
        _cx: &mut Cx<Client>,
    ) -> Option<El> {
        let th = &self.th;
        let state = self.server(key)?.state.as_ref()?;
        let here = self.here(key, &c.id);
        if here && !(self.watched_here().is_empty() && self.cameras.is_empty()) {
            return None;
        }
        let me = state.me.id.clone();
        let mut voices: Vec<_> = state.voices_in(&c.id).take(MAX_ON_STAGE).collect();
        voices.sort_by_cached_key(|v| (state.name_of(&v.user).to_lowercase(), v.user.clone()));
        let people: Vec<(String, bool, Vec<String>)> = voices
            .iter()
            .map(|v| (v.user.clone(), v.screen, v.viewers.clone()))
            .collect();
        let seated = seat(&people);
        let fire = if voices.is_empty() {
            Fire::Embers
        } else if here && voices.iter().any(|v| self.speaks(&v.user, v.muted)) {
            Fire::High
        } else {
            Fire::Low
        };
        let width = self.stage_width.get();
        let size = Seating::for_width(width);
        let person = |user: &str, disc: f32| -> El {
            let Some(v) = voices.iter().find(|v| v.user == user) else {
                return el();
            };
            let name = cut(&state.name_of(user), 64);
            let speaking = here && self.speaks(user, v.muted);
            let quiet = if v.gagged || v.listen_only {
                Some((
                    "mic-off",
                    t(if v.gagged {
                        "sidebar.occupant.mutedByModerator"
                    } else {
                        "sidebar.occupant.listenOnly"
                    }),
                ))
            } else if v.deafened {
                Some(("headphones-off", t("sidebar.occupant.deafened")))
            } else if v.muted {
                Some(("mic-off", t("sidebar.occupant.muted")))
            } else if v.screen {
                Some(("screen", t("sidebar.occupant.sharing")))
            } else if v.camera {
                Some(("camera", t("sidebar.occupant.camera")))
            } else {
                None
            };
            let (k, u) = (key.to_owned(), user.to_owned());
            let seat = format!("stage-user-{user}");
            col()
                .key(seat.clone())
                .reachable()
                .has_popup(rune::HasPopup::Dialog)
                .items_center()
                .gap(S1)
                .w_full()
                .min_w(0.0)
                .radius(RADIUS_S)
                .cursor(Cursor::Pointer)
                .hover_group()
                .named(name.clone())
                // Whoever sits here opens their card.
                .on_press_tx({
                    let (k, u) = (k.clone(), u.clone());
                    let seat = seat.clone();
                    move |s: &mut Client, tx| {
                        // From the keyboard, beside the seat.
                        let anchor = match tx.press_point() {
                            Some(p) => super::members::CardAnchor::Rect([
                                p.window_x - p.x,
                                p.window_y - p.y,
                                p.w,
                                p.h,
                            ]),
                            None => super::members::CardAnchor::Key(seat.clone()),
                        };
                        s.open_card(&k, &u, anchor);
                    }
                })
                .on_secondary_press(move |s: &mut Client, p, _tx| {
                    s.open_person_menu(&k, &u, (p.x, p.y), Some(&seat));
                })
                .child(parts::avatar(
                    parts::Face {
                        user,
                        name: &name,
                        picture: self.face(key, user),
                        size: disc,
                        online: true,
                        speaking,
                        bot: self.is_bot(key, user),
                    },
                    th,
                ))
                .child(
                    row()
                        .center_y()
                        .gap(S1)
                        .max_w(disc * 2.5)
                        .child(
                            small(name.clone(), if speaking { th.text } else { th.text_2 })
                                .group_color(th.text)
                                .truncate()
                                .min_w(0.0),
                        )
                        .children(
                            quiet.map(|(i, why)| el().help(why).child(icon(i, 14.0, th.text_3))),
                        ),
                )
        };

        // The room: the fire in its middle, the seats around it.
        let middle = size.dy + size.disc / 2.0;
        let art = text(fire.art(self.fire_frame))
            .font(text_of(FS_S).mono().lh(14.0))
            .color(if fire == Fire::Embers {
                th.text_3
            } else {
                th.live
            })
            .nowrap();
        let mut room = el()
            .key("stage-room")
            .grow(1.0)
            .min_w(200.0)
            .h(size.height())
            .on_layout(|s: &mut Client, rect: [f32; 4]| {
                let w = rect[2];
                if w.is_finite() && (s.stage_width.get() - w).abs() > 0.5 {
                    s.stage_width.set(w);
                }
            })
            .child(
                row()
                    .key("stage-fire")
                    .pin(Some(width / 2.0 - 60.0), Some(middle - 40.0), None, None)
                    .size(120.0, 80.0)
                    .center()
                    .child(art),
            );
        if width > 0.0 {
            let seats = size.seats();
            let (shown, more) = if seated.fire.len() > seats {
                (seats - 1, seated.fire.len() - (seats - 1))
            } else {
                (seated.fire.len(), 0)
            };
            let w = size.step - 4.0;
            for (i, user) in seated.fire.iter().take(shown).enumerate() {
                let (left, top) = size.place(i, width);
                room = room.child(
                    el().pin(Some(left - w / 2.0), Some(top), None, None)
                        .w(w)
                        .child(person(user, size.disc)),
                );
            }
            if more > 0 {
                let (left, top) = size.place(shown, width);
                room = room.child(
                    row()
                        .key("stage-more")
                        .pin(Some(left - size.disc / 2.0), Some(top), None, None)
                        .size(size.disc, size.disc)
                        .radius(size.disc / 2.0)
                        .fill(th.fill)
                        .center()
                        .child(small(format!("+{more}"), th.text_2)),
                );
            }
        }
        let mut spots = row()
            .flex_wrap()
            .center_y()
            .justify_center()
            .gap(S5)
            .w_full()
            .child(room);
        for (sharer, front, more) in &seated.screens {
            let name = cut(&state.name_of(sharer), 64);
            let label = col()
                .pin(Some(0.0), None, Some(0.0), Some(0.0))
                .px(S2)
                .pt(S3)
                .pb(S1)
                .fill(th.media_scrim)
                .child(small(name.clone(), th.on_media).truncate());
            let tv = row()
                .key(format!("stage-screen-{sharer}"))
                .size(TV_W, TV_H)
                .radius(RADIUS_S)
                .clip_rounded(RADIUS_S)
                .fill(th.media)
                .center();
            let tv = if here && *sharer != me {
                let u = sharer.clone();
                tv.reachable()
                    .cursor(Cursor::Pointer)
                    .named(tp("sidebar.screen.watch", &[("name", &name)]))
                    .on_press(move |s: &mut Client| s.toggle_watch(Some(u.clone())))
                    .child(small(t("sidebar.screen.watchShort"), th.on_media))
            } else if *sharer == me
                && here
                && let Some((pixels, _, _)) = self.stage.newest(crate::net::OWN_SCREEN)
            {
                // One's own capture: nothing is asked of the server for it.
                tv.child(el().size(TV_W, TV_H).pixels_fit(&pixels, SurfaceFit::Fit))
            } else {
                tv.child(icon("screen", 18.0, th.on_media))
            }
            .child(label);
            let mut seats = row().flex_wrap().gap(S1).min_h(54.0).w(TV_W);
            for user in front {
                seats = seats.child(
                    el().w((TV_W - 2.0 * S1) / 3.0)
                        .child(person(user, FRONT_DISC)),
                );
            }
            if *more > 0 {
                seats = seats.child(
                    row()
                        .size(H_ICON, H_ICON)
                        .radius(H_ICON / 2.0)
                        .fill(th.fill)
                        .center()
                        .child(small(format!("+{more}"), th.text_2)),
                );
            }
            spots = spots.child(col().w(TV_W).gap(S2).child(tv).child(seats));
        }
        let mut stage = col()
            .key("voice-stage")
            .label(tp("voice.people.label", &[("name", &cut(&c.name, 64))]))
            .mx(S5)
            .mb(S2)
            .padding(S4)
            .radius(RADIUS_L)
            .fill(th.surface_rail)
            .child(spots);
        if voices.is_empty() || !here {
            let mut foot = row().flex_wrap().center_y().justify_center().gap(S4).mt(S2);
            if voices.is_empty() {
                foot = foot.child(parts::hint(
                    tp("voice.people.none", &[("name", &cut(&c.name, 64))]),
                    th,
                ));
            }
            if !here {
                let (k, id) = (key.to_owned(), c.id.clone());
                foot = foot.child(
                    parts::btn("stage-join", t("voice.people.join"), Kind::Primary, th).on_press(
                        move |s: &mut Client| {
                            s.toggle_voice(Some((k.clone(), id.clone())));
                        },
                    ),
                );
            }
            stage = stage.child(foot);
        }
        Some(stage)
    }
}

#[cfg(test)]
mod stage_tests {
    use super::*;

    fn person(user: &str, screen: bool, viewers: &[&str]) -> (String, bool, Vec<String>) {
        (
            user.to_owned(),
            screen,
            viewers.iter().map(|v| (*v).to_owned()).collect(),
        )
    }

    #[test]
    fn a_tile_has_the_shape_of_its_picture() {
        let wide = 16.0 / 9.0;
        // Before the first picture, and in each size it may come in after:
        // the tile does not move.
        for same in [None, Some((1920, 1080)), Some((852, 478)), Some((426, 240))] {
            assert_eq!(shape_of(same), wide, "{same:?}");
        }
        assert_eq!(shape_of(Some((1600, 1000))), 1.6);
        assert_eq!(shape_of(Some((1600, 1000))), shape_of(Some((800, 500))));
        // A phone held upright, and what no screen is: room for the buttons.
        for (odd, held) in [((1080, 2400), 0.75), ((0, 0), 1.0), ((4000, 1), 3.0)] {
            assert_eq!(shape_of(Some(odd)), held, "{odd:?}");
        }
    }

    #[test]
    fn whoever_watches_sits_in_front_of_one_screen_and_the_rest_at_the_fire() {
        let people = [
            person("ada", true, &["bo", "cy", "zed"]),
            person("bo", true, &["ada", "cy"]),
            person("cy", false, &[]),
            person("di", false, &[]),
        ];
        let seated = seat(&people);
        // Cy watches both: at the first screen only. Zed is not here.
        assert_eq!(
            seated.screens,
            vec![
                ("ada".into(), vec!["bo".into(), "cy".into()], 0),
                ("bo".into(), vec!["ada".into()], 0),
            ]
        );
        assert_eq!(seated.fire, vec!["di".to_owned()]);
    }

    #[test]
    fn a_crowd_at_a_screen_is_counted_not_seated() {
        let names: Vec<String> = (0..20).map(|i| format!("p{i:02}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut people = vec![person("host", true, &refs)];
        people.extend(names.iter().map(|n| person(n, false, &[])));
        let seated = seat(&people);
        let (_, front, more) = &seated.screens[0];
        assert_eq!((front.len(), *more), (FRONT - 1, 20 - (FRONT - 1)));
        // Who is counted there is not drawn at the fire either.
        assert_eq!(seated.fire, vec!["host".to_owned()]);
    }

    #[test]
    fn a_server_that_lists_thousands_seats_no_more_than_the_stage_holds() {
        let many: Vec<String> = (0..2000).map(|i| format!("u{i}")).collect();
        let refs: Vec<&str> = many.iter().map(String::as_str).collect();
        let people: Vec<_> = many.iter().map(|u| person(u, true, &refs)).collect();
        let seated = seat(&people);
        assert!(seated.screens.len() <= MAX_ON_STAGE);
        assert!(seated.screens.iter().all(|(_, f, _)| f.len() <= FRONT));
        assert!(seated.fire.len() <= MAX_ON_STAGE);
    }

    #[test]
    fn the_seats_follow_the_width_and_stay_few() {
        assert_eq!(Seating::for_width(0.0).rings, 1);
        assert_eq!(Seating::for_width(f32::NAN).rings, 1);
        assert_eq!(Seating::for_width(-5.0).rings, 1);
        assert_eq!(Seating::for_width(f32::INFINITY).rings, 1);
        assert_eq!(Seating::for_width(1e9).rings, MAX_RINGS);
        let wide = Seating::for_width(800.0);
        assert_eq!((wide.disc, wide.rings), (40.0, 4));
        // The first two sit either side of the middle, level with the fire.
        assert_eq!(wide.place(0, 800.0), (300.0, 70.0));
        assert_eq!(wide.place(1, 800.0), (500.0, 70.0));
        // The next pair above, leaning in.
        assert_eq!(wide.place(2, 800.0), (310.0, 0.0));
    }

    #[test]
    fn the_fire_has_five_lines_of_nine_and_moves_only_while_burning() {
        for fire in [Fire::Embers, Fire::Low, Fire::High] {
            for frame in [0, 1, 2, 3, usize::MAX] {
                let art = fire.art(frame);
                let lines: Vec<&str> = art.lines().collect();
                assert_eq!(lines.len(), 5);
                assert!(lines.iter().all(|l| l.chars().count() == 9), "{art}");
            }
        }
        assert_eq!(Fire::Embers.period(), None);
        assert!(Fire::High.period() < Fire::Low.period());
    }

    #[test]
    fn the_pointer_is_hidden_on_a_screen_that_fills_the_screen_once_it_rests() {
        assert_eq!(tile_cursor(true, false), Cursor::Hidden);
        // Moving, or not on the full screen: the pointer is there.
        assert_eq!(tile_cursor(true, true), Cursor::Default);
        assert_eq!(tile_cursor(false, false), Cursor::Default);
        assert_eq!(tile_cursor(false, true), Cursor::Default);
    }
}

/// A slider's volume as it is kept: from nothing to twice, in steps of 5 %
/// (`step="5"` of the web's range), and 100 % where it is no number.
pub(super) fn stepped_volume(volume: f32) -> f32 {
    if volume.is_finite() {
        (volume.clamp(0.0, 2.0) * 20.0).round() / 20.0
    } else {
        1.0
    }
}

#[cfg(test)]
mod volume_tests {
    use super::stepped_volume;

    #[test]
    fn a_screens_volume_is_a_step_of_five_between_nothing_and_twice() {
        assert_eq!(stepped_volume(0.0), 0.0);
        assert_eq!(stepped_volume(1.0), 1.0);
        assert_eq!(stepped_volume(2.0), 2.0);
        assert_eq!(stepped_volume(3.0), 2.0);
        assert_eq!(stepped_volume(-1.0), 0.0);
        assert_eq!(stepped_volume(0.52), 0.5);
        assert_eq!(stepped_volume(0.98), 1.0);
        assert_eq!(stepped_volume(f32::NAN), 1.0);
        assert_eq!(stepped_volume(f32::INFINITY), 1.0);
    }
}
