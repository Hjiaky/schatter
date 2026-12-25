//! The pictures out of cases as this program keeps them. What they are and
//! how they are drawn is the crate `schatter-skin` (`crates/skin`), which
//! the Android app draws with too; here is the thread that makes them
//! ([`Painter`]), a few at a time, and the [`MAX_KEPT`] the window keeps.

use std::collections::HashMap;
use std::sync::mpsc;

use rune::Pixels;
pub use schatter_skin::*;

// ------------------------------------------------------------ painting

/// Pictures the window keeps, and the bytes of all of them; beyond either
/// the one drawn longest ago goes. The bytes are what costs (128 of the
/// largest, 600 × 192 × 4). The number has to hold everything one drawing
/// asks for: an opening's strip and a shelf several windows tall, some two
/// hundred small ones. With fewer, each drawing would push out what the
/// next one shows, and all of them would flicker.
pub const MAX_KEPT: usize = 1024;
pub const MAX_KEPT_BYTES: usize = 128 * 600 * 192 * 4;
/// Pictures waiting to be made: one more is asked for at a later drawing.
pub const MAX_WAITING: usize = 32;

/// A picture asked for: what, how large, and whether its foil is in it
/// (else the window draws it, moving).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Wanted {
    pub look: Look,
    pub w: u32,
    pub h: u32,
    pub foil: bool,
    /// Whether it is one among many: see [`paint`].
    pub small: bool,
}

impl Wanted {
    /// The bytes of the picture once it is made.
    fn bytes(&self) -> usize {
        self.w.clamp(1, MAX_SIDE.0) as usize * self.h.clamp(1, MAX_SIDE.1) as usize * 4
    }
}

type Job = (Wanted, Pixels);

/// The pictures out of cases the window has, and the thread that makes
/// them. Asked for while drawing (hence `&mut` through a cell in the
/// window): a picture asked for is an empty [`Pixels`] at once, which the
/// thread fills, and the window is drawn again by Rune when it is.
#[derive(Default)]
pub struct Painter {
    /// Each with when it was last asked for, by `clock`.
    known: HashMap<Wanted, (Pixels, u64)>,
    bytes: usize,
    clock: u64,
    jobs: Option<mpsc::SyncSender<Job>>,
    /// The thread could not be started: nothing is asked of it again.
    broken: bool,
}

impl Painter {
    /// The picture `wanted`, empty until it is made. `None` when there is
    /// no room to ask for it now: it is asked for at a later drawing.
    pub fn want(&mut self, wanted: Wanted) -> Option<Pixels> {
        self.clock += 1;
        if let Some((pixels, used)) = self.known.get_mut(&wanted) {
            *used = self.clock;
            return Some(pixels.clone());
        }
        let pixels = Pixels::new();
        if !self.ask(wanted.clone(), pixels.clone()) {
            return None;
        }
        self.bytes += wanted.bytes();
        while self.known.len() >= MAX_KEPT || self.bytes > MAX_KEPT_BYTES {
            let oldest = self.known.iter().min_by_key(|(_, (_, used))| *used);
            let Some(oldest) = oldest.map(|(wanted, _)| wanted.clone()) else {
                break;
            };
            self.known.remove(&oldest);
            self.bytes -= oldest.bytes();
        }
        self.known.insert(wanted, (pixels.clone(), self.clock));
        Some(pixels)
    }

    fn ask(&mut self, wanted: Wanted, pixels: Pixels) -> bool {
        if self.broken {
            return false;
        }
        if self.jobs.is_none() {
            let (tx, rx) = mpsc::sync_channel::<Job>(MAX_WAITING);
            let started = std::thread::Builder::new()
                .name("skins".into())
                .spawn(move || {
                    while let Ok((wanted, pixels)) = rx.recv() {
                        let Wanted { foil, small, .. } = wanted;
                        if let Some(rgba) = paint(&wanted.look, wanted.w, wanted.h, foil, small) {
                            let (w, h) =
                                (wanted.w.clamp(1, MAX_SIDE.0), wanted.h.clamp(1, MAX_SIDE.1));
                            pixels.set(w, h, rgba);
                        }
                    }
                });
            if started.is_err() {
                self.broken = true;
                return false;
            }
            self.jobs = Some(tx);
        }
        self.jobs
            .as_ref()
            .is_some_and(|jobs| jobs.try_send((wanted, pixels)).is_ok())
    }

    /// How many pictures are kept.
    #[cfg(test)]
    pub fn kept(&self) -> usize {
        self.known.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(seed: u32, w: u32, h: u32) -> Wanted {
        Wanted {
            look: Look::of_item(0, seed, 0).unwrap(),
            w,
            h,
            foil: true,
            small: false,
        }
    }

    /// A painter whose pictures are taken by nobody: what it keeps does
    /// not hang on how fast they are made.
    fn unpainted() -> (Painter, mpsc::Receiver<Job>) {
        let (tx, rx) = mpsc::sync_channel(MAX_KEPT * 4);
        let painter = Painter {
            jobs: Some(tx),
            ..Painter::default()
        };
        (painter, rx)
    }

    #[test]
    fn the_painter_keeps_no_more_than_its_share() {
        // Many small ones, by their number; large ones, by their bytes.
        for (w, h) in [(4, 2), (600, 192)] {
            let (mut painter, _jobs) = unpainted();
            for seed in 0..(MAX_KEPT as u32 * 3) {
                assert!(painter.want(wanted(seed, w, h)).is_some());
                assert!(painter.kept() <= MAX_KEPT);
                let bytes: usize = painter.known.keys().map(Wanted::bytes).sum();
                assert_eq!(bytes, painter.bytes);
                assert!(bytes <= MAX_KEPT_BYTES);
            }
            assert!(painter.kept() >= 128);
        }
    }

    /// What one drawing asks for is still there at the next: the strip of
    /// an opening (54 as it flies past, 15 at their size) and the shelf
    /// under it, five windows of rows on a large screen at twice the
    /// density. (With room for 128 in all, each drawing pushed out what
    /// the next one showed, and the whole shelf flickered.)
    #[test]
    fn what_is_drawn_together_is_kept_together() {
        let (mut painter, _jobs) = unpainted();
        let drawing: Vec<Wanted> = (0..54)
            .map(|n| wanted(n, 75, 26))
            .chain((0..15).map(|n| wanted(n, 300, 104)))
            .chain((1000..1200).map(|n| wanted(n, 282, 90)))
            .chain([wanted(1, 600, 192)])
            .collect();
        for w in &drawing {
            painter.want(w.clone()).unwrap();
        }
        assert!(drawing.iter().all(|w| painter.known.contains_key(w)));
        // The one drawn longest ago goes first.
        painter.want(drawing[0].clone()).unwrap();
        while painter.known.contains_key(&drawing[1]) {
            let n = 5000 + painter.clock as u32;
            painter.want(wanted(n, 600, 192)).unwrap();
        }
        assert!(painter.known.contains_key(&drawing[0]));
    }

    /// A tile a pixel wide, as one is for a moment while the window lays
    /// it out: resvg asserted on flames that small and the thread that
    /// makes the pictures was gone, every picture after it with it.
    #[test]
    fn a_picture_a_pixel_wide_leaves_the_painter_painting() {
        let flames = Look {
            tier: 2,
            seed: "8ff34739".into(),
            heat: 0,
        };
        assert_eq!(flames.facts().0, "flames");
        for (w, h) in [(1, 1), (1, 2), (2, 1), (3, 3), (4, 4), (0, 0)] {
            let rgba = paint(&flames, w, h, true, false).expect("drawn");
            assert_eq!(rgba.len(), (w.max(1) * h.max(1) * 4) as usize, "{w}x{h}");
        }
        let mut painter = Painter::default();
        let small = painter
            .want(Wanted {
                look: flames.clone(),
                w: 1,
                h: 2,
                foil: true,
                small: false,
            })
            .unwrap();
        let after = painter
            .want(Wanted {
                look: flames,
                w: 60,
                h: 20,
                foil: true,
                small: false,
            })
            .unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while after.size() != (60, 20) {
            assert!(std::time::Instant::now() < until, "the painter stopped");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(small.size(), (1, 2));
    }
}
