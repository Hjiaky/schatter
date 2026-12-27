//! A watched screen in a window of its own (`client/src/lib/apart.svelte.ts`
//! does the same in a browser): taken out of the program's window with a
//! button on its tile, as large or small as its watcher makes it, one
//! window for each. Closing the window puts the screen back; ending the
//! share, or ceasing to watch, closes it.
//!
//! The window has a state of its own ([`Apart`]) and no call, no store and
//! no server: what it shows beside the picture ([`Info`]) is handed to it
//! by the program's window whenever it changes, and what is pressed in it
//! is done there. The picture is the stage's, as in a tile.

use std::time::{Duration, Instant};

use rune::{AppHandle, Cx, El, ImageFilter, KeyEvent, SurfaceFit, Tx, WindowHandle, el, row};

use super::i18n::{t, tp};
use super::icons::icon;
use super::parts::{self, Named, small};
use super::screens::{self, STAGE_REST, tile_cursor};
use super::sizes::CHOICES;
use super::theme::*;
use super::{Client, Pressed, cut};
use crate::stage::Stage;

/// The window as it opens, at most, in points; and the least it can be
/// made.
const OPENS: (f32, f32) = (960.0, 720.0);
const LEAST: (f32, f32) = (200.0, 120.0);

/// What stands over the picture, as the program's window knows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    name: String,
    caption: String,
    viewers: usize,
    viewers_tip: String,
    /// How loud its sound is (1 as it comes), where it has any.
    volume: Option<f32>,
    muted: bool,
    deafened: bool,
    /// In which size it comes.
    size: crate::net::SizeSeen,
    th: Theme,
}

/// The state of the window.
pub struct Apart {
    user: String,
    info: Info,
    stage: Stage,
    main: AppHandle<Client>,
    /// The pointer moved over it, last then: its controls show.
    wake: Option<Instant>,
    wake_due: f64,
    titled: String,
    seen: u64,
}

/// A window that is open, as the program's keeps it.
pub struct Window {
    pub user: String,
    app: AppHandle<Apart>,
    window: WindowHandle,
    told: Info,
}

impl Client {
    pub(super) fn is_apart(&self, user: &str) -> bool {
        self.apart.iter().any(|w| w.user == user)
    }

    /// The screens watched in the program's own window.
    pub(super) fn watched_here(&self) -> Vec<String> {
        let here = self.watching.iter().filter(|u| !self.is_apart(u));
        here.cloned().collect()
    }

    fn apart_info(&self, user: &str) -> Info {
        let (name, caption) = self.screen_words(user);
        let (viewers, viewers_tip) = self.viewers_of(user);
        let sound = self.screen_sound.contains(user);
        Info {
            caption: caption.unwrap_or_else(|| name.clone()),
            name,
            viewers: viewers.len(),
            viewers_tip,
            volume: sound.then(|| self.prefs.screen_volumes.get(user).copied().unwrap_or(1.0)),
            muted: self.screen_muted.contains(user),
            deafened: self.deafened,
            size: self.size_seen(user),
            th: self.th.clone(),
        }
    }

    /// Takes `user`'s screen, which is watched, out of the window into one
    /// of its own. On the full screen that is left first.
    pub(super) fn take_apart(&mut self, user: &str, tx: &mut Tx) {
        if !self.watching.iter().any(|u| u == user) || self.is_apart(user) {
            return;
        }
        if self.stage_full {
            self.fill_screen(None, false, tx);
        }
        let info = self.apart_info(user);
        let size = match self.stage.newest(user) {
            Some((_, w, h)) => opens(w, h),
            None => opens(16, 9),
        };
        self.stage.apart(user, true);
        let state = Apart {
            user: user.to_owned(),
            info: info.clone(),
            stage: self.stage.clone(),
            main: self.app.clone(),
            wake: None,
            wake_due: 0.0,
            titled: String::new(),
            seen: self.stage.changes(),
        };
        let mut spec = rune::AppSpec::new(
            "Schatter",
            size,
            || unreachable!("the window's state is made by `init`"),
            view,
        );
        spec.min_size = Some(LEAST);
        spec.poll = Some(|s: &mut Apart, _, tx| s.poll(tx));
        spec.on_key = Some(|s: &mut Apart, e, tx| s.key(e, tx));
        let (stage, of) = (self.stage.clone(), user.to_owned());
        let app = rune::App::new(spec)
            .modifier_keys()
            .args(Vec::new())
            .on_focus(|s: &mut Apart, active, _| {
                // A key held for talking is not seen going up from elsewhere.
                if !active {
                    s.main.update(|c, _| c.talk(false));
                }
            })
            .on_close(|s: &mut Apart, _| {
                let user = s.user.clone();
                s.main.update(move |c, _| c.put_back(&user));
            })
            .on_ready(|_| {
                #[cfg(target_os = "linux")]
                crate::icon::set();
            })
            .on_frame_encoded(move |frame| match frame.outcome() {
                rune::FrameOutcome::Drawn => stage.apart_frame(&of, true),
                rune::FrameOutcome::Skipped => stage.apart_frame(&of, false),
                _ => {}
            });
        let handle = app.handle();
        let app = app.init(move || state);
        // Another window each time: one that is closing may still have the
        // key it had.
        self.apart_opened = self.apart_opened.wrapping_add(1);
        let key = format!("screen-{}", self.apart_opened);
        let window = rune::open_window(rune::WindowSpec::from_app(key, app));
        self.trace(|| format!("apart {} open", super::cut_id(user)));
        self.apart.push(Window {
            user: user.to_owned(),
            app: handle,
            window,
            told: info,
        });
    }

    /// The window `user`'s screen had is gone, or is to go: it is drawn in
    /// the program's window again, if it is still watched.
    pub(super) fn put_back(&mut self, user: &str) {
        let Some(at) = self.apart.iter().position(|w| w.user == user) else {
            return;
        };
        let gone = self.apart.remove(at);
        self.stage.apart(user, false);
        gone.window.close();
        self.trace(|| format!("apart {} closed", super::cut_id(user)));
    }

    /// Closes every such window: the program's own is closing, and one
    /// that stayed would keep the program running without it.
    pub(super) fn close_apart(&mut self) {
        while let Some(user) = self.apart.first().map(|w| w.user.clone()) {
            self.put_back(&user);
        }
    }

    /// Closes the windows of screens no longer watched, and tells the
    /// others what changed of what stands over them.
    pub(super) fn apart_turn(&mut self) {
        if self.apart.is_empty() {
            return;
        }
        let over: Vec<String> = (self.apart.iter())
            .filter(|w| !self.watching.contains(&w.user))
            .map(|w| w.user.clone())
            .collect();
        for user in over {
            self.put_back(&user);
        }
        let now: Vec<Info> = (self.apart.iter())
            .map(|w| self.apart_info(&w.user))
            .collect();
        for (window, info) in self.apart.iter_mut().zip(now) {
            if window.told != info {
                window.told = info.clone();
                window.app.update(move |s, _| s.info = info);
            }
        }
        let seen = self.stage.changes();
        if self.apart_seen != seen {
            self.apart_seen = seen;
            for window in &self.apart {
                window.app.wake();
            }
        }
    }
}

/// The size a window opens at for a screen `w` by `h`: its shape, within
/// [`OPENS`].
fn opens(w: u32, h: u32) -> (f32, f32) {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let part = (OPENS.0 / w).min(OPENS.1 / h);
    (
        (w * part).round().max(LEAST.0),
        (h * part).round().max(LEAST.1),
    )
}

impl Apart {
    fn poll(&mut self, tx: &mut Tx) -> bool {
        let title = format!("{} – Schatter", cut(&self.info.name, 64));
        if self.titled != title {
            tx.set_title(title.clone());
            self.titled = title;
        }
        let mut changed = false;
        // A screen that came or changed its size is laid out anew.
        let seen = self.stage.changes();
        if self.seen != seen {
            self.seen = seen;
            changed = true;
        }
        if let Some(at) = self.wake {
            let rested = at.elapsed();
            if rested >= STAGE_REST {
                self.wake = None;
                changed = true;
            } else if tx.clock() + 0.001 >= self.wake_due {
                let left: Duration = STAGE_REST - rested;
                tx.wake_after(left);
                self.wake_due = tx.clock() + left.as_secs_f64();
            }
        }
        changed
    }

    /// Escape leaves the full screen; every other key does what it does in
    /// the program's window (mute, talk, leave), as nothing is written here.
    fn key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        match e.key {
            Pressed::Escape => tx.set_full_screen(false),
            // What moves and presses in a window is this one's.
            Pressed::Tab | Pressed::Enter => return false,
            Pressed::Command(_)
            | Pressed::Modifier { .. }
            | Pressed::Text(_)
            | Pressed::Function(_) => {
                let e = e.clone();
                self.main.update(move |c, tx| {
                    c.key_left(&e, tx);
                });
            }
            _ => return false,
        }
        true
    }

    fn woken(&mut self, tx: &mut Tx) {
        if self.wake.replace(Instant::now()).is_some() {
            tx.live_only();
        }
    }
}

fn view(s: &Apart, cx: &mut Cx<Apart>) -> El {
    let th = &s.info.th;
    let full = cx.is_full_screen();
    let awake = s.wake.is_some();
    let shown = if awake { 1.0 } else { 0.0 };
    let screen = match s.stage.newest(&s.user) {
        Some((pixels, w, h)) => el()
            .aspect_fit(w.max(1) as f32 / h.max(1) as f32)
            .pixels_fit(&pixels, SurfaceFit::Fit)
            .image_filter(if s.stage.at_drawn_size(&s.user) {
                ImageFilter::Nearest
            } else {
                ImageFilter::Linear
            })
            .on_layout_tx(|s: &mut Apart, rect: [f32; 4], tx| {
                let scale = tx.scale();
                s.stage.drawn_at(&s.user, rect[2] * scale, rect[3] * scale);
            }),
        None => small(t("voice.tile.waiting"), th.on_media).opacity(0.7),
    };
    let badge = || {
        row()
            .px(S2)
            .py(S1)
            .radius(RADIUS_S)
            .fill(th.media_scrim)
            .center_y()
            .gap(S1)
    };
    let button = |key: &str, name: &str, words: String| {
        parts::icon_btn_c(key, name, th.on_media, th)
            .fill(th.media_scrim)
            .named(words)
    };
    // This window has no menu of its own: the button goes on to the next
    // choice, and says which it is at.
    let size = s.info.size;
    let sizes = size.several.then(|| {
        let at = CHOICES.iter().position(|(c, _)| *c == size.choice);
        let at = at.unwrap_or(0);
        let next = CHOICES[(at + 1) % CHOICES.len()].0;
        let label = tp("voice.size.label", &[("name", &s.info.name)]);
        button(
            "apart-size",
            "sliders",
            format!("{label}: {}", t(CHOICES[at].1)),
        )
        .on_press(move |s: &mut Apart| {
            s.info.size.choice = next;
            let user = s.user.clone();
            s.main.update(move |c, _| c.choose_size(&user, next));
        })
    });
    let buttons = row()
        .pin(None, Some(S3), Some(S3), None)
        .gap(S1)
        .opacity(shown)
        .children(sizes)
        .child(
            button("apart-back", "popin", t("voice.tile.back")).on_press(|s: &mut Apart| {
                let user = s.user.clone();
                s.main.update(move |c, _| c.put_back(&user));
            }),
        )
        .child(
            button(
                "apart-full",
                "expand",
                if full {
                    t("voice.tile.leaveFull")
                } else {
                    t("voice.tile.fullScreen")
                },
            )
            .on_press_tx(move |_: &mut Apart, tx| tx.set_full_screen(!full)),
        )
        .child(
            button(
                "apart-stop",
                "x",
                tp("voice.tile.stopWatchingLabel", &[("name", &s.info.name)]),
            )
            .on_press(|s: &mut Apart| {
                let user = s.user.clone();
                s.main.update(move |c, _| c.unwatch_one(&user));
            }),
        );
    let sound = s.info.volume.map(|volume| {
        screens::sound_controls(
            &s.user,
            &s.info.name,
            (volume, s.info.muted, s.info.deafened),
            false,
            th,
            |s: &mut Apart, volume| {
                // Drawn here at once; the program's window keeps it.
                s.info.volume = Some(screens::stepped_volume(volume));
                s.info.muted = false;
                let user = s.user.clone();
                s.main
                    .update(move |c, _| c.set_screen_volume(&user, volume));
            },
            |s: &mut Apart| {
                let user = s.user.clone();
                s.main.update(move |c, _| c.mute_screen(&user));
            },
        )
    });
    row()
        .key("apart")
        .w_full()
        .h_full()
        .fill(th.media)
        .center()
        .cursor(tile_cursor(full, awake))
        .on_pointer_move_local(|s: &mut Apart, _p, tx| s.woken(tx))
        .on_hover_change(|s: &mut Apart, over, _tx| {
            if !over {
                s.wake = None;
            }
        })
        .on_double_press_tx(move |_: &mut Apart, tx| tx.set_full_screen(!full))
        .on_key_up(|s: &mut Apart, e: &KeyEvent, _tx| {
            let e = e.clone();
            s.main.update(move |c, tx| {
                c.key_up(&e, tx);
            });
            false
        })
        .child(screen)
        .child(
            el().pin(Some(S3), None, None, Some(S3))
                .opacity(shown)
                .child(
                    badge()
                        .key("apart-name")
                        .help(s.info.caption.clone())
                        .child(
                            small(s.info.caption.clone(), th.on_media)
                                .truncate()
                                .max_w(360.0),
                        ),
                ),
        )
        .children(sound.map(|sound| {
            el().pin(None, None, Some(S3), Some(S3))
                .opacity(shown)
                .child(sound)
        }))
        .child(
            el().pin(Some(S3), Some(S3), None, None)
                .opacity(shown)
                .child(
                    badge()
                        .key("apart-viewers")
                        .help(s.info.viewers_tip.clone())
                        .child(icon("eye", 14.0, th.on_media))
                        .child(small(s.info.viewers.to_string(), th.on_media)),
                ),
        )
        .children(super::sizes::note(size, &s.user, &s.info.name, th).map(screens::under_count))
        .child(buttons)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_opens_in_the_shape_of_its_screen() {
        assert_eq!(opens(1920, 1080), (960.0, 540.0));
        assert_eq!(opens(1080, 1920), (405.0, 720.0));
        // Never past what it is held to, nor less than can be used.
        assert_eq!(opens(4096, 1), (960.0, LEAST.1));
        assert_eq!(opens(0, 0), (720.0, 720.0));
    }
}
