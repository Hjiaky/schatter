//! The screen being watched (`ScreenStage.svelte`, `ScreenTile.svelte`):
//! over the messages, on black, with who it is, who watches, and a way to
//! stop.

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Context, ImageSource, IntoElement, SharedString, Window, div, img, prelude::*, px,
};

use super::i18n::{t, tp};
use super::parts::{self, tip};
use super::theme::*;
use super::{Client, cut};

impl Client {
    /// Before a frame is drawn: the newest picture of the watched screen,
    /// and the pictures it replaced out of GPUI's atlas.
    pub(super) fn screens_frame(&mut self, window: &mut Window) {
        if let Some(user) = &self.watching {
            let newest = self.stage.newest(user);
            let changed = match (&newest, &self.picture) {
                (Some((new, ..)), Some((old, ..))) => new.id != old.id,
                (None, None) => false,
                _ => true,
            };
            if changed && let Some((old, ..)) = std::mem::replace(&mut self.picture, newest) {
                self.retired.push_back((old, 0, Instant::now()));
            }
            // Pictures come without telling the window: look again soon.
            window.request_animation_frame();
        } else if let Some((old, ..)) = self.picture.take() {
            self.retired.push_back((old, 0, Instant::now()));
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
        let user = self.watching.clone()?;
        let th = theme(cx).clone();
        let state = self.voice_server_state();
        let name = state
            .map(|s| cut(&s.name_of(&user), 64))
            .unwrap_or_default();
        let viewers: Vec<String> = state
            .and_then(|s| s.voice.get(&user))
            .map(|v| {
                v.viewers
                    .iter()
                    .take(50)
                    .map(|w| cut(&s_name(state, w), 32))
                    .collect()
            })
            .unwrap_or_default();
        let viewers_tip = if viewers.is_empty() {
            t("people.viewers.none")
        } else {
            tp("people.viewers.watching", &[("names", &viewers.join(", "))])
        };
        let picture = self.picture.clone();
        let screen: AnyElement = match picture {
            Some((image, w, h)) => {
                let ratio = w as f32 / (h as f32).max(1.0);
                img(ImageSource::Render(image))
                    .h_full()
                    .w(px(480.0 * ratio))
                    .max_w_full()
                    .object_fit(gpui::ObjectFit::Contain)
                    .into_any_element()
            }
            None => div()
                .text_color(th.on_media)
                .opacity(0.7)
                .child(t("voice.tile.waiting"))
                .into_any_element(),
        };
        let u = user.clone();
        Some(
            div()
                .flex_none()
                .h(px(480.))
                .w_full()
                .bg(th.surface_rail)
                .p(S3)
                .child(
                    div()
                        .size_full()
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
                                .px(S2)
                                .py(S1)
                                .rounded(RADIUS_S)
                                .bg(th.media_scrim)
                                .text_color(th.on_media)
                                .text_size(FS_S)
                                .child(SharedString::from(name.clone())),
                        )
                        .child(
                            div()
                                .id("viewers")
                                .absolute()
                                .left(S3)
                                .top(S3)
                                .px(S2)
                                .py(S1)
                                .rounded(RADIUS_S)
                                .bg(th.media_scrim)
                                .text_color(th.on_media)
                                .text_size(FS_S)
                                .flex()
                                .items_center()
                                .gap(S1)
                                .tooltip(tip(viewers_tip))
                                .child(super::icons::icon("eye", px(14.), th.on_media))
                                .child(SharedString::from(viewers.len().to_string())),
                        )
                        .child(
                            div().absolute().right(S3).top(S3).child(
                                parts::btn(
                                    "stop-watching",
                                    t("voice.tile.stopWatching"),
                                    parts::Kind::Plain,
                                    cx,
                                )
                                .tooltip(tip(tp(
                                    "voice.tile.stopWatchingLabel",
                                    &[("name", &name)],
                                )))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.toggle_watch(Some(u.clone()));
                                        cx.notify();
                                    },
                                )),
                            ),
                        ),
                )
                .into_any_element(),
        )
    }
}

fn s_name(state: Option<&schatter_core::State>, user: &str) -> String {
    state.map(|s| s.name_of(user)).unwrap_or_default()
}
