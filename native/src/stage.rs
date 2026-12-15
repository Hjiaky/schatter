//! The pictures of the screens being watched: put there by the threads
//! that decode them, drawn by the window.
//!
//! Each screen has one [`Pixels`], which Rune draws wherever the window
//! put it and draws again when a new picture is set, without the window
//! being asked. The window itself is woken only when a screen comes, goes
//! or changes its size, since then it has something else to lay out.
//!
//! Rune takes pixels red first. The decoders write them so
//! ([`Stage::show_rgba`]) into a buffer they keep: the one Rune hands back
//! when it takes the next, so that a watched screen is not 8 MB allocated
//! and cleared for every picture. Pictures blue first (the preview of one's
//! own screen) are turned around here ([`Stage::show`]).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use rune::Pixels;
use schatter_video::Picture;

pub struct Shown {
    pub pixels: Pixels,
    pub width: u32,
    pub height: u32,
    /// Blue, green, red of the pixel in the middle (for the trace).
    centre: (u8, u8, u8),
}

type Wake = Box<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Inner {
    screens: Mutex<HashMap<String, Shown>>,
    /// Counts what the window has to lay out again for.
    changes: AtomicU64,
    wake: Mutex<Option<Wake>>,
}

/// By user: the newest picture of their screen.
#[derive(Clone, Default)]
pub struct Stage(Arc<Inner>);

/// Where the pixel in the middle of a picture of `width` by `height`
/// starts, if `pixels` holds that picture: a size that is not empty and
/// agrees with the bytes.
fn size_of(pixels: &[u8], width: u32, height: u32) -> Option<usize> {
    let bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4));
    (width != 0 && height != 0 && bytes == Some(pixels.len()))
        .then(|| (height as usize / 2 * width as usize + width as usize / 2) * 4)
}

/// Screens held at once. Up to `ui::MAX_WATCHED` are watched; this is the
/// end a server cannot push past.
const MAX_SCREENS: usize = 8;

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

    /// Puts up a new picture of `user`'s screen, blue first, if it is still
    /// wanted (`live`). Says whether it did.
    pub fn show(&self, user: &str, picture: Picture, live: &AtomicBool) -> bool {
        // Not wanted any more: none of the work below is done for it. (It
        // is asked again under the lock, where the answer counts.)
        if !live.load(Ordering::Relaxed)
            || size_of(&picture.bgra, picture.width, picture.height).is_none()
        {
            return false;
        }
        // Blue first to red first; and a screen has nothing behind it to
        // show through.
        let mut rgba = picture.bgra;
        for px in rgba.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
            px[3] = 255;
        }
        self.show_rgba(user, picture.width, picture.height, &mut rgba, live)
    }

    /// Puts up a new picture of `user`'s screen, red first as the window
    /// draws it, if it is still wanted (`live`). Says whether it did.
    ///
    /// When it did, `rgba` is what the window let go of in return, to be
    /// written over with the next picture: the one before the last as a
    /// rule, empty when there was none or the window was still copying it.
    /// When it did not, `rgba` is left as it was.
    pub fn show_rgba(
        &self,
        user: &str,
        width: u32,
        height: u32,
        rgba: &mut Vec<u8>,
        live: &AtomicBool,
    ) -> bool {
        if !live.load(Ordering::Relaxed) {
            return false;
        }
        // A picture that is not as large as it says is not drawn (and Rune
        // would not take it).
        let Some(at) = size_of(rgba, width, height) else {
            return false;
        };
        let centre = match rgba.get(at..at + 3) {
            Some(px) => (px[2], px[1], px[0]),
            None => return false,
        };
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
                    let resized = (shown.width, shown.height) != (width, height);
                    *rgba = shown.pixels.replace(width, height, std::mem::take(rgba));
                    (shown.width, shown.height, shown.centre) = (width, height, centre);
                    resized
                }
                None if full => return false,
                None => {
                    let pixels = Pixels::new();
                    *rgba = pixels.replace(width, height, std::mem::take(rgba));
                    screens.insert(
                        user.to_owned(),
                        Shown {
                            pixels,
                            width,
                            height,
                            centre,
                        },
                    );
                    true
                }
            }
        };
        if laid_out_anew {
            self.changed();
        }
        true
    }

    pub fn remove(&self, user: &str) {
        if self.lock().remove(user).is_some() {
            self.changed();
        }
    }

    /// The newest picture of `user`'s screen and its size.
    pub fn newest(&self, user: &str) -> Option<(Pixels, u32, u32)> {
        self.lock()
            .get(user)
            .map(|s| (s.pixels.clone(), s.width, s.height))
    }

    pub fn centre(&self, user: &str) -> Option<(u8, u8, u8)> {
        self.lock().get(user).map(|s| s.centre)
    }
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
    }

    /// Blue first through `show` and red first through `show_rgba`: the
    /// same pixels for the window, alpha made whole, the same centre.
    #[test]
    fn both_orders_give_the_window_the_same_pixels() {
        let stage = Stage::default();
        let live = AtomicBool::new(true);
        let bgra: Vec<u8> = (0..4 * 2 * 4).map(|i| i as u8).collect();
        let rgba: Vec<u8> = bgra
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[2], p[1], p[0], 255])
            .collect();
        let blue_first = Picture {
            width: 4,
            height: 2,
            bgra,
        };
        assert!(stage.show("a", blue_first, &live));
        let mut buffer = rgba.clone();
        assert!(stage.show_rgba("b", 4, 2, &mut buffer, &live));
        let a = stage.newest("a").unwrap().0.rgba();
        assert_eq!(a, rgba);
        assert_eq!(stage.newest("b").unwrap().0.rgba(), rgba);
        assert_eq!(stage.centre("a"), stage.centre("b"));
        // The middle pixel, (2, 1), blue, green, red.
        assert_eq!(stage.centre("b"), Some((24, 25, 26)));
    }

    /// The buffer a picture was in comes back for the next one; what is
    /// refused leaves it as it was.
    #[test]
    fn the_buffer_of_the_picture_before_comes_back() {
        let stage = Stage::default();
        let live = AtomicBool::new(true);
        let mut buffer = vec![1u8; 16];
        assert!(stage.show_rgba("a", 2, 2, &mut buffer, &live));
        // The first picture: nothing to give back yet.
        assert!(buffer.is_empty());
        buffer = vec![2u8; 16];
        let two = buffer.as_ptr();
        assert!(stage.show_rgba("a", 2, 2, &mut buffer, &live));
        let mut next = vec![3u8; 16];
        let three = next.as_ptr();
        // What came back is the first picture's buffer, and the second goes
        // up in its place.
        assert_eq!(buffer, [1u8; 16]);
        assert!(stage.show_rgba("a", 2, 2, &mut next, &live));
        assert_eq!((next.as_ptr(), next.len()), (two, 16));
        assert_eq!(stage.newest("a").unwrap().0.rgba(), [3u8; 16]);
        let mut again = next;
        assert!(stage.show_rgba("a", 2, 2, &mut again, &live));
        assert_eq!(again.as_ptr(), three);
        // Refused: too short, too long, not wanted any more.
        let mut wrong = vec![9u8; 15];
        assert!(!stage.show_rgba("a", 2, 2, &mut wrong, &live));
        assert_eq!(wrong, [9u8; 15]);
        let mut wrong = vec![9u8; 20];
        assert!(!stage.show_rgba("a", 2, 2, &mut wrong, &live));
        assert!(!stage.show_rgba("a", 0, 5, &mut wrong, &live));
        assert_eq!(wrong, [9u8; 20]);
        let gone = AtomicBool::new(false);
        let mut kept = vec![9u8; 16];
        assert!(!stage.show_rgba("a", 2, 2, &mut kept, &gone));
        assert_eq!(kept, [9u8; 16]);
    }

    /// What putting up a picture of 1920 × 1080 costs, blue first and red
    /// first with the buffer coming back: `cargo test --release -p
    /// schatter-native stage::tests::cost -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn cost() {
        use std::time::Instant;
        let (w, h) = (1920u32, 1080u32);
        let len = (w * h * 4) as usize;
        let stage = Stage::default();
        let live = AtomicBool::new(true);
        let n = 100;
        let at = Instant::now();
        for _ in 0..n {
            // As the decoder handed over a picture: a new buffer, cleared.
            let bgra = vec![0u8; len];
            stage.show(
                "a",
                Picture {
                    width: w,
                    height: h,
                    bgra,
                },
                &live,
            );
        }
        let old = at.elapsed().as_secs_f64() * 1000.0 / n as f64;
        let mut buffer = vec![0u8; len];
        let at = Instant::now();
        for _ in 0..n {
            if buffer.len() != len {
                buffer = vec![0u8; len];
            }
            stage.show_rgba("b", w, h, &mut buffer, &live);
        }
        let new = at.elapsed().as_secs_f64() * 1000.0 / n as f64;
        println!("blue first, new buffers: {old:.2} ms a picture; red first, kept: {new:.3} ms");
    }
}
