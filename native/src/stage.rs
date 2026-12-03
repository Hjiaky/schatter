//! The pictures of the screens being watched: put there by the threads
//! that decode them, drawn by the window.
//!
//! Each screen has one [`Pixels`], which Rune draws wherever the window
//! put it and draws again when a new picture is set, without the window
//! being asked. The window itself is woken only when a screen comes, goes
//! or changes its size, since then it has something else to lay out.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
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

    /// Puts up a new picture of `user`'s screen, if it is still wanted
    /// (`live`). Says whether it did.
    pub fn show(&self, user: &str, picture: Picture, live: &std::sync::atomic::AtomicBool) -> bool {
        // Not wanted any more: none of the work below is done for it. (It
        // is asked again under the lock, where the answer counts.)
        if !live.load(Ordering::Relaxed) {
            return false;
        }
        let (width, height) = (picture.width, picture.height);
        // A picture that is not as large as it says is not drawn.
        let mut rgba = picture.bgra;
        let bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4));
        if width == 0 || height == 0 || bytes != Some(rgba.len()) {
            return false;
        }
        // Within the picture, now that its size is known to be true.
        let at = (height as usize / 2 * width as usize + width as usize / 2) * 4;
        let centre = match rgba.get(at..at + 3) {
            Some(px) => (px[0], px[1], px[2]),
            None => return false,
        };
        // The decoders give blue first, Rune takes red first; and a screen
        // has nothing behind it to show through.
        for px in rgba.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
            px[3] = 255;
        }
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
                    shown.pixels.set(width, height, rgba);
                    (shown.width, shown.height, shown.centre) = (width, height, centre);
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
    use std::sync::atomic::AtomicBool;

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
}
