//! A stand-in for a decoder: a thread that hands over a new 1920 × 1080
//! picture 60 times a second, each in a buffer of its own, as decoded
//! frames arrive. What is measured is what it costs to show them.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::{Duration, Instant};

use gpui::RenderImage;
use image::{Frame, RgbaImage};

pub const WIDTH: u32 = 1920;
pub const HEIGHT: u32 = 1080;

pub struct Source {
    pictures: Receiver<Arc<RenderImage>>,
    stop: Arc<AtomicBool>,
}

impl Source {
    pub fn start() -> Self {
        // A decoder does not wait for the screen: what is not taken in
        // time is dropped at the source.
        let (tx, pictures) = sync_channel(4);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        std::thread::spawn(move || {
            let began = Instant::now();
            let mut n = 0u32;
            while !stopped.load(Ordering::Relaxed) {
                let _ = tx.try_send(Arc::new(RenderImage::new(vec![Frame::new(picture(n))])));
                n += 1;
                let due = began + Duration::from_micros(u64::from(n) * 1_000_000 / 60);
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
            }
        });
        Self { pictures, stop }
    }

    /// The newest picture, if one came since the last call, and how many
    /// older ones were passed over to get to it.
    pub fn newest(&self) -> (Option<Arc<RenderImage>>, u64) {
        let mut newest = None;
        let mut skipped = 0;
        while let Ok(picture) = self.pictures.try_recv() {
            if newest.replace(picture).is_some() {
                skipped += 1;
            }
        }
        (newest, skipped)
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Picture `n`, in the BGRA byte order GPUI wants: a gradient, a bar that
/// moves across, and a counter in blocks along the top.
fn picture(n: u32) -> RgbaImage {
    let (w, h) = (WIDTH as usize, HEIGHT as usize);
    let bar = (n as usize * 16) % w;
    let mut row = vec![0u8; w * 4];
    for x in 0..w {
        let on_bar = x.abs_diff(bar) < 40;
        let px = &mut row[x * 4..x * 4 + 4];
        px[0] = if on_bar { 255 } else { (x * 255 / w) as u8 };
        px[1] = if on_bar { 255 } else { 60 };
        px[2] = if on_bar {
            255
        } else {
            255 - (x * 255 / w) as u8
        };
        px[3] = 255;
    }
    let mut data = vec![0u8; w * h * 4];
    for (y, line) in data.chunks_exact_mut(w * 4).enumerate() {
        line.copy_from_slice(&row);
        if y < 60 {
            // The frame number in binary, sixteen blocks of 120 pixels.
            for (x, px) in line.chunks_exact_mut(4).enumerate() {
                let bit = 15 - x / 120;
                let v = if n >> bit & 1 == 1 { 235 } else { 20 };
                px[..3].fill(v);
            }
        }
    }
    RgbaImage::from_raw(WIDTH, HEIGHT, data).expect("a buffer of the right size")
}
