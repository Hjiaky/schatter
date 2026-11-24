//! The screens being watched (`ScreenStage.svelte`, `ScreenTile.svelte`):
//! over the messages, on black, one large or several beside each other,
//! each with who it is, who watches, and ways to make it large, to fill the
//! screen and to stop.

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Context, ImageSource, IntoElement, SharedString, Window, div, img, prelude::*, px,
};

use super::i18n::{t, tp};
use super::icons::icon;
use super::parts::{self, tip};
use super::theme::*;
use super::{Client, cut};

impl Client {
    /// Before a frame is drawn: the newest picture of each watched screen,
    /// and the pictures they replaced out of GPUI's atlas.
    pub(super) fn screens_frame(&mut self, window: &mut Window) {
        let own = crate::net::OWN_SCREEN;
        let mut wanted = self.watching.clone();
        if self.voice.sharing {
            wanted.push(own.to_owned());
        }
        for user in &wanted {
            let newest = self.stage.newest(user);
            let changed = match (&newest, self.shown.get(user)) {
                (Some((new, ..)), Some((old, ..))) => new.id != old.id,
                (None, None) => false,
                _ => true,
            };
            if changed {
                let old = match newest {
                    Some(picture) => self.shown.insert(user.clone(), picture),
                    None => self.shown.remove(user),
                };
                if let Some((old, ..)) = old {
                    self.retired.push_back((old, 0, Instant::now()));
                }
            }
        }
        let gone: Vec<String> = self
            .shown
            .keys()
            .filter(|u| !wanted.contains(u))
            .cloned()
            .collect();
        for user in gone {
            if let Some((old, ..)) = self.shown.remove(&user) {
                self.retired.push_back((old, 0, Instant::now()));
            }
        }
        if !wanted.is_empty() {
            // Pictures come without telling the window: look again soon.
            window.request_animation_frame();
        }
        // A picture that was replaced is taken out of GPUI's atlas, or it
        // would stay there for good; but not at once. GPUI 0.2.2 panics
        // when a picture is removed before the frame that uploaded it has
        // reached the graphics card, which a frame that is drawn and not
        // presented leaves open. A few frames and a moment later it has.
        for (_, frames, _) in &mut self.retired {
            *frames = frames.saturating_add(1);
        }
        while self.retired.front().is_some_and(|(_, frames, since)| {
            *frames > 3 && since.elapsed() > Duration::from_millis(200)
        }) {
            if let Some((old, ..)) = self.retired.pop_front() {
                let _ = window.drop_image(old);
            }
        }
        if !self.retired.is_empty() {
            window.request_animation_frame();
        }
    }

    pub(super) fn stage_view(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.watching.is_empty() {
            return None;
        }
        let th = theme(cx).clone();
        let users: Vec<String> = match &self.stage_focus {
            Some(user) if self.watching.contains(user) => vec![user.clone()],
            _ => self.watching.clone(),
        };
        let several = self.watching.len() > 1;
        let mut tiles = div().size_full().flex().gap(S2);
        for user in users {
            tiles = tiles.child(self.tile(&user, several, cx));
        }
        Some(
            div()
                .flex_none()
                .h(px(480.))
                .w_full()
                .bg(th.surface_rail)
                .p(S3)
                .child(tiles)
                .into_any_element(),
        )
    }

    fn tile(&mut self, user: &str, several: bool, cx: &mut Context<Self>) -> AnyElement {
        let th = theme(cx).clone();
        let state = self.voice_server_state();
        let name = state.map(|s| cut(&s.name_of(user), 64)).unwrap_or_default();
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
        let screen: AnyElement = match self.shown.get(user) {
            Some((image, ..)) => img(ImageSource::Render(image.clone()))
                .size_full()
                .object_fit(gpui::ObjectFit::Contain)
                .into_any_element(),
            None => div()
                .text_color(th.on_media)
                .opacity(0.7)
                .child(t("voice.tile.waiting"))
                .into_any_element(),
        };
        let focused = self.stage_focus.as_deref() == Some(user);
        let (u1, u2) = (user.to_owned(), user.to_owned());
        let (scrim, on_media) = (th.media_scrim, th.on_media);
        let badge = move |id: String| {
            div()
                .id(SharedString::from(id))
                .px(S2)
                .py(S1)
                .rounded(RADIUS_S)
                .bg(scrim)
                .text_color(on_media)
                .text_size(FS_S)
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .rounded(RADIUS)
            .overflow_hidden()
            .bg(th.media)
            .flex()
            .items_center()
            .justify_center()
            .child(screen)
            .child(
                div()
                    .absolute()
                    .left(S3)
                    .bottom(S3)
                    .child(badge(format!("name-{user}")).child(SharedString::from(name.clone()))),
            )
            .child(
                div().absolute().left(S3).top(S3).child(
                    badge(format!("viewers-{user}"))
                        .flex()
                        .items_center()
                        .gap(S1)
                        .tooltip(tip(viewers_tip))
                        .child(icon("eye", px(14.), th.on_media))
                        .child(SharedString::from(viewers.len().to_string())),
                ),
            )
            .child(
                div()
                    .absolute()
                    .right(S3)
                    .top(S3)
                    .flex()
                    .gap(S1)
                    .when(several || focused, |d| {
                        d.child(
                            parts::icon_btn_c(
                                SharedString::from(format!("focus-{user}")),
                                "tiles",
                                th.on_media,
                                cx,
                            )
                            .bg(th.media_scrim)
                            .tooltip(tip(if focused {
                                t("voice.tile.allFull")
                            } else {
                                t("voice.preview.open")
                            }))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.stage_focus =
                                        if this.stage_focus.as_deref() == Some(u1.as_str()) {
                                            None
                                        } else {
                                            Some(u1.clone())
                                        };
                                    cx.notify();
                                },
                            )),
                        )
                    })
                    .child(
                        parts::icon_btn_c(
                            SharedString::from(format!("full-{user}")),
                            "expand",
                            th.on_media,
                            cx,
                        )
                        .bg(th.media_scrim)
                        .tooltip(tip(t("voice.tile.fullScreen")))
                        .on_click(cx.listener(|_, _, window, _| window.toggle_fullscreen())),
                    )
                    .child(
                        parts::icon_btn_c(
                            SharedString::from(format!("stop-{user}")),
                            "x",
                            th.on_media,
                            cx,
                        )
                        .bg(th.media_scrim)
                        .tooltip(tip(tp("voice.tile.stopWatchingLabel", &[("name", &name)])))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_watch(Some(u2.clone()));
                            cx.notify();
                        })),
                    ),
            )
            .into_any_element()
    }

    /// One's own share, small, in the voice panel.
    pub(super) fn own_preview(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (image, w, h) = self.shown.get(crate::net::OWN_SCREEN)?.clone();
        let th = theme(cx).clone();
        let width = 216.0;
        let height = (width * h as f32 / (w as f32).max(1.0)).min(160.0);
        Some(
            div()
                .id("own-preview")
                .rounded(RADIUS_S)
                .overflow_hidden()
                .bg(th.media)
                .tooltip(tip(t("voice.preview.title")))
                .child(
                    img(ImageSource::Render(image))
                        .w(px(width))
                        .h(px(height))
                        .object_fit(gpui::ObjectFit::Contain),
                )
                .into_any_element(),
        )
    }
}
