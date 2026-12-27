//! Cameras: which there are, and the picture of one, for a share that shows
//! a camera and not a screen (`schatter-share`).
//!
//! What is the system's is in `camera_linux.rs` (V4L2: the devices the
//! kernel lists) and `camera_windows.rs` (Media Foundation's source
//! reader). What is not is here: which of the sizes a camera offers is
//! taken, and how its pictures are read. A camera is the person's own
//! hardware, but what it hands over is bytes from a cable all the same:
//! nothing of it is taken at its word, and a picture that does not read is
//! left out.
//!
//! For tests, and for a machine without a camera, there is one that is
//! drawn: with `SCHATTER_CAMERA=test` in the environment it is the only one
//! listed.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

use crate::{MAX_DIMENSION, Picture, bgra_len, i420_to_bgra};

#[cfg(target_os = "linux")]
#[path = "camera_linux.rs"]
mod system;
#[cfg(windows)]
#[path = "camera_windows.rs"]
mod system;

/// A camera there is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// What it is asked for by, the same after it was unplugged and plugged
    /// in again where the system allows that.
    pub id: String,
    /// What it calls itself.
    pub name: String,
}

/// How large and how often its pictures are wanted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Want {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

/// Cameras listed at most, and characters of the name of one.
const MAX_CAMERAS: usize = 16;
const MAX_NAME: usize = 80;

/// Why there is no picture, as far as a person can do something about it.
/// What a camera fails with is text (a share's failure is); this reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// There is none.
    None,
    /// Another program has it.
    Busy,
    /// This program may not use it.
    Denied,
    /// It was there and is gone, or gives no pictures any more.
    Lost,
    Other,
}

const NONE: &str = "no camera";
const BUSY: &str = "the camera is in use";
const DENIED: &str = "the camera may not be used";
const LOST: &str = "the camera is gone";

impl Trouble {
    pub fn of(why: &str) -> Self {
        [
            (NONE, Trouble::None),
            (BUSY, Trouble::Busy),
            (DENIED, Trouble::Denied),
            (LOST, Trouble::Lost),
        ]
        .into_iter()
        .find(|(word, _)| why.starts_with(word))
        .map_or(Trouble::Other, |(_, trouble)| trouble)
    }
}

/// Whose turn it is with the cameras: whether this program has one open. A
/// camera belongs to one at a time, also within a program, and is free only
/// once whoever had it has really let go: that is on a thread of its own,
/// after it was told to stop. Whoever opens the next one waits for that,
/// rather than being told that "another application" has it.
static TAKEN: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

/// How long the one before may take.
const TURN_WITHIN: Duration = Duration::from_secs(5);

/// The turn, until it is dropped.
struct Turn(());

impl Turn {
    /// Waits for it, unless `wanted` says that nobody wants it any more.
    fn take(wanted: &dyn Fn() -> bool) -> Result<Self, String> {
        let (taken, freed) = &TAKEN;
        let since = Instant::now();
        let mut taken = taken.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if !wanted() {
                return Err("nobody wants the camera any more".into());
            }
            if !*taken {
                *taken = true;
                return Ok(Self(()));
            }
            if since.elapsed() >= TURN_WITHIN {
                return Err(BUSY.into());
            }
            taken = freed
                .wait_timeout(taken, Duration::from_millis(50))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        *TAKEN.0.lock().unwrap_or_else(|e| e.into_inner()) = false;
        TAKEN.1.notify_all();
    }
}

/// Whether the drawn camera stands in for the machine's.
fn drawn() -> bool {
    std::env::var("SCHATTER_CAMERA").as_deref() == Ok("test")
}

const DRAWN: &str = "test";

/// The cameras there are now, in the system's order. Asks the system each
/// time, which may take a moment: not for a thread that draws.
pub fn cameras() -> Vec<Found> {
    if drawn() {
        return vec![Found {
            id: DRAWN.into(),
            name: "Test picture".into(),
        }];
    }
    let mut found = system::cameras();
    found.truncate(MAX_CAMERAS);
    for camera in &mut found {
        let name: String = camera.name.chars().filter(|c| !c.is_control()).collect();
        camera.name = name.trim().chars().take(MAX_NAME).collect();
    }
    found
}

/// A camera that is on, for as long as this is held.
pub struct Camera(Source);

enum Source {
    System(Box<system::Camera>),
    Drawn {
        picture: Picture,
        began: Instant,
        fps: u32,
        last: u64,
    },
}

impl Camera {
    /// Turns on the camera `id`, or for an empty one the first there is.
    /// One that was chosen and is not there is not another in its place:
    /// whoever asked decides. One that this program still has open is waited
    /// for, for as long as `wanted` says that this is still to go on.
    pub fn open(id: &str, want: Want, wanted: &dyn Fn() -> bool) -> Result<Self, String> {
        if drawn() {
            let mut picture = Picture {
                width: want.width.clamp(16, 1920) & !1,
                height: want.height.clamp(16, 1080) & !1,
                bgra: Vec::new(),
            };
            draw(&mut picture, 0);
            return Ok(Self(Source::Drawn {
                picture,
                began: Instant::now(),
                fps: want.fps.clamp(1, 60),
                last: 0,
            }));
        }
        let turn = Turn::take(wanted)?;
        system::Camera::open(id, want, turn).map(|c| Self(Source::System(Box::new(c))))
    }

    /// Its newest picture, and whether that is another than at the last
    /// look. The first look waits for one.
    pub fn look(&mut self) -> Result<(&Picture, bool), String> {
        match &mut self.0 {
            Source::System(camera) => camera.look(),
            Source::Drawn {
                picture,
                began,
                fps,
                last,
            } => {
                let n = began.elapsed().as_millis() as u64 * u64::from(*fps) / 1000;
                let new = n != *last;
                if new {
                    *last = n;
                    draw(picture, n);
                }
                Ok((picture, new))
            }
        }
    }
}

/// The drawn camera's picture number `n`: a room in one colour, a face that
/// sways, and a mark in the upper left corner that says which way round it
/// is.
fn draw(picture: &mut Picture, n: u64) {
    let (w, h) = (picture.width as i64, picture.height as i64);
    picture.bgra.resize((w * h * 4) as usize, 255);
    let sway = ((n % 60) as i64 - 30).abs() * w / 600;
    let (cx, cy) = (w / 2 - w / 40 + sway, h * 45 / 100);
    let (rx, ry) = (w / 10, h * 22 / 100);
    for (at, px) in picture.bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (at as i64 % w, at as i64 / w);
        let within = |cx: i64, cy: i64, rx: i64, ry: i64| {
            let (dx, dy) = ((x - cx) * 1000 / rx.max(1), (y - cy) * 1000 / ry.max(1));
            dx * dx + dy * dy <= 1_000_000
        };
        *px = if within(cx - rx / 3, cy, rx / 9, ry / 9) || within(cx + rx / 3, cy, rx / 9, ry / 9)
        {
            [30, 30, 30, 255]
        } else if within(cx, cy, rx, ry) {
            [120, 160, 205, 255]
        } else if within(cx, h * 11 / 10, w / 4, h * 2 / 5) {
            [130, 80, 40, 255]
        } else if (w / 20..w / 6).contains(&x) && (h / 12..h / 4).contains(&y) {
            [60, 200, 240, 255]
        } else {
            [140, 150, 120, 255]
        };
    }
}

// ------------------------------------------------------- what they offer

/// How the pictures of a camera are laid out, in the order one is taken
/// where a camera offers the same size in several: what needs no decoding
/// first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Layout {
    /// Y and then U and V in pairs, at half the size each way.
    Nv12,
    /// Y, U, Y, V: two pixels in four bytes.
    Yuyv,
    /// Each picture a JPEG.
    Jpeg,
}

/// One of the sizes a camera offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Mode {
    pub layout: Layout,
    pub width: u32,
    pub height: u32,
    /// Pictures a second at most; 0 where it does not say.
    pub fps: u32,
}

/// Which of `modes` is taken for `want`: the one nearest in size that moves
/// (a camera offers its largest at a few pictures a second), then the one
/// that comes nearest to the rate, then the one that costs least to read.
pub(crate) fn choose(modes: &[Mode], want: Want) -> Option<Mode> {
    let enough = want.fps.min(15);
    modes
        .iter()
        .filter(|m| {
            (16..=MAX_DIMENSION).contains(&m.width) && (16..=MAX_DIMENSION).contains(&m.height)
        })
        .min_by_key(|m| {
            let fps = if m.fps == 0 { want.fps } else { m.fps };
            (
                fps < enough,
                m.width.abs_diff(want.width) + m.height.abs_diff(want.height),
                want.fps.saturating_sub(fps),
                m.layout,
            )
        })
        .copied()
}

// ------------------------------------------------------ reading pictures

/// Reads pictures of one camera, into buffers that are used again.
#[derive(Default)]
pub(crate) struct Reader {
    planes: Vec<u8>,
    jpeg: Vec<u8>,
}

impl Reader {
    /// `data` as a picture of `width`×`height`, whose rows are `stride`
    /// bytes apart (0: as long as they have to be). `Err` for one that is
    /// cut short or does not read.
    pub fn read(
        &mut self,
        layout: Layout,
        data: &[u8],
        (width, height): (u32, u32),
        stride: usize,
    ) -> Result<Picture, String> {
        let len = bgra_len(width, height)?;
        let (w, h) = (width as usize, height as usize);
        let short = || format!("a picture of {} bytes is cut short", data.len());
        let row = match layout {
            Layout::Jpeg => return self.read_jpeg(data, len, (width, height)),
            Layout::Yuyv => w.next_multiple_of(2) * 2,
            Layout::Nv12 => w.next_multiple_of(2),
        };
        let stride = stride.max(row);
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        self.planes.clear();
        self.planes.resize(w * h + 2 * cw * ch, 0);
        let (ys, chroma) = self.planes.split_at_mut(w * h);
        let (us, vs) = chroma.split_at_mut(cw * ch);
        let line = |at: usize| -> Option<&[u8]> {
            let from = at.checked_mul(stride)?;
            data.get(from..from.checked_add(row)?)
        };
        match layout {
            Layout::Yuyv => {
                for y in 0..h {
                    let from = line(y).ok_or_else(short)?;
                    for (to, px) in ys[y * w..(y + 1) * w]
                        .iter_mut()
                        .zip(from.iter().step_by(2))
                    {
                        *to = *px;
                    }
                    // The colours of every other row: 4:2:0, as they are sent.
                    if y % 2 == 0 {
                        let at = y / 2 * cw;
                        let pairs = from.as_chunks::<4>().0.iter();
                        for ((u, v), px) in us[at..at + cw]
                            .iter_mut()
                            .zip(&mut vs[at..at + cw])
                            .zip(pairs)
                        {
                            (*u, *v) = (px[1], px[3]);
                        }
                    }
                }
            }
            _ => {
                for y in 0..h {
                    ys[y * w..(y + 1) * w].copy_from_slice(&line(y).ok_or_else(short)?[..w]);
                }
                for y in 0..ch {
                    let from = line(h + y).ok_or_else(short)?;
                    let at = y * cw;
                    let pairs = from.as_chunks::<2>().0.iter();
                    for ((u, v), px) in us[at..at + cw]
                        .iter_mut()
                        .zip(&mut vs[at..at + cw])
                        .zip(pairs)
                    {
                        (*u, *v) = (px[0], px[1]);
                    }
                }
            }
        }
        i420_to_bgra(ys, us, vs, (w, cw, cw), width, height)
    }

    /// A picture that comes as a JPEG. Cameras leave out the Huffman tables
    /// every one of them uses, which a JPEG on its own may not: the decoder
    /// knows those tables, and is told by the mark some cameras put there.
    fn read_jpeg(&mut self, data: &[u8], len: usize, size: (u32, u32)) -> Result<Picture, String> {
        /// `AVI1` in an application segment of six bytes.
        const MARK: [u8; 9] = [0xff, 0xe0, 0, 7, b'A', b'V', b'I', b'1', 0];
        if stated_size(data) != Some(size) {
            return Err("a picture of another size than was agreed on".into());
        }
        self.jpeg.clear();
        self.jpeg
            .extend_from_slice(data.get(..2).unwrap_or_default());
        if !has_tables(data) {
            self.jpeg.extend_from_slice(&MARK);
        }
        self.jpeg
            .extend_from_slice(data.get(2..).unwrap_or_default());
        let options = DecoderOptions::default()
            .jpeg_set_out_colorspace(ColorSpace::BGRA)
            .set_max_width(MAX_DIMENSION as usize)
            .set_max_height(MAX_DIMENSION as usize);
        let jpeg = &self.jpeg;
        // A decoder that fails on what it is fed is a picture less, not a
        // share less.
        let decoded = catch_unwind(AssertUnwindSafe(|| {
            JpegDecoder::new_with_options(ZCursor::new(jpeg), options).decode()
        }));
        match decoded {
            Ok(Ok(bgra)) if bgra.len() == len => Ok(Picture {
                width: size.0,
                height: size.1,
                bgra,
            }),
            Ok(Ok(bgra)) => Err(format!("a JPEG of {} bytes unpacked", bgra.len())),
            Ok(Err(e)) => Err(format!("a JPEG that does not read: {e}")),
            Err(_) => Err("a JPEG the decoder fails on".into()),
        }
    }
}

/// A JPEG as a picture: one of a size this crate works with, whatever its
/// bytes are. For the stills of cameras, which come from other people.
pub fn read_jpeg(jpeg: &[u8]) -> Result<Picture, String> {
    let size = stated_size(jpeg).ok_or("not a JPEG")?;
    Reader::default().read(Layout::Jpeg, jpeg, size, 0)
}

/// The size a JPEG states, before anything of it is decoded.
fn stated_size(data: &[u8]) -> Option<(u32, u32)> {
    data.starts_with(&[0xff, 0xd8])
        .then(|| schatter_proto::jpeg_size(data))
        .flatten()
}

/// Whether a JPEG brings Huffman tables: a segment of them before its
/// picture data. Its segments are walked, each at least its header long.
fn has_tables(data: &[u8]) -> bool {
    let mut at = 2usize;
    while let Some(&[mark, kind, high, low]) = data.get(at..at + 4) {
        match (mark, kind) {
            (0xff, 0xc4) => return true,
            (0xff, 0xff) => at += 1,
            (0xff, 0xda) => return false,
            (0xff, _) => at += 2 + usize::from(u16::from_be_bytes([high, low])).max(2),
            _ => return false,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD: Want = Want {
        width: 1280,
        height: 720,
        fps: 30,
    };

    fn mode(layout: Layout, width: u32, height: u32, fps: u32) -> Mode {
        Mode {
            layout,
            width,
            height,
            fps,
        }
    }

    #[test]
    fn the_size_nearest_to_what_is_wanted_that_moves_is_taken() {
        // What a common camera offers: large in raw only slowly.
        let modes = [
            mode(Layout::Yuyv, 640, 480, 30),
            mode(Layout::Yuyv, 1280, 720, 10),
            mode(Layout::Jpeg, 640, 480, 30),
            mode(Layout::Jpeg, 1280, 720, 30),
            mode(Layout::Jpeg, 1920, 1080, 30),
        ];
        assert_eq!(choose(&modes, HD), Some(modes[3]));
        let small = Want {
            width: 640,
            height: 360,
            fps: 30,
        };
        // The same size either way: the one that needs no decoding.
        assert_eq!(choose(&modes, small), Some(modes[0]));
        // A camera that offers nothing that moves still gives a picture.
        assert_eq!(choose(&modes[1..2], HD), Some(modes[1]));
        // One that says nothing of its rate is believed to have it.
        let quiet = mode(Layout::Nv12, 1280, 720, 0);
        assert_eq!(choose(&[modes[3], quiet], HD), Some(quiet));
        assert_eq!(choose(&[], HD), None);
        for (w, h) in [(0, 0), (4, 4), (5000, 100), (u32::MAX, u32::MAX)] {
            assert_eq!(choose(&[mode(Layout::Yuyv, w, h, 30)], HD), None, "{w}x{h}");
        }
    }

    fn pixel(p: &Picture, x: u32, y: u32) -> [u8; 3] {
        let at = ((y * p.width + x) * 4) as usize;
        [p.bgra[at], p.bgra[at + 1], p.bgra[at + 2]]
    }

    fn near(a: [u8; 3], b: [u8; 3], by: u8) -> bool {
        a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= by)
    }

    /// Red on the left, blue on the right, as Y, U, V.
    const RED: [u8; 3] = [81, 90, 240];
    const BLUE: [u8; 3] = [41, 240, 110];

    #[test]
    fn raw_pictures_are_read_with_the_stride_they_come_in() {
        let (w, h) = (8usize, 4usize);
        let of = |x: usize| if x < w / 2 { RED } else { BLUE };
        for extra in [0, 6] {
            let mut yuyv = Vec::new();
            for _ in 0..h {
                for x in (0..w).step_by(2) {
                    let [y, u, v] = of(x);
                    yuyv.extend([y, u, y, v]);
                }
                yuyv.extend(vec![0; extra]);
            }
            let mut nv12 = Vec::new();
            for y in 0..h + h / 2 {
                for x in (0..w).step_by(2) {
                    let [l, u, v] = of(x);
                    nv12.extend(if y < h { [l, l] } else { [u, v] });
                }
                nv12.extend(vec![0; extra]);
            }
            for (layout, data, row) in [(Layout::Yuyv, &yuyv, w * 2), (Layout::Nv12, &nv12, w)] {
                let size = (w as u32, h as u32);
                let stride = if extra == 0 { 0 } else { row + extra };
                let p = Reader::default().read(layout, data, size, stride).unwrap();
                assert!(
                    near(pixel(&p, 1, 1), [0, 0, 254], 4),
                    "{:?}",
                    pixel(&p, 1, 1)
                );
                assert!(
                    near(pixel(&p, 6, 3), [255, 0, 0], 4),
                    "{:?}",
                    pixel(&p, 6, 3)
                );
                // Cut short anywhere: no picture, and nothing worse.
                for end in 0..data.len() - extra {
                    let cut = Reader::default().read(layout, &data[..end], size, stride);
                    assert!(cut.is_err(), "{layout:?} {end}");
                }
            }
        }
        let size = (u32::MAX, u32::MAX);
        assert!(
            Reader::default()
                .read(Layout::Yuyv, &[], size, usize::MAX)
                .is_err()
        );
        assert!(
            Reader::default()
                .read(Layout::Nv12, &[1; 64], (8, 4), usize::MAX)
                .is_err()
        );
    }

    /// A JPEG as `convert` writes one, 32×16, red and blue halves.
    const JPEG: &[u8] = include_bytes!("../tests/camera.jpg");

    /// The same as a camera sends it: without its Huffman tables.
    fn without_tables() -> Vec<u8> {
        let mut out = JPEG[..2].to_vec();
        let mut at = 2;
        loop {
            let len = 2 + usize::from(u16::from_be_bytes([JPEG[at + 2], JPEG[at + 3]]));
            let kind = JPEG[at + 1];
            if kind == 0xda {
                out.extend(&JPEG[at..]);
                return out;
            }
            if kind != 0xc4 {
                out.extend(&JPEG[at..at + len]);
            }
            at += len;
        }
    }

    #[test]
    fn a_jpeg_reads_with_and_without_the_tables_cameras_leave_out() {
        let bare = without_tables();
        assert!(has_tables(JPEG) && !has_tables(&bare));
        for jpeg in [JPEG, &bare] {
            let p = Reader::default()
                .read(Layout::Jpeg, jpeg, (32, 16), 0)
                .unwrap();
            assert!(
                near(pixel(&p, 4, 8), [0, 0, 254], 8),
                "{:?}",
                pixel(&p, 4, 8)
            );
            assert!(
                near(pixel(&p, 28, 8), [254, 0, 0], 8),
                "{:?}",
                pixel(&p, 28, 8)
            );
        }
        // Another size than was agreed on is refused before it is unpacked.
        assert!(
            Reader::default()
                .read(Layout::Jpeg, JPEG, (32, 32), 0)
                .is_err()
        );
    }

    #[test]
    fn a_damaged_jpeg_is_a_picture_less_and_nothing_worse() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as usize
        };
        let mut reader = Reader::default();
        for whole in [JPEG.to_vec(), without_tables()] {
            for end in 0..whole.len() {
                let _ = reader.read(Layout::Jpeg, &whole[..end], (32, 16), 0);
            }
            for _ in 0..3000 {
                let mut bad = whole.clone();
                for _ in 0..1 + next() % 6 {
                    let at = next() % bad.len();
                    bad[at] = next() as u8;
                }
                if let Ok(p) = reader.read(Layout::Jpeg, &bad, (32, 16), 0) {
                    assert_eq!(p.bgra.len(), 32 * 16 * 4);
                }
            }
        }
    }

    #[test]
    fn trouble_is_read_out_of_what_a_camera_failed_with() {
        assert_eq!(Trouble::of(NONE), Trouble::None);
        assert_eq!(Trouble::of(&format!("{BUSY}: EBUSY")), Trouble::Busy);
        assert_eq!(Trouble::of(&format!("{DENIED}: EACCES")), Trouble::Denied);
        assert_eq!(Trouble::of(&format!("{LOST}: ENODEV")), Trouble::Lost);
        assert_eq!(Trouble::of("the encoder"), Trouble::Other);
    }
}
