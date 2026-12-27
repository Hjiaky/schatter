//! Cameras (`CameraTile.svelte`, `CameraDialog.svelte`,
//! `CameraSettings.svelte`): everyone whose camera is on, as a still or live,
//! under the screens or in their place; one's own, a mirror; the question
//! before it goes on; and its page in the settings.
//!
//! The live pictures are the stage's, like those of the screens, and the
//! stills lie there too (`crate::stage`).

use rune::{Cursor, Cx, El, ImageFilter, SurfaceFit, Tx, col, el, row};

use super::i18n::{t, tp};
use super::icons::icon;
use super::parts::{self, Kind, Named, Reach, small};
use super::theme::*;
use super::{Client, Dialog, MAX_WATCHED, cut};
use crate::net::{CameraCmd, CameraOptions, Cmd, OWN_CAMERA, camera_key};

/// Width over height of a tile, as of the pictures cameras give.
const WIDE: f32 = 16.0 / 9.0;
/// A small tile, 16:9.
const SMALL: (f32, f32) = (160.0, 90.0);
/// Tiles that are drawn at most: a server lists no more people in a call.
const MAX_TILES: usize = 50;

/// The question whether the camera goes on: whether the list of cameras is
/// open in it.
#[derive(Default)]
pub struct CameraAsk {
    choosing: bool,
}

/// How many stand beside each other: as square as the many come, 1, 2, 2×2,
/// 3×2, 3×3 (`ScreenStage.svelte`).
pub(super) fn columns(n: usize) -> usize {
    (1..).find(|c| c * c >= n).unwrap_or(1)
}

/// A picture as large as its tile has room for. One of the tile's own shape
/// fills it: a tile lies between the window's pixels, and what is fitted
/// into it would leave a line of black at one side.
fn in_tile(place: El, pixels: &rune::Pixels, w: u32, h: u32) -> El {
    let ratio = w.max(1) as f32 / h.max(1) as f32;
    if (ratio / WIDE - 1.0).abs() < 0.02 {
        place.w_full().h_full().pixels_fit(pixels, SurfaceFit::Fill)
    } else {
        place.aspect_fit(ratio).pixels_fit(pixels, SurfaceFit::Fit)
    }
}

impl Client {
    pub(super) fn send_camera(&self, cmd: CameraCmd) {
        self.send(Cmd::Camera(cmd));
    }

    /// Whether the server of the call has cameras, and this person may show
    /// theirs to it at all: a guest is not offered to.
    pub(super) fn has_camera(&self) -> bool {
        let server = self.voice.server.as_deref();
        server
            .and_then(|key| self.server(key))
            .is_some_and(|s| s.has("camera") && !s.is_guest())
    }

    pub(super) fn camera_options(&self) -> CameraOptions {
        let p = &self.prefs;
        CameraOptions {
            device: p.camera_device.clone(),
            height: p.camera_res.parse().unwrap_or(720),
            fps: p.camera_fps,
            gpu: p.screen_gpu,
        }
    }

    /// The button: off when it is on; else its picture first, or at once
    /// where that was switched off.
    pub(super) fn toggle_camera(&mut self, tx: &mut Tx) {
        if self.voice.camera {
            self.send_camera(CameraCmd::Show(false));
            return;
        }
        if !self.voice.connected || !self.has_camera() || !self.may_share() {
            return;
        }
        self.camera_trouble = None;
        if self.prefs.camera_preview {
            self.send_camera(CameraCmd::List);
            self.open(Dialog::Camera(CameraAsk::default()), tx);
        } else {
            self.send_camera(CameraCmd::Options(self.camera_options()));
            self.send_camera(CameraCmd::Show(true));
        }
    }

    fn camera_go(&mut self, tx: &mut Tx) {
        // Told first: that it is looked at no more, which follows from the
        // question closing, then leaves it on.
        self.send_camera(CameraCmd::Show(true));
        self.close(tx);
    }

    /// Whether the camera is looked at just now, in the question or in the
    /// settings: turned on and off for it as that begins and ends, however
    /// it ends.
    pub(super) fn camera_look_follows(&mut self) {
        let looks = match &self.dialog {
            Some(Dialog::Camera(_)) => true,
            Some(Dialog::Settings(d)) => d.tab == super::settings::Tab::Camera && self.camera_shown,
            _ => false,
        };
        if !looks {
            self.camera_shown = false;
        }
        if looks != self.camera_looks {
            self.camera_looks = looks;
            if looks {
                self.camera_trouble = None;
                self.send_camera(CameraCmd::Options(self.camera_options()));
            }
            // One that others see stays on: the net thread knows.
            self.send_camera(CameraCmd::Look(looks));
        }
    }

    pub(super) fn camera_changed(&mut self) {
        self.save_prefs();
        self.camera_trouble = None;
        self.send_camera(CameraCmd::Options(self.camera_options()));
        if self.camera_looks {
            self.send_camera(CameraCmd::Look(true));
        }
    }

    /// Watches a camera live, or goes back to its still.
    pub(super) fn toggle_camera_watch(&mut self, user: &str) {
        if self.cameras.iter().any(|c| c == user) {
            self.unwatch_camera(user);
            return;
        }
        if !self.room_to_watch() {
            return;
        }
        self.cameras.push(user.to_owned());
        self.send_camera(CameraCmd::Watch {
            user: user.to_owned(),
            on: true,
        });
    }

    pub(super) fn unwatch_camera(&mut self, user: &str) {
        self.cameras.retain(|c| c != user);
        self.send_camera(CameraCmd::Watch {
            user: user.to_owned(),
            on: false,
        });
        self.drop_sizes();
        if self.stage_focus == Some(camera_key(user)) {
            self.stage_focus = None;
        }
    }

    /// Whether one more screen or camera can be watched; says so where not.
    /// Each is decoded on a thread of its own, and a server passes on so
    /// many.
    pub(super) fn room_to_watch(&mut self) -> bool {
        let server = self
            .voice_server_state()
            .map_or(0, |s| s.server.limits.watched);
        let most = if server == 0 {
            MAX_WATCHED
        } else {
            server.min(MAX_WATCHED)
        };
        if self.watching.len() + self.cameras.len() < most {
            return true;
        }
        self.say_notice(tp("voice.camera.most", &[("n", &most.to_string())]));
        false
    }

    /// The server would not let us watch the camera or the screen of
    /// `user`. Where it lists us as watching all the same, it was another
    /// size that it would not hear of just now.
    pub(super) fn watch_refused(&mut self, user: &str) {
        let (mut camera, mut screen) = (false, false);
        if let Some(state) = self.voice_server_state()
            && let Some(v) = state.voice.get(user)
        {
            camera = v.camera_viewers.contains(&state.me.id);
            screen = v.viewers.contains(&state.me.id);
        }
        // Also for the net thread, which would ask for another size of it
        // later on, and so watch it with nobody looking.
        if !camera && self.cameras.iter().any(|c| c == user) {
            self.unwatch_camera(user);
        }
        let sizes = self
            .voice_server_state()
            .is_some_and(|s| s.server.has("simulcast"));
        if !screen && sizes && self.watching.iter().any(|w| w == user) {
            self.toggle_watch(Some(user.to_owned()));
        }
    }

    /// Whose cameras are on in the call, oneself first.
    pub(super) fn camera_users(&self) -> Vec<String> {
        let (Some(channel), Some(state)) = (&self.voice.channel, self.voice_server_state()) else {
            return Vec::new();
        };
        let me = &state.me.id;
        let mut others: Vec<_> = state
            .voices_in(channel)
            .filter(|v| v.camera && v.user != *me)
            .take(MAX_TILES)
            .map(|v| (state.name_of(&v.user).to_lowercase(), v.user.clone()))
            .collect();
        others.sort();
        let own = self.voice.camera.then(|| me.clone());
        own.into_iter()
            .chain(others.into_iter().map(|(_, user)| user))
            .collect()
    }

    /// The cameras of the stage: those that stand large (live, where no
    /// screen is there), and the small ones under it, one's own first and
    /// then the live ones.
    pub(super) fn cameras_placed(&self, screens: bool) -> (Vec<String>, Vec<String>) {
        let me = self.me_on(self.voice.server.as_deref().unwrap_or_default());
        let live = |user: &String| self.cameras.contains(user);
        let (large, mut small): (Vec<String>, Vec<String>) = self
            .camera_users()
            .into_iter()
            .partition(|user| !screens && live(user));
        small.sort_by_key(|user| {
            if *user == me {
                0
            } else {
                2 - u8::from(live(user))
            }
        });
        (large, small)
    }

    /// The large ones, in rows of tiles that are 16:9 like the pictures in
    /// them. Together they are no higher than a screen would be
    /// (`--tile-max`), and as high as their width asks for where that is
    /// less; filling the window, each has its share of it.
    pub(super) fn cameras_large(&self, users: &[String]) -> El {
        let full = self.stage_full;
        let across = columns(users.len()).max(1);
        let down = users.len().div_ceil(across).max(1) as f32;
        let most = (STAGE - S2 * (down - 1.0)) / down * WIDE;
        let mut rows = col().w_full().gap(S2);
        if full {
            rows = rows.grow(1.0).min_h(0.0);
        }
        for users in users.chunks(across) {
            let mut tiles = row().w_full().gap(S2);
            if full {
                tiles = tiles.grow(1.0).min_h(0.0);
            }
            let place = |place: El| {
                let place = place.grow(1.0).min_w(0.0);
                if full { place } else { place.max_w(most) }
            };
            for user in users {
                let tile = self.camera_tile(user, true);
                tiles = tiles.child(if full {
                    place(tile)
                } else {
                    place(col().child(tile.w_full().aspect_ratio(WIDE)))
                });
            }
            // A row that is not full has tiles as wide as the others.
            for _ in users.len()..across {
                tiles = tiles.child(place(el()));
            }
            rows = rows.child(tiles);
        }
        rows
    }

    /// The small ones, in one row that scrolls.
    pub(super) fn cameras_small(&self, users: &[String]) -> El {
        let tiles = users.iter().map(|user| self.camera_tile(user, false));
        col()
            .key("cameras-small")
            .w_full()
            .h(SMALL.1)
            .scroll_x()
            .child(row().gap(S2).children(tiles))
    }

    fn camera_tile(&self, user: &str, large: bool) -> El {
        let th = &self.th;
        let server = self.voice.server.clone().unwrap_or_default();
        let state = self.voice_server_state();
        let me = state.is_some_and(|s| s.me.id == user);
        let name = state.map(|s| cut(&s.name_of(user), 64)).unwrap_or_default();
        let live = !me && self.cameras.iter().any(|c| c == user);
        let muted = state.is_some_and(|s| s.voice.get(user).is_some_and(|v| v.muted));
        let speaking = self.speaks(user, muted);
        let key = if me {
            OWN_CAMERA.to_owned()
        } else {
            camera_key(user)
        };
        let moving = self.stage.newest(&key).filter(|_| me || live);
        let picture = match (moving, self.stage.still(user)) {
            (Some((pixels, w, h)), _) => {
                self.stage.in_view(&key);
                let filter = if self.stage.at_drawn_size(&key) {
                    ImageFilter::Nearest
                } else {
                    ImageFilter::Linear
                };
                let drawn = key.clone();
                let of = user.to_owned();
                // Another element than the still in its place, so that it is
                // told where it lies, as large as that may be.
                let live = el().key(format!("camera-live-{user}"));
                in_tile(live, &pixels, w, h)
                    .image_filter(filter)
                    .on_layout_tx(move |s: &mut Client, rect: [f32; 4], tx| {
                        let scale = tx.scale();
                        s.stage.drawn_at(&drawn, rect[2] * scale, rect[3] * scale);
                        s.trace(|| {
                            format!(
                                "camera-tile {} {:.0},{:.0} {:.0}x{:.0} live",
                                super::cut_id(&of),
                                rect[0],
                                rect[1],
                                rect[2],
                                rect[3]
                            )
                        });
                    })
            }
            (None, Some((pixels, w, h))) => {
                let of = user.to_owned();
                in_tile(el().key(format!("camera-still-{user}")), &pixels, w, h)
                    .image_filter(ImageFilter::Linear)
                    .on_layout(move |s: &mut Client, rect: [f32; 4]| {
                        s.trace(|| {
                            format!(
                                "camera-tile {} {:.0},{:.0} {:.0}x{:.0} still",
                                super::cut_id(&of),
                                rect[0],
                                rect[1],
                                rect[2],
                                rect[3]
                            )
                        });
                    })
            }
            (None, None) => parts::avatar(
                parts::Face {
                    user,
                    name: &name,
                    picture: self.face(&server, user),
                    size: if large { 66.0 } else { 40.0 },
                    online: true,
                    speaking: false,
                    bot: self.is_bot(&server, user),
                },
                th,
            ),
        };
        let words = if me {
            t("voice.camera.you")
        } else {
            name.clone()
        };
        let label = row()
            .pin(Some(0.0), None, Some(0.0), Some(0.0))
            .center_y()
            .justify_between()
            .gap(S1)
            .px(S2)
            .py(S1)
            .fill(th.media_scrim)
            .child(small(words, th.on_media).truncate().min_w(0.0))
            .child(if live {
                row()
                    .px(S1)
                    .radius(4.0)
                    .fill(th.danger)
                    .child(small(t("voice.camera.live"), th.on_danger))
            } else {
                icon("camera", 14.0, th.on_media)
            });
        let radius = if large { RADIUS } else { RADIUS_S };
        let mut tile = el()
            .key(format!("camera-tile-{user}"))
            .radius(radius)
            .clip_rounded(radius)
            .fill(th.media)
            .center()
            .hover_group()
            .child(picture)
            .child(label);
        if !large {
            tile = tile.size(SMALL.0, SMALL.1);
        }
        if me {
            // Who watches is for the one who is watched.
            let watchers = self.camera_viewers(user);
            tile = tile
                .children((!watchers.is_empty()).then(|| {
                    row()
                        .key("camera-viewers")
                        .pin(None, Some(S1), Some(S1), None)
                        .px(S2)
                        .radius(RADIUS_S)
                        .fill(th.media_scrim)
                        .center_y()
                        .gap(S1)
                        .help(tp(
                            "people.viewers.watching",
                            &[("names", &watchers.join(", "))],
                        ))
                        .child(icon("eye", 14.0, th.on_media))
                        .child(small(watchers.len().to_string(), th.on_media))
                }))
                .child(
                    parts::icon_btn_c("camera-tile-off", "x", th.on_media, th)
                        .pin(Some(S1), Some(S1), None, None)
                        .size(H_SMALL, H_SMALL)
                        .fill(th.media_scrim)
                        // While the tile is pointed at, as on the web.
                        .group_opacity(0.0, 1.0)
                        .named(t("voice.camera.off"))
                        .on_press(|s: &mut Client| s.send_camera(CameraCmd::Show(false))),
                );
        } else {
            let u = user.to_owned();
            tile = tile
                .reachable()
                .checked(live)
                .cursor(Cursor::Pointer)
                .label(tp(
                    if live {
                        "voice.camera.stop"
                    } else {
                        "voice.camera.watch"
                    },
                    &[("name", &name)],
                ))
                .help(t(if live {
                    "voice.camera.stopTip"
                } else {
                    "voice.camera.watchTip"
                }))
                .on_press(move |s: &mut Client| s.toggle_camera_watch(&u));
            if large {
                let focus = camera_key(user);
                let full = self.stage_full;
                let size = self.size_button(&focus, &name).map(|button| {
                    button
                        .pin(Some(S1 * 2.0 + H_SMALL), Some(S1), None, None)
                        .size(H_SMALL, H_SMALL)
                        .group_opacity(0.0, 1.0)
                });
                let note = super::sizes::note(self.size_seen(&focus), &focus, &name, th);
                let note = note.filter(|_| live);
                tile = tile.children(size).children(
                    note.map(|note| el().pin(None, Some(S1), Some(S1), None).child(note)),
                );
                tile = tile.child(
                    parts::icon_btn_c(format!("camera-full-{user}"), "expand", th.on_media, th)
                        .pin(Some(S1), Some(S1), None, None)
                        .size(H_SMALL, H_SMALL)
                        .fill(th.media_scrim)
                        // While the tile is pointed at, as on the web.
                        .group_opacity(0.0, 1.0)
                        .named(t(if full {
                            "voice.tile.leaveFull"
                        } else {
                            "voice.tile.fullScreen"
                        }))
                        .on_press_tx(move |s: &mut Client, tx| {
                            let on = !s.stage_full;
                            s.fill_screen(Some(focus.clone()), on, tx);
                        }),
                );
            }
        }
        // Who speaks is ringed, over the picture, which fills the tile to
        // its edge.
        if speaking {
            tile = tile.child(
                el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .radius(radius)
                    .border(2.0, th.live),
            );
        }
        tile
    }

    fn camera_viewers(&self, user: &str) -> Vec<String> {
        self.voice_server_state()
            .and_then(|s| s.voice.get(user).map(|v| (s, v)))
            .map(|(s, v)| {
                let viewers = v.camera_viewers.iter().take(50);
                viewers.map(|w| cut(&s.name_of(w), 32)).collect()
            })
            .unwrap_or_default()
    }

    /// The camera's button in the voice panel: in the red of what others
    /// see and hear for as long as it is lit, unlike the switches beside it.
    pub(super) fn camera_button(&self) -> Option<El> {
        if !self.has_camera() {
            return None;
        }
        let th = &self.th;
        let on = self.voice.camera;
        let may = self.may_share();
        let button = parts::icon_btn_c(
            "camera",
            "camera",
            if on { th.on_danger } else { th.text_3 },
            th,
        )
        .named(t(if on {
            "sidebar.voice.cameraStop"
        } else if may {
            "sidebar.voice.camera"
        } else {
            "sidebar.voice.noCamera"
        }))
        .checked(on);
        Some(if on {
            button
                .fill(th.danger)
                .hover_fill(th.danger)
                .on_press_tx(|s: &mut Client, tx| s.toggle_camera(tx))
        } else if !self.voice.connected || !may {
            button.disabled(true).opacity(0.5).cursor(Cursor::Default)
        } else {
            button.on_press_tx(|s: &mut Client, tx| s.toggle_camera(tx))
        })
    }

    /// What the camera shows us, or why it shows nothing.
    fn camera_looked_at(&self, note: bool) -> El {
        let th = &self.th;
        let inside = match (self.stage.newest(OWN_CAMERA), &self.camera_trouble) {
            (_, Some(why)) => small(why.clone(), th.on_media)
                .wrap()
                .role("alert")
                .key("camera-trouble"),
            (Some((pixels, w, h)), None) => el()
                .key("camera-look-picture")
                .aspect_fit(w.max(1) as f32 / h.max(1) as f32)
                .pixels_fit(&pixels, SurfaceFit::Fit)
                .image_filter(ImageFilter::Linear),
            (None, None) => small(t("voice.camera.waiting"), th.on_media).opacity(0.7),
        };
        // As wide as the dialog, 16:9.
        let there = self.camera_trouble.is_none() && self.stage.newest(OWN_CAMERA).is_some();
        self.stage.in_view(OWN_CAMERA);
        el().key("camera-look")
            .w_full()
            .h(206.0)
            .radius(RADIUS_S)
            .clip_rounded(RADIUS_S)
            .fill(th.media)
            .center()
            .child(inside)
            .children((note && there).then(|| {
                el().pin(Some(S2), None, None, Some(S2))
                    .px(S2)
                    .radius(RADIUS_S)
                    .fill(th.media_scrim)
                    .child(small(t("voice.camera.notYet"), th.on_media))
            }))
    }

    fn camera_names(&self) -> Vec<(String, String)> {
        std::iter::once((String::new(), t("settings.voice.systemDefault")))
            .chain(self.camera_list.iter().enumerate().map(|(i, c)| {
                let name = if c.name.is_empty() {
                    tp("settings.camera.deviceN", &[("n", &(i + 1).to_string())])
                } else {
                    cut(&c.name, 60)
                };
                (c.id.clone(), name)
            }))
            .collect()
    }

    pub(super) fn camera_view(&self, d: &CameraAsk, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let names = self.camera_names();
        let chosen = &self.prefs.camera_device;
        let label = names
            .iter()
            .find(|(id, _)| id == chosen)
            .map_or_else(|| cut(chosen, 60), |(_, name)| name.clone());
        let select = parts::select("dlg-camera-device", label, th).on_press(|s: &mut Client| {
            if let Some(Dialog::Camera(d)) = &mut s.dialog {
                d.choosing = true;
            }
        });
        fn chosen_now(s: &mut Client) {
            if let Some(Dialog::Camera(d)) = &mut s.dialog {
                d.choosing = false;
            }
        }
        let list = d.choosing.then(|| {
            let options = names
                .into_iter()
                .enumerate()
                .map(|(i, (id, name))| {
                    let picked = id == *chosen;
                    parts::select_option(format!("dlg-camera-device-{i}"), name, picked, th)
                        .on_press(move |s: &mut Client| {
                            chosen_now(s);
                            s.prefs.camera_device = id.clone();
                            s.camera_changed();
                        })
                })
                .collect();
            parts::select_list("dlg-camera-device", options, th).modal(true, chosen_now)
        });
        let ready = self.camera_trouble.is_none() && self.stage.newest(OWN_CAMERA).is_some();
        let go = parts::btn("dlg-camera-go", t("voice.camera.go"), Kind::Primary, th);
        col()
            .gap(S4)
            .child(self.title(t("voice.camera.title"), cx))
            .child(self.camera_looked_at(true))
            .child(parts::field(t("settings.camera.device"), select, th))
            .child(parts::hint(t("voice.camera.stills"), th).key("dlg-camera-stills"))
            .child(
                row()
                    .justify_end()
                    .gap(S2)
                    .child(
                        parts::btn("dlg-camera-cancel", t("common.cancel"), Kind::Quiet, th)
                            .on_press_tx(|s: &mut Client, tx| s.close(tx)),
                    )
                    .child(if ready {
                        go.on_press_tx(|s: &mut Client, tx| s.camera_go(tx))
                    } else {
                        go.disabled(true).opacity(0.5).cursor(Cursor::Default)
                    }),
            )
            .children(list)
    }

    /// Settings → Camera.
    pub(super) fn camera_tab(
        &self,
        d: &super::settings::SettingsDialog,
        list: &mut Option<El>,
        cx: &mut Cx<Client>,
    ) -> El {
        let th = &self.th;
        let p = &self.prefs;
        let device = self.setting_select(
            d,
            list,
            "set-camera",
            self.camera_names(),
            &p.camera_device,
            |s, id, _| {
                s.prefs.camera_device = id.into();
                s.camera_changed();
            },
        );
        let named = |values: &[&str], unit: &str| {
            let one = |v: &&str| ((*v).to_owned(), format!("{v}{unit}"));
            values.iter().map(one).collect::<Vec<_>>()
        };
        let res = self.setting_select(
            d,
            list,
            "set-camera-res",
            named(&["360", "720", "1080"], "p"),
            &p.camera_res,
            |s, v, _| {
                s.prefs.camera_res = v.into();
                s.camera_changed();
            },
        );
        let fps = self.setting_select(
            d,
            list,
            "set-camera-fps",
            named(&["15", "30"], " fps"),
            &p.camera_fps.to_string(),
            |s, v, _| {
                s.prefs.camera_fps = v.parse().unwrap_or(30);
                s.camera_changed();
            },
        );
        let passed = self
            .active_server()
            .and_then(|s| s.state.as_ref())
            .map_or(0, |st| st.server.limits.camera_kbit);
        let tenths = (self.camera_options().bitrate(passed) as f32 / 100_000.0).round() as u32;
        let field = |term: El, select: El| {
            parts::field_with(term.color(th.text_3), select)
                .grow(1.0)
                .min_w(0.0)
        };
        let shown = self.camera_shown || self.voice.camera;
        col()
            .gap(S3)
            .child(parts::field(t("settings.camera.device"), device, th))
            .child(
                row()
                    .gap(S4)
                    .child(field(
                        self.term(
                            "camera-res-term",
                            &t("settings.camera.res"),
                            t("settings.camera.resTip"),
                            FS_S,
                            cx,
                        ),
                        res,
                    ))
                    .child(field(
                        self.term(
                            "camera-fps-term",
                            &t("settings.camera.fps"),
                            t("settings.camera.fpsTip"),
                            FS_S,
                            cx,
                        ),
                        fps,
                    )),
            )
            .child(parts::hint(
                tp(
                    "settings.camera.upTo",
                    &[("mbit", &super::settings::tenths(tenths))],
                ),
                th,
            ))
            .children(
                (shown || self.camera_trouble.is_some()).then(|| self.camera_looked_at(false)),
            )
            .children((!self.voice.camera).then(|| {
                let label = t(if self.camera_shown {
                    "settings.camera.lookAway"
                } else {
                    "settings.camera.look"
                });
                row().child(
                    parts::btn("set-camera-look", label, Kind::Plain, th).on_press(
                        |s: &mut Client| {
                            s.camera_shown = !s.camera_shown;
                            s.camera_trouble = None;
                        },
                    ),
                )
            }))
            .child(
                parts::check(
                    "set-camera-ask",
                    t("settings.camera.ask"),
                    p.camera_preview,
                    th,
                )
                .on_press(|s: &mut Client| {
                    s.prefs.camera_preview = !s.prefs.camera_preview;
                    s.save_prefs();
                }),
            )
            .child(parts::hint(t("settings.camera.askHint"), th))
            .child(parts::hint(t("voice.camera.stills"), th))
    }
}

#[cfg(test)]
mod tests {
    use super::columns;

    #[test]
    fn many_stand_as_square_as_they_come() {
        let all: Vec<usize> = (1..=9).map(columns).collect();
        assert_eq!(all, [1, 2, 2, 2, 3, 3, 3, 3, 3]);
        assert_eq!(columns(0), 1);
    }
}
