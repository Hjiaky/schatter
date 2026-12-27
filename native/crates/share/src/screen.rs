//! The share's thread: it looks at the screen, or the camera, as often as it is told and
//! hands over each look that is due as an encoded picture.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use schatter_video::camera::{Camera, Want};
use schatter_video::capture::Capturer;
use schatter_video::{Content, Encode, I420, Picture, Vp8Encoder, encode_or_fall_back};

use crate::{Codec, How, Options, Second, Taker};

/// Where a shared screen comes from. Each keeps what it saw last.
enum Screen {
    /// The screen, a monitor or a window, as this program reads it (X11,
    /// Windows).
    Read(Box<Capturer>),
    /// What the desktop's portal hands over (Wayland).
    #[cfg(target_os = "linux")]
    Portal(schatter_video::wayland::Portal),
    Camera(Camera),
}

impl Screen {
    /// The screen now, and whether it changed since the last look.
    fn look(&mut self) -> Result<(&Picture, bool), String> {
        match self {
            Screen::Read(capturer) => capturer.look(),
            #[cfg(target_os = "linux")]
            Screen::Portal(portal) => portal.look(),
            Screen::Camera(camera) => camera.look(),
        }
    }
}

/// How often a screen that does not change is sent all the same.
pub(crate) const STILL_EVERY: Duration = Duration::from_secs(1);

/// Looks that are encoded after one that found something new, where a
/// graphics card encodes: it may hand back each frame with a later picture
/// (`schatter_video` follows it 4 deep), and the last change of a screen
/// that then stands still is not to wait in it.
const FOLLOWED_BY: u32 = 3;

/// What the share's thread and its [`crate::Share`] both hold.
pub(crate) struct Told {
    pub stop: Arc<AtomicBool>,
    /// The next picture is to be a whole one.
    pub whole: AtomicBool,
    /// So is the next small one.
    pub whole_small: AtomicBool,
    /// Nobody takes pictures for now: nothing is looked at.
    pub paused: AtomicBool,
    /// Nothing is encoded, yet or any more ([`Options::unseen`]).
    pub unseen: AtomicBool,
    pub how: Mutex<How>,
}

impl Told {
    pub fn how(&self) -> How {
        // Nothing panics while it is held, and it is whole at any time.
        *self.how.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// What an encoder was made for: another of these is another encoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MadeFor {
    size: (u32, u32),
    codec: Codec,
    content: Content,
    /// Whether the graphics card was asked. Whether it encodes is another
    /// matter ([`Encode::hardware`]): one that has no encoder, or was
    /// left, is not asked at every look.
    card: bool,
}

impl MadeFor {
    /// For a screen of this size, shared as `how` says.
    fn of(how: &How, (width, height): (u32, u32)) -> Self {
        let (w, h) = how.most((width, height));
        Self {
            size: schatter_video::fitted_size(width, height, w, h),
            codec: how.codec,
            content: if how.motion {
                Content::Motion
            } else {
                Content::Sharp
            },
            // The cards' encoders make H.264.
            card: how.card && how.codec == Codec::H264,
        }
    }

    fn encoder(&self, how: &How) -> Result<Box<dyn Encode + Send>, String> {
        let (width, height) = self.size;
        let fps = how.fps as f32;
        match self.codec {
            Codec::Vp8 => Vp8Encoder::new(width, height, fps, how.bitrate)
                .map(|e| Box::new(e) as Box<dyn Encode + Send>),
            Codec::H264 => {
                schatter_video::encoder(width, height, fps, how.bitrate, self.card, self.content)
            }
        }
    }
}

/// The small pictures of a share, beside the large ones: an encoder of
/// their own, on the processor (a graphics card has room for so many, and
/// a small picture is soon made).
#[derive(Default)]
struct SmallOnes {
    encoder: Option<(MadeFor, Box<dyn Encode + Send>)>,
    picture: I420,
    sent: Option<Instant>,
    due: Option<Instant>,
    owed: bool,
}

impl SmallOnes {
    /// Takes one more look at the screen, `seen`; whether it `changed`.
    fn look(
        &mut self,
        how: &How,
        small: crate::Small,
        (seen, changed): (&Picture, bool),
        told: &Told,
        second: &mut Second,
        taker: &mut impl Taker,
    ) -> Result<(), String> {
        self.owed |= changed;
        let now = Instant::now();
        // Fewer of them than of looks. Each look that comes a little before
        // its time is it, or every other one would be missed.
        let early = Duration::from_micros(500_000 / u64::from(how.looks().max(1)));
        if self.due.is_some_and(|due| now + early < due) {
            return Ok(());
        }
        self.due = Some(next(self.due.unwrap_or(now), now, small.fps));
        // Of the size the large one is to have: where that is held smaller
        // for want of bits or time, this one stays as it is.
        let (w, h) = schatter_video::fitted_size(seen.width, seen.height, how.max.0, how.max.1);
        let side = w.min(h).max(1);
        let (by, of) = small.lines.map_or((1, 2), |lines| (lines.min(side), side));
        let part = |n: u32| (u64::from(n) * u64::from(by) / u64::from(of)).max(16) as u32;
        let how = How {
            max: (part(w), part(h)),
            scale: (1, 1),
            card: false,
            bitrate: small.bitrate,
            fps: small.fps,
            ..*how
        };
        let wanted = MadeFor::of(&how, (seen.width, seen.height));
        let whole = told.whole_small.swap(false, Ordering::Relaxed);
        let other = self
            .encoder
            .as_ref()
            .is_none_or(|(made, _)| *made != wanted);
        let old = self.sent.is_none_or(|at| at.elapsed() >= STILL_EVERY);
        if !(whole || self.owed || other || old) {
            return Ok(());
        }
        let began = Instant::now();
        let threads = schatter_video::threads_for(seen.width, seen.height);
        schatter_video::to_i420(seen, how.max.0, how.max.1, threads, &mut self.picture)?;
        second.fit_us += micros(began.elapsed());
        if other {
            self.encoder = Some((wanted, wanted.encoder(&how)?));
        }
        let Some((_, encoder)) = &mut self.encoder else {
            return Ok(());
        };
        if encoder.bitrate() != how.bitrate {
            let _ = encoder.set_bitrate(how.bitrate);
        }
        if encoder.fps() != how.fps as f32 {
            let _ = encoder.set_fps(how.fps as f32);
        }
        let began = Instant::now();
        let frame = encode_or_fall_back(encoder, &self.picture, whole || other, wanted.content)?;
        second.encode_us += micros(began.elapsed());
        self.owed = frame.is_empty();
        if !frame.is_empty() {
            second.small += 1;
            second.bytes += frame.len() as u64;
            (second.width, second.height) = wanted.size;
            self.sent = Some(Instant::now());
            taker.small_picture(wanted.codec, frame);
        }
        Ok(())
    }
}

/// Looks at the screen until `told.stop` is set or something fails, and
/// hands `taker` each look that is due as an encoded picture. Whatever
/// fails is told once, and ends it; to one that was told to stop nothing is
/// wrong any more.
pub(crate) fn run(options: Options, told: Arc<Told>, mut taker: impl Taker) {
    if let Err(why) = share(&options, &told, &mut taker)
        && !told.stop.load(Ordering::Relaxed)
    {
        taker.failed(why);
    }
}

/// Under Wayland (or when asked for) the desktop's portal lets the person
/// choose; elsewhere the screen, a monitor or a window, as the options say.
fn open(options: &Options, told: &Told, taker: &mut impl Taker) -> Result<Screen, String> {
    if let Some(id) = options.target.strip_prefix(crate::CAMERA) {
        let how = told.how().sane();
        let want = Want {
            width: how.max.0,
            height: how.max.1,
            fps: how.fps,
        };
        let wanted = || !told.stop.load(Ordering::Relaxed);
        return Camera::open(id, want, &wanted).map(Screen::Camera);
    }
    #[cfg(target_os = "linux")]
    if options.target == "portal" || schatter_video::wayland::is_wayland() {
        // What the desktop gave the last time: asked with again, so that
        // nobody is asked for the screen twice.
        let mut request = schatter_video::wayland::Request::new(options.pointer, told.stop.clone());
        request.restore = options.restore.clone();
        let portal = schatter_video::wayland::Portal::start(request)?;
        taker.restore(portal.restore_token());
        return Ok(Screen::Portal(portal));
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (told, taker);
    let mut capturer = Capturer::new()?;
    // What was chosen and is gone fails the share; it is never the whole
    // screen in its place.
    capturer.aim(&options.target, options.pointer)?;
    Ok(Screen::Read(Box::new(capturer)))
}

fn micros(d: Duration) -> u64 {
    u64::try_from(d.as_micros()).unwrap_or(u64::MAX)
}

fn share(options: &Options, told: &Told, taker: &mut impl Taker) -> Result<(), String> {
    let mut screen = open(options, told, taker)?;
    // A small picture of what is shared, once a second.
    let mut previewed: Option<Instant> = None;
    let mut encoder: Option<(MadeFor, Box<dyn Encode + Send>)> = None;
    let mut picture = I420::default();
    let mut small_ones: Option<SmallOnes> = None;
    // When a picture was handed on last, and whether the screen changed
    // since: a screen that has not changed is not encoded again, but once
    // a second, so that whoever watches knows the share is alive.
    let mut sent: Option<Instant> = None;
    let mut owed = true;
    let mut follow = 0;
    let mut second = Second::default();
    let mut since = Instant::now();
    let mut due = Instant::now();
    while !told.stop.load(Ordering::Relaxed) {
        if told.paused.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(100));
            (due, since) = (Instant::now(), Instant::now());
            (previewed, second) = (None, Second::default());
            continue;
        }
        let how = told.how().sane();
        let began = Instant::now();
        let (seen, changed) = screen.look()?;
        let looked = began.elapsed();
        owed |= changed;
        if changed {
            follow = FOLLOWED_BY;
        }
        if let Some((w, h)) = options.preview
            && previewed.is_none_or(|at| at.elapsed() >= options.preview_every)
        {
            previewed = Some(Instant::now());
            taker.preview(schatter_video::fit(seen, w, h));
        }
        if told.unseen.load(Ordering::Relaxed) {
            (encoder, small_ones) = (None, None);
            since = Instant::now();
            due = next(due, Instant::now(), how.looks());
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            continue;
        }
        match how.small {
            Some(small) => small_ones.get_or_insert_default().look(
                &how,
                small,
                (seen, changed),
                told,
                &mut second,
                taker,
            )?,
            None => small_ones = None,
        }
        if !how.large {
            // Nobody has use for it: its encoder is let go, and the first
            // one after this is a whole picture of a new one.
            encoder = None;
            sent = None;
            owed = true;
            if since.elapsed() >= Duration::from_secs(1) {
                since = Instant::now();
                (second.fps, second.codec) = (how.looks(), how.codec);
                // They are what the share sends, and what its time went on.
                second.pictures = second.small;
                taker.second(std::mem::take(&mut second));
            }
            due = next(due, Instant::now(), how.looks());
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            continue;
        }
        let wanted = MadeFor::of(&how, (seen.width, seen.height));
        let room = taker.room();
        // Asked for while there is no room, it is still to come after.
        let whole = room && told.whole.swap(false, Ordering::Relaxed);
        // The screen changed its size, or something else about the share
        // was chosen otherwise: a new encoder, which starts with a whole
        // picture.
        let other = encoder.as_ref().is_none_or(|(made, _)| *made != wanted);
        if !room {
            second.skipped += u32::from(owed || other);
        } else if whole || owed || other || sent.is_none_or(|at| at.elapsed() >= STILL_EVERY) {
            // To its size and to the encoder's colours in one pass, on a
            // few threads, into the picture that was there before.
            let began = Instant::now();
            let threads = schatter_video::threads_for(seen.width, seen.height);
            let (w, h) = how.most((seen.width, seen.height));
            schatter_video::to_i420(seen, w, h, threads, &mut picture)?;
            let fitted = began.elapsed();
            if other {
                // The one before is let go of first: a graphics card has
                // room for so many.
                drop(encoder.take());
                encoder = Some((wanted, wanted.encoder(&how)?));
            }
            if let Some((_, encoder)) = &mut encoder {
                // The encoder is told what changed, and goes on from the
                // picture it is at. One that will not be told goes on as
                // it was.
                if encoder.bitrate() != how.bitrate
                    && let Err(why) = encoder.set_bitrate(how.bitrate)
                {
                    log::debug!("the share keeps its bit rate: {why}");
                }
                if encoder.fps() != how.fps as f32
                    && let Err(why) = encoder.set_fps(how.fps as f32)
                {
                    log::debug!("the share keeps its frame rate: {why}");
                }
                let began = Instant::now();
                // A card that stops encoding is not the end of the share:
                // software takes over, from a whole picture.
                let whole = whole || other;
                let frame = encode_or_fall_back(encoder, &picture, whole, wanted.content)?;
                second.grab_us += micros(looked);
                second.fit_us += micros(fitted);
                second.encode_us += micros(began.elapsed());
                if frame.is_empty() {
                    // Left out to hold the bit rate: the next look at the
                    // screen is encoded, changed or not.
                    second.skipped += 1;
                    owed = true;
                } else {
                    second.pictures += 1;
                    second.bytes += frame.len() as u64;
                    // The encoder may have made a whole picture unasked (a
                    // graphics card's that was left is followed by one),
                    // or not yet the one asked for: what is said of the
                    // picture is what its bytes are.
                    let whole = wanted.codec.is_whole(&frame);
                    taker.picture(wanted.codec, frame, whole);
                    sent = Some(Instant::now());
                    // A graphics card's encoder may still owe the whole
                    // picture that was asked for (it comes a few frames
                    // later, or the card is left): then the next look is
                    // encoded too. The processor's never owes one.
                    owed = encoder.owes_whole();
                    if encoder.hardware() && !changed && follow > 0 {
                        follow -= 1;
                    }
                    owed |= encoder.hardware() && follow > 0;
                }
            }
        } else {
            second.still += 1;
        }
        if since.elapsed() >= Duration::from_secs(1) {
            since = Instant::now();
            (second.width, second.height) = wanted.size;
            (second.fps, second.codec) = (how.fps, wanted.codec);
            second.hardware = encoder.as_ref().is_some_and(|(_, e)| e.hardware());
            taker.second(std::mem::take(&mut second));
        }
        // The next look a picture's time after this one was due; after one
        // that took longer, from now, so that a slow moment is not made up
        // for with a burst.
        due = next(due, Instant::now(), how.fps);
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
    }
    Ok(())
}

/// When the look after the one that was due at `due` is, as of `now`.
fn next(due: Instant, now: Instant, fps: u32) -> Instant {
    (due + Duration::from_micros(1_000_000 / u64::from(fps.max(1)))).max(now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_are_even_and_a_slow_one_is_not_made_up_for() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        // In time: a picture's time after the last was due, not after it
        // was done.
        assert_eq!(next(at(0), at(3), 50), at(20));
        assert_eq!(next(at(20), at(39), 50), at(40));
        // One that took a second: at once, and then even again, without
        // the fifty that were missed.
        assert_eq!(next(at(40), at(1040), 50), at(1040));
        assert_eq!(next(at(1040), at(1043), 50), at(1060));
        // Nothing to divide by.
        assert_eq!(next(at(0), at(0), 0), at(1000));
    }

    #[test]
    fn an_encoder_is_made_anew_for_what_it_cannot_be_told() {
        let how = How {
            max: (1920, 1080),
            card: true,
            ..How::default()
        };
        let made = MadeFor::of(&how, (3840, 2160));
        assert_eq!(made.size, (1920, 1080));
        assert!(made.card);
        // Rates are told.
        for told in [
            How { fps: 60, ..how },
            How {
                bitrate: 200_000,
                ..how
            },
        ] {
            assert_eq!(MadeFor::of(&told, (3840, 2160)), made);
        }
        // At two thirds of what it would be sent at, whatever the screen.
        let held = How {
            scale: (2, 3),
            ..how
        };
        assert_eq!(MadeFor::of(&held, (3840, 2160)).size, (1280, 720));
        assert_eq!(MadeFor::of(&held, (1200, 600)).size, (800, 400));
        // VP8 is the processor's, whatever is asked.
        let vp8 = How {
            codec: Codec::Vp8,
            ..how
        };
        assert!(!MadeFor::of(&vp8, (3840, 2160)).card);
        assert_ne!(
            MadeFor::of(
                &How {
                    motion: true,
                    ..how
                },
                (3840, 2160)
            ),
            made
        );
    }
}
