//! The pictures of the screens being watched: put there by the threads
//! that decode them, drawn by the window.
//!
//! Each screen has one [`Pixels`], which Rune draws wherever the window
//! put it and draws again when a new picture is set, without the window
//! being asked. The window itself is woken only when a screen comes, goes
//! or changes its size, since then it has something else to lay out.
//!
//! A decoder decodes every frame (each builds on the one before), but a
//! picture is made for the window only when it will be seen, and only as
//! large as it is drawn ([`Stage::wants`]):
//!
//! - at the size of the window's pixels the screen takes, which the window
//!   says when it lays it out ([`Stage::drawn_at`]), never larger than the
//!   picture itself;
//! - only once the window has drawn the picture before it: pictures that
//!   come faster than the window shows them are dropped before they are
//!   converted, and the one after the window's frame is the newest;
//! - not while the window builds no view with the screen in it (another
//!   channel's chat, say), and only once a second while it is covered or
//!   minimised ([`Stage::frame`]), so that a window that says nothing
//!   still comes back to a picture.
//!
//! A screen can stand in a window of its own ([`Stage::apart`]): then that
//! window's frames count for it, and what the program's window shows or
//! hides does not.
//!
//! The picture's buffer goes back and forth between the decoder and Rune
//! ([`Pixels::replace`]): a screen that plays allocates nothing.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rune::Pixels;
use schatter_video::Picture;

pub struct Shown {
    pub pixels: Pixels,
    /// The size of the screen as it is shared, which the window lays it
    /// out by.
    pub width: u32,
    pub height: u32,
    /// The size its picture was made at: the screen's, or less.
    made: (u32, u32),
    /// The window's pixels it takes, `(0, 0)` until the window says.
    drawn: (u32, u32),
    /// The window's view it was last in ([`Stage::begin_view`]).
    view: u64,
    /// [`Stage::frames`] when its picture was last set, and when.
    frame: u64,
    set: Instant,
    /// The buffer Rune gave back for the next picture.
    spare: Vec<u8>,
    /// Red, green, blue of the pixel in the middle (for the trace).
    centre: (u8, u8, u8),
}

type Wake = Box<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Inner {
    screens: Mutex<HashMap<String, Shown>>,
    /// By user: the latest still of their camera, and its size.
    stills: Mutex<HashMap<String, (Pixels, u32, u32)>>,
    /// Counts what the window has to lay out again for.
    changes: AtomicU64,
    wake: Mutex<Option<Wake>>,
    /// Frames the window drew, and whether the last one it had to draw
    /// was kept from the screen (covered, minimised).
    frames: AtomicU64,
    hidden: AtomicBool,
    /// Views the window built.
    views: AtomicU64,
    /// By user: the screens in windows of their own.
    apart: Mutex<HashMap<String, Apart>>,
    counts: Counts,
    /// How the pictures ran, sent and watched: here because whoever makes
    /// or shows one has the stage.
    log: crate::streamlog::StreamLog,
}

/// The window a screen has to itself: the frames it drew, and whether the
/// last was kept from the screen.
#[derive(Clone, Copy, Default)]
struct Apart {
    frames: u64,
    hidden: bool,
}

/// What became of the pictures decoded, for the trace and the tests.
#[derive(Default)]
pub struct Counts {
    /// Made for the window.
    pub made: AtomicU64,
    /// Not made: the window had not shown the one before.
    pub early: AtomicU64,
    /// Not made: the screen was in no view, or the window was covered.
    pub unseen: AtomicU64,
    /// Pixels made, in all.
    pub pixels: AtomicU64,
}

/// What a decoder is to make of a picture: its size, and the buffer to
/// make it in.
pub struct Wanted {
    pub width: u32,
    pub height: u32,
    pub buffer: Vec<u8>,
}

/// By user: the newest picture of their screen.
#[derive(Clone, Default)]
pub struct Stage(Arc<Inner>);

/// Pictures held at once: up to `ui::MAX_WATCHED` screens and cameras are
/// watched, and one's own screen and camera are here too. This is the end a
/// server cannot push past.
const MAX_SCREENS: usize = 11;
/// Stills of cameras held at once: everyone in a voice channel, and room.
pub const MAX_STILLS: usize = 64;

/// How often a picture is made while the window says it is covered or
/// draws nothing: it may have come back without saying so.
const UNSEEN_EVERY: Duration = Duration::from_secs(1);

/// A picture made before the window has drawn its first: before the
/// window says where it is drawn, it is made no larger than this.
const FIRST: (u32, u32) = (1280, 1280);

impl Stage {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Shown>> {
        // A thread that died holding it has left a map that is still a map.
        self.0.screens.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What to call when a screen comes, goes or changes its size: the
    /// window's way of being woken.
    pub fn on_change(&self, wake: impl Fn() + Send + Sync + 'static) {
        *self.0.wake.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(wake));
    }

    /// A number that is another one after every such change.
    pub fn changes(&self) -> u64 {
        self.0.changes.load(Ordering::Relaxed)
    }

    fn changed(&self) {
        self.0.changes.fetch_add(1, Ordering::Relaxed);
        if let Some(wake) = &*self.0.wake.lock().unwrap_or_else(|e| e.into_inner()) {
            wake();
        }
    }

    pub fn log(&self) -> &crate::streamlog::StreamLog {
        &self.0.log
    }

    pub fn counts(&self) -> &Counts {
        &self.0.counts
    }

    /// The window finished a frame: `drawn` if it is on the screen, not
    /// if it was kept from it (covered, minimised). Frames that changed
    /// nothing are not said.
    pub fn frame(&self, drawn: bool) {
        if drawn {
            self.0.frames.fetch_add(1, Ordering::Release);
        }
        self.0.hidden.store(!drawn, Ordering::Relaxed);
    }

    /// `user`'s screen goes into a window of its own (`on`), or back into
    /// the program's. Its next picture is made at once, for wherever it is
    /// drawn from now on.
    pub fn apart(&self, user: &str, on: bool) {
        {
            let mut apart = self.0.apart.lock().unwrap_or_else(|e| e.into_inner());
            if on {
                apart.insert(user.to_owned(), Apart::default());
            } else {
                apart.remove(user);
            }
        }
        if let Some(shown) = self.lock().get_mut(user) {
            shown.drawn = (0, 0);
            shown.frame = u64::MAX;
        }
    }

    /// [`Stage::frame`], of the window `user`'s screen has to itself.
    pub fn apart_frame(&self, user: &str, drawn: bool) {
        let mut apart = self.0.apart.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(window) = apart.get_mut(user) {
            window.frames += u64::from(drawn);
            window.hidden = !drawn;
        }
    }

    fn window_of(&self, user: &str) -> Option<Apart> {
        let apart = self.0.apart.lock().unwrap_or_else(|e| e.into_inner());
        apart.get(user).copied()
    }

    /// The frames drawn by the window `user`'s screen is in.
    fn frames_of(&self, user: &str) -> u64 {
        self.window_of(user)
            .map_or_else(|| self.0.frames.load(Ordering::Acquire), |w| w.frames)
    }

    /// The window begins to build its view; the screens it puts in it say
    /// so with [`Stage::drawn_at`] or [`Stage::in_view`].
    pub fn begin_view(&self) {
        self.0.views.fetch_add(1, Ordering::Relaxed);
    }

    /// `user`'s screen is in the view being built.
    pub fn in_view(&self, user: &str) {
        let view = self.0.views.load(Ordering::Relaxed);
        if let Some(shown) = self.lock().get_mut(user) {
            shown.view = view;
        }
    }

    /// `user`'s screen is drawn on `width`×`height` of the window's pixels.
    pub fn drawn_at(&self, user: &str, width: f32, height: f32) {
        let pixels = |n: f32| {
            if n.is_finite() {
                n.round().clamp(0.0, schatter_video::MAX_DIMENSION as f32) as u32
            } else {
                0
            }
        };
        if let Some(shown) = self.lock().get_mut(user) {
            shown.drawn = (pixels(width), pixels(height));
        }
    }

    /// How many of the screen's pixels high `user`'s picture is drawn;
    /// `None` before it was.
    pub fn drawn(&self, user: &str) -> Option<u32> {
        self.lock()
            .get(user)
            .map(|shown| shown.drawn.1)
            .filter(|height| *height > 0)
    }

    /// Whether `user`'s picture is made as large as the window draws it,
    /// so that it is drawn pixel for pixel.
    pub fn at_drawn_size(&self, user: &str) -> bool {
        self.lock().get(user).is_some_and(|s| {
            let (dw, dh) = s.drawn;
            dw > 0 && dh > 0 && dw <= s.width && dh <= s.height
        })
    }

    /// Whether a picture of `user`'s screen, `width`×`height` as decoded,
    /// is to be made now, and at what size; `None` drops it before any of
    /// the work. Counted either way.
    pub fn wants(&self, user: &str, width: u32, height: u32, live: &AtomicBool) -> Option<Wanted> {
        if !live.load(Ordering::Relaxed) {
            return None;
        }
        let counts = &self.0.counts;
        let window = self.window_of(user);
        let frames = self.frames_of(user);
        let mut screens = self.lock();
        let Some(shown) = screens.get_mut(user) else {
            // The first picture: made, to be laid out.
            let (width, height) = fitted(width, height, FIRST);
            return Some(Wanted {
                width,
                height,
                buffer: Vec::new(),
            });
        };
        let resized = (shown.width, shown.height) != (width, height);
        let unseen = match window {
            Some(window) => window.hidden,
            None => {
                shown.view != self.0.views.load(Ordering::Relaxed)
                    || self.0.hidden.load(Ordering::Relaxed)
            }
        };
        if !resized {
            if unseen {
                if shown.set.elapsed() < UNSEEN_EVERY {
                    counts.unseen.fetch_add(1, Ordering::Relaxed);
                    return None;
                }
            } else if frames == shown.frame && shown.set.elapsed() < UNSEEN_EVERY {
                counts.early.fetch_add(1, Ordering::Relaxed);
                return None;
            }
        }
        let (width, height) = match shown.drawn {
            (0, _) | (_, 0) => fitted(width, height, FIRST),
            (dw, dh) => fitted(width, height, (dw, dh)),
        };
        Some(Wanted {
            width,
            height,
            buffer: std::mem::take(&mut shown.spare),
        })
    }

    /// Puts up a picture of `user`'s screen, `screen` as decoded, made as
    /// [`Stage::wants`] said: `width`×`height`, red first, in `rgba`. If
    /// it is still wanted (`live`); says whether it was put up.
    pub fn put(
        &self,
        user: &str,
        screen: (u32, u32),
        (width, height): (u32, u32),
        rgba: Vec<u8>,
        live: &AtomicBool,
    ) -> bool {
        let bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4));
        if width == 0 || height == 0 || screen.0 == 0 || screen.1 == 0 || bytes != Some(rgba.len())
        {
            return false;
        }
        // Within the picture, now that its size is known to be true.
        let at = (height as usize / 2 * width as usize + width as usize / 2) * 4;
        let centre = match rgba.get(at..at + 3) {
            Some(px) => (px[0], px[1], px[2]),
            None => return false,
        };
        let frame = self.frames_of(user);
        let laid_out_anew = {
            let mut screens = self.lock();
            // Under the lock: whoever takes the picture down clears `live`
            // first, so it cannot come back after that.
            if !live.load(Ordering::Relaxed) {
                return false;
            }
            let full = screens.len() >= MAX_SCREENS;
            match screens.get_mut(user) {
                Some(shown) => {
                    let resized = (shown.width, shown.height) != screen;
                    shown.spare = shown.pixels.replace(width, height, rgba);
                    (shown.width, shown.height) = screen;
                    shown.made = (width, height);
                    shown.centre = centre;
                    (shown.frame, shown.set) = (frame, Instant::now());
                    resized
                }
                None if full => return false,
                None => {
                    let pixels = Pixels::new();
                    pixels.set(width, height, rgba);
                    screens.insert(
                        user.to_owned(),
                        Shown {
                            pixels,
                            width: screen.0,
                            height: screen.1,
                            made: (width, height),
                            drawn: (0, 0),
                            view: 0,
                            frame,
                            set: Instant::now(),
                            spare: Vec::new(),
                            centre,
                        },
                    );
                    true
                }
            }
        };
        let counts = &self.0.counts;
        counts.made.fetch_add(1, Ordering::Relaxed);
        counts
            .pixels
            .fetch_add(u64::from(width) * u64::from(height), Ordering::Relaxed);
        if laid_out_anew {
            self.changed();
        }
        true
    }

    /// Puts up a picture as it is, blue first (one's own screen, small).
    pub fn show(&self, user: &str, picture: Picture, live: &AtomicBool) -> bool {
        if !live.load(Ordering::Relaxed) {
            return false;
        }
        let (width, height) = (picture.width, picture.height);
        let mut rgba = picture.bgra;
        // The decoders give blue first, Rune takes red first; and a screen
        // has nothing behind it to show through.
        for px in rgba.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
            px[3] = 255;
        }
        self.put(user, (width, height), (width, height), rgba, live)
    }

    pub fn remove(&self, user: &str) {
        if self.lock().remove(user).is_some() {
            self.changed();
        }
    }

    fn stills(&self) -> std::sync::MutexGuard<'_, HashMap<String, (Pixels, u32, u32)>> {
        self.0.stills.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Puts up a still of `user`'s camera, in the place of the last.
    pub fn put_still(&self, user: &str, still: Picture) {
        let (width, height) = (still.width, still.height);
        let bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4));
        if bytes != Some(still.bgra.len()) || width == 0 || height == 0 {
            return;
        }
        let mut rgba = still.bgra;
        for px in rgba.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
            px[3] = 255;
        }
        {
            let mut stills = self.stills();
            if stills.len() >= MAX_STILLS && !stills.contains_key(user) {
                return;
            }
            let pixels = Pixels::new();
            pixels.set(width, height, rgba);
            stills.insert(user.to_owned(), (pixels, width, height));
        }
        self.changed();
    }

    pub fn drop_still(&self, user: &str) {
        let gone = self.stills().remove(user);
        if gone.is_some() {
            self.changed();
        }
    }

    pub fn drop_stills(&self) {
        let gone = std::mem::take(&mut *self.stills());
        if !gone.is_empty() {
            self.changed();
        }
    }

    pub fn still(&self, user: &str) -> Option<(Pixels, u32, u32)> {
        self.stills().get(user).cloned()
    }

    /// The newest picture of `user`'s screen and the screen's size.
    pub fn newest(&self, user: &str) -> Option<(Pixels, u32, u32)> {
        self.lock()
            .get(user)
            .map(|s| (s.pixels.clone(), s.width, s.height))
    }

    pub fn centre(&self, user: &str) -> Option<(u8, u8, u8)> {
        self.lock().get(user).map(|s| s.centre)
    }

    /// The size `user`'s picture was last made at.
    pub fn made(&self, user: &str) -> Option<(u32, u32)> {
        self.lock().get(user).map(|s| s.made)
    }
}

/// `width`×`height` brought within `most`, its shape kept; never larger
/// than itself, never empty.
fn fitted(width: u32, height: u32, most: (u32, u32)) -> (u32, u32) {
    let (w, h) = (u64::from(width.max(1)), u64::from(height.max(1)));
    let (mw, mh) = (u64::from(most.0.max(1)), u64::from(most.1.max(1)));
    if w <= mw && h <= mh {
        return (w as u32, h as u32);
    }
    // The side that is held most decides; the other follows, rounded.
    let (tw, th) = if w * mh > h * mw {
        (mw, (h * mw + w / 2) / w)
    } else {
        ((w * mh + h / 2) / h, mh)
    };
    (tw.clamp(1, w) as u32, th.clamp(1, h) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: u32, height: u32, len: usize) -> Picture {
        Picture {
            width,
            height,
            bgra: vec![7; len],
        }
    }

    /// What a decoder does with a picture of `size`: asks, and puts up
    /// what it was told to make. Says the size it made, if it made one.
    fn decoded(
        stage: &Stage,
        user: &str,
        size: (u32, u32),
        live: &AtomicBool,
    ) -> Option<(u32, u32)> {
        let mut wanted = stage.wants(user, size.0, size.1, live)?;
        wanted.buffer.clear();
        wanted
            .buffer
            .resize(wanted.width as usize * wanted.height as usize * 4, 9);
        let made = (wanted.width, wanted.height);
        stage
            .put(user, size, made, wanted.buffer, live)
            .then_some(made)
    }

    #[test]
    fn a_screen_is_one_picture_that_is_set_again() {
        let stage = Stage::default();
        let live = AtomicBool::new(true);
        let woken = Arc::new(AtomicU64::new(0));
        let count = woken.clone();
        stage.on_change(move || {
            count.fetch_add(1, Ordering::Relaxed);
        });
        assert!(stage.show("a", picture(4, 2, 32), &live));
        let (first, w, h) = stage.newest("a").unwrap();
        assert_eq!((w, h, first.size()), (4, 2, (4, 2)));
        assert_eq!(woken.load(Ordering::Relaxed), 1);
        // The same size again: the same picture, and nobody is woken.
        assert!(stage.show("a", picture(4, 2, 32), &live));
        assert_eq!(first.signature(), stage.newest("a").unwrap().0.signature());
        assert_eq!(woken.load(Ordering::Relaxed), 1);
        // Another size is laid out anew.
        assert!(stage.show("a", picture(2, 2, 16), &live));
        assert_eq!(woken.load(Ordering::Relaxed), 2);
        stage.remove("a");
        stage.remove("a");
        assert_eq!(woken.load(Ordering::Relaxed), 3);
        assert_eq!(stage.changes(), 3);
    }

    #[test]
    fn what_is_no_picture_or_one_too_many_is_not_shown() {
        let stage = Stage::default();
        let live = AtomicBool::new(true);
        // Fewer bytes than its size says, more, and no size at all.
        assert!(!stage.show("a", picture(4, 4, 32), &live));
        assert!(!stage.show("a", picture(2, 2, 64), &live));
        assert!(!stage.show("a", picture(0, 0, 0), &live));
        assert!(!stage.show("a", picture(u32::MAX, u32::MAX, 16), &live));
        for n in 0..MAX_SCREENS {
            assert!(stage.show(&format!("u{n}"), picture(2, 2, 16), &live));
        }
        assert!(!stage.show("one-more", picture(2, 2, 16), &live));
        // Taken down: it does not come back.
        let gone = AtomicBool::new(false);
        stage.remove("u0");
        assert!(!stage.show("u0", picture(2, 2, 16), &gone));
        assert!(stage.newest("u0").is_none());
        assert!(stage.wants("u0", 2, 2, &gone).is_none());
    }

    #[test]
    fn a_picture_is_made_as_large_as_it_is_drawn() {
        let stage = Stage::default();
        let live = AtomicBool::new(true);
        // Before the window has said anything: no larger than the first
        // size, its shape kept.
        assert_eq!(decoded(&stage, "a", (1920, 1080), &live), Some((1280, 720)));
        stage.begin_view();
        stage.in_view("a");
        stage.drawn_at("a", 640.4, 359.8);
        assert!(stage.at_drawn_size("a"));
        stage.frame(true);
        assert_eq!(decoded(&stage, "a", (1920, 1080), &live), Some((640, 360)));
        assert_eq!(stage.made("a"), Some((640, 360)));
        // The window lays it out by the screen's own size.
        assert_eq!(
            stage.newest("a").map(|(_, w, h)| (w, h)),
            Some((1920, 1080))
        );
        // Drawn larger than it is: made at its own size, never more.
        stage.drawn_at("a", 2560.0, 1440.0);
        assert!(!stage.at_drawn_size("a"));
        stage.frame(true);
        assert_eq!(
            decoded(&stage, "a", (1920, 1080), &live),
            Some((1920, 1080))
        );
        // Nonsense from a layout is no size.
        stage.drawn_at("a", f32::NAN, f32::INFINITY);
        stage.frame(true);
        assert_eq!(decoded(&stage, "a", (1920, 1080), &live), Some((1280, 720)));
        assert_eq!(stage.counts().made.load(Ordering::Relaxed), 4);
    }

    #[test]
    fn pictures_the_window_has_not_caught_up_with_are_dropped_before_they_are_made() {
        let stage = Stage::default();
        let live = AtomicBool::new(true);
        assert!(decoded(&stage, "a", (64, 36), &live).is_some());
        stage.begin_view();
        stage.in_view("a");
        // Three more before the window drew: none of them is made.
        for _ in 0..3 {
            assert_eq!(decoded(&stage, "a", (64, 36), &live), None);
        }
        // The window drew: the next is made, and the one after waits again.
        stage.frame(true);
        assert!(decoded(&stage, "a", (64, 36), &live).is_some());
        assert_eq!(decoded(&stage, "a", (64, 36), &live), None);
        // A frame of the window that was kept from the screen draws none.
        stage.frame(false);
        assert_eq!(decoded(&stage, "a", (64, 36), &live), None);
        // A screen that changes its size is made at once: it is laid out.
        assert!(decoded(&stage, "a", (32, 18), &live).is_some());
        let counts = stage.counts();
        assert_eq!(counts.made.load(Ordering::Relaxed), 3);
        assert_eq!(counts.early.load(Ordering::Relaxed), 4);
        assert_eq!(counts.unseen.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_screen_in_no_view_is_made_once_a_second_at_most() {
        let stage = Stage::default();
        let live = AtomicBool::new(true);
        assert!(decoded(&stage, "a", (64, 36), &live).is_some());
        // The view built has no screen in it (another channel's chat).
        stage.begin_view();
        for _ in 0..5 {
            stage.frame(true);
            assert_eq!(decoded(&stage, "a", (64, 36), &live), None);
        }
        assert_eq!(stage.counts().unseen.load(Ordering::Relaxed), 5);
        // Back in view: made at the window's next frame.
        stage.begin_view();
        stage.in_view("a");
        stage.frame(true);
        assert!(decoded(&stage, "a", (64, 36), &live).is_some());
    }

    #[test]
    fn a_screen_in_a_window_of_its_own_follows_that_window() {
        let stage = Stage::default();
        let live = AtomicBool::new(true);
        assert!(decoded(&stage, "a", (64, 36), &live).is_some());
        stage.begin_view();
        stage.in_view("a");
        stage.drawn_at("a", 16.0, 9.0);
        stage.apart("a", true);
        // At once, though the program's window drew nothing since, and not
        // at the size it had there.
        assert_eq!(decoded(&stage, "a", (64, 36), &live), Some((64, 36)));
        // The program's window: another view, frames, covered. None of it
        // is this screen's.
        stage.begin_view();
        stage.frame(true);
        assert_eq!(decoded(&stage, "a", (64, 36), &live), None);
        stage.frame(false);
        stage.drawn_at("a", 32.0, 18.0);
        stage.apart_frame("a", true);
        assert_eq!(decoded(&stage, "a", (64, 36), &live), Some((32, 18)));
        // Its own window covered: once a second at most.
        stage.apart_frame("a", false);
        assert_eq!(decoded(&stage, "a", (64, 36), &live), None);
        assert_eq!(stage.counts().unseen.load(Ordering::Relaxed), 1);
        // Back in the program's window, at once again.
        stage.frame(true);
        stage.in_view("a");
        stage.apart("a", false);
        assert_eq!(decoded(&stage, "a", (64, 36), &live), Some((64, 36)));
        // One that is not in a window of its own has none to hear from.
        stage.apart_frame("b", true);
        assert!(stage.window_of("b").is_none());
    }

    #[test]
    fn the_buffer_goes_back_and_forth() {
        let stage = Stage::default();
        let live = AtomicBool::new(true);
        stage.begin_view();
        for n in 0..4 {
            stage.frame(true);
            stage.in_view("a");
            let wanted = stage.wants("a", 8, 8, &live).unwrap();
            // From the third picture on, the one Rune gave back.
            assert_eq!(wanted.buffer.capacity() >= 256, n >= 2, "picture {n}");
            let mut buffer = wanted.buffer;
            buffer.clear();
            buffer.resize(256, 1);
            assert!(stage.put("a", (8, 8), (8, 8), buffer, &live));
        }
    }

    #[test]
    fn stills_have_an_end_and_go() {
        let stage = Stage::default();
        for n in 0..MAX_STILLS + 5 {
            stage.put_still(&format!("u{n}"), picture(2, 2, 16));
        }
        assert!(stage.still(&format!("u{}", MAX_STILLS - 1)).is_some());
        assert!(stage.still(&format!("u{MAX_STILLS}")).is_none());
        // Another of one who has one takes its place.
        stage.put_still("u0", picture(4, 2, 32));
        assert_eq!(stage.still("u0").map(|(_, w, h)| (w, h)), Some((4, 2)));
        // What is no picture changes nothing.
        stage.put_still("u0", picture(0, 0, 0));
        stage.put_still("u0", picture(u32::MAX, u32::MAX, 16));
        assert_eq!(stage.still("u0").map(|(_, w, h)| (w, h)), Some((4, 2)));
        let changes = stage.changes();
        stage.drop_still("u0");
        stage.drop_still("u0");
        assert_eq!(stage.changes(), changes + 1);
        stage.drop_stills();
        assert!(stage.still("u1").is_none());
    }

    #[test]
    fn sizes_are_fitted_with_their_shape() {
        assert_eq!(fitted(1920, 1080, (640, 640)), (640, 360));
        assert_eq!(fitted(1920, 1080, (4000, 4000)), (1920, 1080));
        assert_eq!(fitted(1080, 1920, (1280, 1280)), (720, 1280));
        assert_eq!(fitted(4096, 1, (2, 2)), (2, 1));
        assert_eq!(fitted(0, 0, (0, 0)), (1, 1));
    }
}
