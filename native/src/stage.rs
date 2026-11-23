//! The pictures of the screens being watched: put there by the threads
//! that decode them, taken by the window when it draws.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use gpui::RenderImage;
use image::{Frame, RgbaImage};
use schatter_video::Picture;

pub struct Shown {
    pub image: Arc<RenderImage>,
    pub width: u32,
    pub height: u32,
    /// Blue, green, red of the pixel in the middle (for the trace).
    centre: (u8, u8, u8),
}

/// By user: the newest picture of their screen.
#[derive(Clone, Default)]
pub struct Stage(Arc<Mutex<HashMap<String, Shown>>>);

/// Screens held at once. One is watched at a time; this is the end a
/// server cannot push past.
const MAX_SCREENS: usize = 8;

impl Stage {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Shown>> {
        // A thread that died holding it has left a map that is still a map.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Puts up a new picture of `user`'s screen, if it is still wanted
    /// (`live`). Says whether it did.
    pub fn show(&self, user: &str, picture: Picture, live: &std::sync::atomic::AtomicBool) -> bool {
        let (width, height) = (picture.width, picture.height);
        let at = (height as usize / 2 * width as usize + width as usize / 2) * 4;
        let centre = match picture.bgra.get(at..at + 3) {
            Some(px) => (px[0], px[1], px[2]),
            None => return false,
        };
        // GPUI draws BGRA out of what the image crate calls RGBA.
        let Some(buffer) = RgbaImage::from_raw(width, height, picture.bgra) else {
            return false;
        };
        let image = Arc::new(RenderImage::new(vec![Frame::new(buffer)]));
        let mut screens = self.lock();
        // Under the lock: whoever takes the picture down clears `live`
        // first, so it cannot come back after that.
        if !live.load(std::sync::atomic::Ordering::Relaxed) {
            return false;
        }
        if !screens.contains_key(user) && screens.len() >= MAX_SCREENS {
            return false;
        }
        screens.insert(
            user.to_owned(),
            Shown {
                image,
                width,
                height,
                centre,
            },
        );
        true
    }

    pub fn remove(&self, user: &str) {
        self.lock().remove(user);
    }

    /// The newest picture of `user`'s screen and its size.
    pub fn newest(&self, user: &str) -> Option<(Arc<RenderImage>, u32, u32)> {
        self.lock()
            .get(user)
            .map(|s| (s.image.clone(), s.width, s.height))
    }

    pub fn centre(&self, user: &str) -> Option<(u8, u8, u8)> {
        self.lock().get(user).map(|s| s.centre)
    }
}
