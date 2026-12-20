//! The share's thread: it looks at the screen at an even pace and hands
//! over each look that is due as an encoded picture.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use schatter_video::capture::Capturer;
use schatter_video::{Content, Picture, ScreenEncoder};

use crate::{Options, Taker};

/// Where a shared screen comes from.
enum Screen {
    /// X11, which keeps what it read and reads again only what was drawn.
    #[cfg(target_os = "linux")]
    X11(Box<Capturer>),
    /// Windows' screen, each look a picture of its own, compared here with
    /// the one before.
    #[cfg(windows)]
    Windows(Box<Capturer>, Picture),
    #[cfg(target_os = "linux")]
    Portal(schatter_video::wayland::Portal),
}

impl Screen {
    fn new(capturer: Capturer) -> Self {
        #[cfg(target_os = "linux")]
        return Screen::X11(Box::new(capturer));
        #[cfg(windows)]
        return Screen::Windows(
            Box::new(capturer),
            Picture {
                width: 0,
                height: 0,
                bgra: Vec::new(),
            },
        );
    }

    /// The screen now, and whether it changed since the last look.
    fn look(&mut self) -> Result<(&Picture, bool), String> {
        match self {
            #[cfg(target_os = "linux")]
            Screen::X11(capturer) => capturer.look(),
            #[cfg(windows)]
            Screen::Windows(capturer, last) => {
                let picture = capturer.grab()?;
                let changed = picture != *last;
                *last = picture;
                Ok((&*last, changed))
            }
            #[cfg(target_os = "linux")]
            Screen::Portal(portal) => portal.look(),
        }
    }
}

/// How often a screen that does not change is sent all the same.
pub(crate) const STILL_EVERY: Duration = Duration::from_secs(1);

/// When the looks at a shared screen are due: a whole number of pictures
/// after the start, so that they leave at even intervals. A look that took
/// too long is not made up for: the next one is due at the next whole
/// picture from now, never at once, and there is no burst after it.
struct Pace {
    began: Instant,
    /// Microseconds from one picture to the next.
    per: u64,
    n: u64,
}

impl Pace {
    fn new(fps: u32, began: Instant) -> Self {
        Self {
            began,
            per: 1_000_000 / u64::from(fps.max(1)),
            n: 0,
        }
    }

    /// When the next look is due, as of `now`.
    fn next(&mut self, now: Instant) -> Instant {
        let passed = now.saturating_duration_since(self.began).as_micros() as u64;
        self.n = self.n.max(passed / self.per) + 1;
        self.began + Duration::from_micros(self.n * self.per)
    }
}

/// What the share's thread and its [`crate::Share`] both hold.
pub(crate) struct Told {
    pub stop: Arc<AtomicBool>,
    /// The next picture is to be a whole one.
    pub whole: Arc<AtomicBool>,
    /// Bits a second, as last asked for.
    pub bitrate: Arc<AtomicU32>,
}

/// Looks at the screen as often as `options` say and hands `taker` each
/// look that is due as an encoded picture, until `told.stop` is set or
/// something fails. Whatever fails is told once, and ends it.
pub(crate) fn run(options: Options, told: Told, mut taker: impl Taker) {
    if let Err(why) = share(&options, &told, &mut taker) {
        taker.failed(why);
    }
}

fn share(options: &Options, told: &Told, taker: &mut impl Taker) -> Result<(), String> {
    // Under Wayland (or when asked for) the desktop's portal lets the
    // person choose; elsewhere the X11 screen, a monitor or a window, as
    // the options say.
    #[cfg(target_os = "linux")]
    let wayland = options.target == "portal" || schatter_video::wayland::is_wayland();
    #[cfg(not(target_os = "linux"))]
    let wayland = false;
    let mut screen = if wayland {
        #[cfg(target_os = "linux")]
        {
            Screen::Portal(schatter_video::wayland::Portal::start(options.pointer)?)
        }
        #[cfg(not(target_os = "linux"))]
        unreachable!("no portal here")
    } else {
        let mut capturer = Capturer::new()?;
        // What was chosen and is gone fails the share; it is never the
        // whole screen in its place.
        capturer.aim(&options.target, options.pointer)?;
        Screen::new(capturer)
    };
    let fps = options.fps.clamp(1, 60);
    let content = if options.motion {
        Content::Motion
    } else {
        Content::Sharp
    };
    // A small picture of what is shared, once a second.
    let mut previewed: Option<Instant> = None;
    // The encoder, and the bit rate it was made with: it goes below that
    // while it runs, and not above.
    let mut encoder: Option<(ScreenEncoder, u32)> = None;
    let mut bitrate = told.bitrate.load(Ordering::Relaxed);
    // When a picture was encoded last, and whether the screen changed
    // since: a screen that has not changed is not encoded again, but once
    // a second, so that whoever watches knows the share is alive.
    let mut sent: Option<Instant> = None;
    let mut owed = true;
    let mut pace = Pace::new(fps, Instant::now());
    while !told.stop.load(Ordering::Relaxed) {
        let (picture, changed) = screen.look()?;
        owed |= changed;
        let whole = told.whole.swap(false, Ordering::Relaxed);
        let due = whole || owed || sent.is_none_or(|at| at.elapsed() >= STILL_EVERY);
        if due {
            // Made smaller where the options say; a screen shared at its
            // own size is encoded where it lies, not copied.
            let (max_w, max_h) = (options.max.0.max(2), options.max.1.max(2));
            let fits = picture.width <= max_w
                && picture.height <= max_h
                && picture.width % 2 == 0
                && picture.height % 2 == 0;
            let smaller;
            let picture = if fits {
                picture
            } else {
                smaller = schatter_video::fit(picture, max_w, max_h);
                &smaller
            };
            if let Some((w, h)) = options.preview
                && previewed.is_none_or(|at| at.elapsed() > Duration::from_secs(1))
            {
                previewed = Some(Instant::now());
                taker.preview(schatter_video::fit(picture, w, h));
            }
            let size = (picture.width, picture.height);
            let mut whole = whole;
            let asked = told.bitrate.load(Ordering::Relaxed);
            if asked != bitrate {
                bitrate = asked;
                match &mut encoder {
                    // Less than it was made for: from the next picture on,
                    // in the same stream.
                    Some((encoder, made_with)) if bitrate <= *made_with => {
                        encoder.set_bitrate(bitrate);
                    }
                    // More takes a new stream.
                    _ => encoder = None,
                }
            }
            if encoder.as_ref().map(|(encoder, _)| encoder.size()) != Some(size) {
                // The screen changed its size (or more bits were asked
                // for): a new encoder, which starts with a whole picture.
                // The graphics card's where it has one, the processor
                // otherwise.
                encoder = Some((
                    ScreenEncoder::with(size.0, size.1, fps as f32, bitrate, content)?,
                    bitrate,
                ));
                whole = true;
            }
            if let Some((encoder, _)) = &mut encoder {
                let frame = encoder.encode(picture, whole)?;
                if frame.is_empty() {
                    // Left out to hold the bit rate: the next look at the
                    // screen is encoded, changed or not.
                    owed = true;
                } else {
                    // The encoder may have made a whole picture unasked
                    // (a graphics card's that was left is followed by
                    // one), or not yet the one asked for: what is said
                    // of the picture is what its bytes are.
                    let whole = schatter_video::is_keyframe(&frame);
                    taker.picture(frame, whole);
                    sent = Some(Instant::now());
                    // A graphics card's encoder may still owe the whole
                    // picture that was asked for (it comes a few frames
                    // later, or the card is left): then the next look is
                    // encoded too. The processor's never owes one.
                    owed = encoder.owes_whole();
                }
            }
        }
        let next = pace.next(Instant::now());
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_look_at_the_screen_is_not_made_up_for() {
        let began = Instant::now();
        let at = |ms: u64| began + Duration::from_millis(ms);
        let per = Duration::from_micros(1_000_000 / 60);
        // On time: one picture after the other.
        let mut pace = Pace::new(60, began);
        assert_eq!(pace.next(at(2)), began + per);
        assert_eq!(
            pace.next(began + per + Duration::from_millis(2)),
            began + per * 2
        );
        // Each look and its encoding take 20 ms, longer than a picture at 60
        // a second: every look is due at a whole picture from the start,
        // never in the past (no burst), and never less than a picture after
        // the one before.
        let mut pace = Pace::new(60, began);
        let mut now = began;
        let mut dues = Vec::new();
        for _ in 0..30 {
            now += Duration::from_millis(20);
            let due = pace.next(now);
            assert!(
                due > now,
                "{:?} is not after {:?}",
                due - began,
                now - began
            );
            assert_eq!((due - began).as_micros() % per.as_micros(), 0);
            dues.push(due);
            now = due;
        }
        for pair in dues.windows(2) {
            assert_eq!(pair[1] - pair[0], per * 2, "evenly, every other picture");
        }
        // One look that took a whole second is followed by the next picture
        // from then on, not by the sixty that were missed.
        let mut pace = Pace::new(60, began);
        let due = pace.next(at(1000));
        assert!(due > at(1000) && due <= at(1000) + per);
        assert!(pace.next(due) > due);
    }
}
