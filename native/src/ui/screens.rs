//! The screens being watched (`ScreenStage.svelte`, `ScreenTile.svelte`):
//! over the messages, on black, one large or several beside each other,
//! each with who it is, who watches, and ways to make it large, to fill the
//! screen and to stop.
//!
//! The pictures are the stage's (`crate::stage`): Rune draws the newest of
//! each by itself whenever one is set, so nothing here looks for them.

use rune::{Cursor, Cx, El, SurfaceFit, col, el, row};

use super::i18n::{t, tp};
use super::icons::icon;
use super::parts::{self, Named, small};
use super::theme::*;
use super::{Client, cut, isolated};
use crate::net::Cmd;

impl Client {
    pub(super) fn stage_view(&self, cx: &mut Cx<Client>) -> Option<El> {
        if self.watching.is_empty() {
            return None;
        }
        let users: Vec<String> = match &self.stage_focus {
            Some(user) if self.watching.contains(user) => vec![user.clone()],
            _ => self.watching.clone(),
        };
        let several = self.watching.len() > 1;
        // `.stage`: the tiles, with the channel's margins.
        let mut tiles = row().h(STAGE).w_full().px(S5).pb(S2).gap(S2);
        for user in users {
            tiles = tiles.child(self.tile(&user, several, cx));
        }
        Some(tiles)
    }

    fn tile(&self, user: &str, several: bool, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let state = self.voice_server_state();
        let name = state.map(|s| cut(&s.name_of(user), 64)).unwrap_or_default();
        // What the share is called, if its sharer said: words of theirs, as
        // text, in the sentence the web client puts them into.
        let caption = state
            .and_then(|s| s.voice.get(user))
            .and_then(|v| v.title.as_deref())
            .map(|title| {
                tp(
                    "voice.title.showing",
                    &[("name", &name), ("title", &isolated(&cut(title, 64)))],
                )
            });
        let viewers: Vec<String> = state
            .and_then(|s| s.voice.get(user).map(|v| (s, v)))
            .map(|(s, v)| {
                v.viewers
                    .iter()
                    .take(50)
                    .map(|w| cut(&s.name_of(w), 32))
                    .collect()
            })
            .unwrap_or_default();
        let viewers_tip = if viewers.is_empty() {
            t("people.viewers.none")
        } else {
            tp("people.viewers.watching", &[("names", &viewers.join(", "))])
        };
        let screen = match self.stage.newest(user) {
            // The largest box of the picture's shape that the tile has room for.
            Some((pixels, w, h)) => el()
                .aspect_fit(w.max(1) as f32 / h.max(1) as f32)
                .pixels_fit(&pixels, SurfaceFit::Fit),
            None => small(t("voice.tile.waiting"), th.on_media).opacity(0.7),
        };
        let focused = self.stage_focus.as_deref() == Some(user);
        let sound = self
            .screen_sound
            .contains(user)
            .then(|| self.sound_controls(user, &name, cx));
        let (u1, u2) = (user.to_owned(), user.to_owned());
        let badge = |key: String| {
            row()
                .key(key)
                .px(S2)
                .py(S1)
                .radius(RADIUS_S)
                .fill(th.media_scrim)
        };
        let mut buttons = row().pin(None, Some(S3), Some(S3), None).gap(S1);
        if several || focused {
            buttons = buttons.child(
                parts::icon_btn_c(format!("focus-{user}"), "tiles", th.on_media, th)
                    .fill(th.media_scrim)
                    .named(if focused {
                        t("voice.tile.allFull")
                    } else {
                        t("voice.preview.open")
                    })
                    .on_press(move |s: &mut Client| {
                        s.stage_focus = if s.stage_focus.as_deref() == Some(u1.as_str()) {
                            None
                        } else {
                            Some(u1.clone())
                        };
                    }),
            );
        }
        buttons = buttons
            .child(
                parts::icon_btn_c(format!("full-{user}"), "expand", th.on_media, th)
                    .fill(th.media_scrim)
                    .named(t("voice.tile.fullScreen"))
                    .on_press_tx(|_: &mut Client, tx| tx.toggle_full_screen()),
            )
            .child(
                parts::icon_btn_c(format!("stop-{user}"), "x", th.on_media, th)
                    .fill(th.media_scrim)
                    .named(tp("voice.tile.stopWatchingLabel", &[("name", &name)]))
                    .on_press(move |s: &mut Client| s.toggle_watch(Some(u2.clone()))),
            );
        el().grow(1.0)
            .min_w(0.0)
            .radius(RADIUS)
            .clip_rounded(RADIUS)
            .fill(th.media)
            .center()
            .child(screen)
            .child(
                el().pin(Some(S3), None, None, Some(S3))
                    .child(match caption {
                        // Cut where it would run over the picture, whole on hover.
                        Some(caption) => badge(format!("name-{user}"))
                            .help(caption.clone())
                            .child(small(caption, th.on_media).truncate().max_w(360.0)),
                        None => badge(format!("name-{user}")).child(small(name, th.on_media)),
                    }),
            )
            .children(sound.map(|s| el().pin(None, None, Some(S3), Some(S3)).child(s)))
            .child(
                el().pin(Some(S3), Some(S3), None, None).child(
                    badge(format!("viewers-{user}"))
                        .center_y()
                        .gap(S1)
                        .help(viewers_tip)
                        .child(icon("eye", 14.0, th.on_media))
                        .child(small(viewers.len().to_string(), th.on_media)),
                ),
            )
            .child(buttons)
    }

    /// The volume of a screen's sound, and muting it (`ScreenTile.svelte`).
    fn sound_controls(&self, user: &str, name: &str, _cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let volume = self.prefs.screen_volumes.get(user).copied().unwrap_or(1.0);
        let muted = self.screen_muted.contains(user);
        let mut controls = row()
            .center_y()
            .gap(S1)
            .px(S1)
            .radius(RADIUS_S)
            .fill(th.media_scrim);
        let u = user.to_owned();
        controls = controls.child(
            parts::icon_btn_c(
                format!("smute-{user}"),
                "speaker",
                if muted { th.danger } else { th.on_media },
                th,
            )
            .named(if muted {
                tp("voice.tile.unmuteLabel", &[("name", name)])
            } else {
                tp("voice.tile.muteLabel", &[("name", name)])
            })
            .on_press(move |s: &mut Client| {
                let muted = !s.screen_muted.remove(&u);
                if muted {
                    s.screen_muted.insert(u.clone());
                }
                let volume = s.prefs.screen_volumes.get(&u).copied().unwrap_or(1.0);
                s.send(Cmd::SetScreenVolume {
                    user: u.clone(),
                    volume: if muted { 0.0 } else { volume },
                });
            }),
        );
        for (label, delta) in [("−", -0.1f32), ("+", 0.1)] {
            let u = user.to_owned();
            controls = controls.child(
                row()
                    .key(format!("svol{label}-{user}"))
                    .px(S2)
                    .cursor(Cursor::Pointer)
                    .help(tp("voice.tile.volume", &[("name", name)]))
                    .child(small(label, th.on_media))
                    .on_press(move |s: &mut Client| {
                        let v = (s.prefs.screen_volumes.get(&u).copied().unwrap_or(1.0) + delta)
                            .clamp(0.0, 1.0);
                        let v = (v * 10.0).round() / 10.0;
                        if s.prefs.screen_volumes.len() < 512
                            || s.prefs.screen_volumes.contains_key(&u)
                        {
                            s.prefs.screen_volumes.insert(u.clone(), v);
                        }
                        s.save_prefs();
                        s.screen_muted.remove(&u);
                        s.send(Cmd::SetScreenVolume {
                            user: u.clone(),
                            volume: v,
                        });
                    }),
            );
            if delta < 0.0 {
                controls = controls.child(small(
                    format!("{} %", (volume * 100.0).round() as i32),
                    th.on_media,
                ));
            }
        }
        controls
    }

    /// One's own share, small, in the voice panel.
    pub(super) fn own_preview(&self, _cx: &mut Cx<Client>) -> Option<El> {
        let (pixels, w, h) = self.stage.newest(crate::net::OWN_SCREEN)?;
        let th = &self.th;
        let width = 216.0;
        let height = (width * h as f32 / (w as f32).max(1.0)).min(160.0);
        Some(
            col()
                .key("own-preview")
                .radius(RADIUS_S)
                .clip_rounded(RADIUS_S)
                .fill(th.media)
                .help(t("voice.preview.title"))
                .child(
                    el().size(width, height)
                        .pixels_fit(&pixels, SurfaceFit::Fit),
                ),
        )
    }
}
