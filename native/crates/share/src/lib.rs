//! A screen shared: looked at, encoded, and handed to whoever asked,
//! with its sound. How the pictures and the sound travel is the caller's
//! business; nothing here knows of a server, a call or a window.
//!
//! [`Share::start`] takes [`Options`] (what is shared), a [`How`] (how
//! large, how often, in what), a [`Taker`] for the pictures and a function
//! for the sound, and starts a thread named `share` that looks at the
//! screen. How it is shared may change while it runs ([`Share::set`]):
//! rates go on in the same stream, a new size, codec or encoder begins one
//! with a whole picture. A look is encoded when the screen changed, when a
//! whole picture was asked for ([`Share::whole_picture`]), or once a second,
//! so that whoever watches a still screen knows the share is alive.
//! Pictures are H.264 as `schatter_video`'s encoders give them (Annex B, one
//! access unit each), or VP8. The one failure that ends a share is told to
//! [`Taker::failed`]: a target that is not there (never the whole screen in
//! its place), a screen that cannot be read, an encoder that cannot be
//! made. A graphics card's encoder that fails is none: the processor goes
//! on.
//!
//! The sound is what the screen plays, in frames of 20 ms ([`FRAME`]
//! stereo pairs at 48 kHz, interleaved `f32`), as it is read: on Linux
//! from a PipeWire sink every other program is linked into, or only those
//! picked; on Windows from WASAPI's process loopback. Either leaves this
//! program's own sound out (Windows since 10 2004; before, it is all that
//! is played). Where it is not to be had the share goes on without
//! ([`Share::has_sound`]).
//!
//! Nothing is queued here. The taker is called on the share's thread and
//! the sound's function on the sound's, and what they do not take at once
//! is theirs to drop: a taker that waits holds up the next look at the
//! screen and nothing else, and nothing grows. [`Share::queued`] is a
//! taker for whoever would rather receive: queues with an end, pictures
//! and sound that found theirs full counted and dropped.
//!
//! A camera is shared the same way ([`CAMERA`] and its id as the target): it
//! is looked at, encoded and handed on by the same loop, without a sound. It
//! can be looked at before anything of it is encoded
//! ([`Options::unseen`], [`Share::seen`]).
//!
//! What can be shared is listed by `schatter_video`, where the capture
//! is: [`targets`] and [`Target`] are handed on from there, and a
//! target's key (`screen`, `monitor:<n>`, `window:<id>`; `portal` for the
//! desktop's own dialog under Wayland) is what [`Options::target`] takes.

#[cfg(any(windows, test))]
mod pcm;
#[cfg(windows)]
mod process_loopback;
mod screen;
#[cfg(target_os = "linux")]
#[path = "sound_linux.rs"]
mod sound;
#[cfg(windows)]
#[path = "sound_windows.rs"]
mod sound;
#[cfg(any(windows, test))]
mod stereo48;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

pub use schatter_video::Picture;
pub use schatter_video::camera::{Found, Trouble, cameras};
pub use schatter_video::capture::{Target, choose, targets};
pub use sound::ShareSound;
#[cfg(target_os = "linux")]
pub use sound::{Program, finish, playing};

/// Programs whose sound a share carries, at most, and the characters of a
/// program's name: more or longer ones are not listed.
pub const MAX_PROGRAMS: usize = 32;
pub const MAX_PROGRAM_NAME: usize = 80;

/// The programs whose sound is heard, by name; `None` for every program.
/// Only Linux can tell them apart.
pub type Pick = Option<Vec<String>>;

/// Samples per channel in a frame of the screen's sound: 20 ms at 48 kHz.
pub const FRAME: usize = 960;

/// What a target that is a camera begins with; its id follows
/// ([`cameras`]), none for the first there is.
pub const CAMERA: &str = "camera:";

/// What is shared: a share with another of these is another share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// A target's key: `screen`, `monitor:<n>`, `window:<id>`, or
    /// `portal` for the desktop's own dialog (Wayland, where it is the
    /// only way whatever this says).
    pub target: String,
    /// The pointer too.
    pub pointer: bool,
    /// What the desktop gave to be asked with again ([`Taker::restore`]),
    /// so that the person is not asked twice (Wayland).
    pub restore: Option<String>,
    /// The screen's sound too.
    pub sound: bool,
    /// Whose sound that is; see [`Share::hear`].
    pub programs: Pick,
    /// The size a small picture of what is shared fits into, handed to
    /// [`Taker::preview`] every [`Options::preview_every`]; `None` for none.
    pub preview: Option<(u32, u32)>,
    pub preview_every: Duration,
    /// Only the small picture is made at first, and nothing encoded, until
    /// [`Share::seen`]: a camera is looked at before others see it.
    pub unseen: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            target: "screen".into(),
            pointer: true,
            restore: None,
            sound: false,
            programs: None,
            preview: None,
            preview_every: Duration::from_secs(1),
            unseen: false,
        }
    }
}

/// What the pictures are encoded in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Codec {
    #[default]
    H264,
    /// For someone who cannot show H.264: on the processor alone.
    Vp8,
}

impl Codec {
    /// Whether an encoded picture is a whole one, as its bytes say it.
    pub fn is_whole(self, frame: &[u8]) -> bool {
        match self {
            Codec::H264 => schatter_video::is_keyframe(frame),
            // The first bit of a VP8 frame (RFC 6386, 9.1).
            Codec::Vp8 => frame.first().is_some_and(|b| b & 1 == 0),
        }
    }
}

/// How it is shared, from the next picture on ([`Share::set`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct How {
    /// Looks at the screen a second: 1 to 60.
    pub fps: u32,
    /// The widest and highest a picture is; a larger screen is made
    /// smaller, keeping its shape.
    pub max: (u32, u32),
    /// What part of the size it would have a picture is sent at: `(2, 3)`
    /// is two thirds of its width and height.
    pub scale: (u32, u32),
    /// Bits a second the encoder aims for.
    pub bitrate: u32,
    /// Moving pictures (games, video) rather than sharp ones (text, code).
    pub motion: bool,
    /// On the graphics card, where it has an encoder that does what it
    /// should (`schatter_video::hardware_encoder`).
    pub card: bool,
    pub codec: Codec,
    /// Whether the picture itself is made: not while everyone who watches
    /// has use for the small one only.
    pub large: bool,
    /// A small one beside it, for who has no use or no line for more; made
    /// from the same look.
    pub small: Option<Small>,
}

/// The small picture of a share.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Small {
    /// How many lines it has, along the shorter side, whatever the large one
    /// comes with (a camera gives what it can, not what was asked of it);
    /// half of the large one's where that is not said.
    pub lines: Option<u32>,
    pub fps: u32,
    pub bitrate: u32,
}

impl Default for How {
    fn default() -> Self {
        Self {
            fps: 15,
            max: (1920, 1080),
            scale: (1, 1),
            bitrate: 2_500_000,
            motion: false,
            card: false,
            codec: Codec::H264,
            large: true,
            small: None,
        }
    }
}

impl How {
    /// The same, held to what it may be.
    fn sane(self) -> Self {
        let (by, of) = self.scale;
        Self {
            fps: self.fps.clamp(1, 60),
            max: (self.max.0.max(2), self.max.1.max(2)),
            scale: if by == 0 || by >= of {
                (1, 1)
            } else {
                (by, of)
            },
            small: self.small.map(|small| Small {
                lines: small.lines.map(|n| n.max(16)),
                fps: small.fps.clamp(1, 60),
                ..small
            }),
            // Something is made, or nobody would have anything.
            large: self.large || self.small.is_none(),
            ..self
        }
    }

    /// How often the screen is looked at: as often as something is made of
    /// it.
    fn looks(&self) -> u32 {
        match self.small {
            Some(small) if !self.large => small.fps,
            _ => self.fps,
        }
    }

    /// The widest and highest a picture of a screen of this size is.
    fn most(&self, screen: (u32, u32)) -> (u32, u32) {
        let (by, of) = self.scale;
        if by >= of {
            return self.max;
        }
        let part =
            |max: u32, size: u32| (u64::from(max.min(size)) * u64::from(by) / u64::from(of)) as u32;
        (part(self.max.0, screen.0), part(self.max.1, screen.1))
    }
}

/// What a share did in a second.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Second {
    /// The size of its pictures, and what they were encoded in; of the
    /// small ones, where only those are made.
    pub width: u32,
    pub height: u32,
    pub codec: Codec,
    /// Whether the graphics card encoded them.
    pub hardware: bool,
    /// Pictures a second it was to send.
    pub fps: u32,
    /// Pictures handed on, and their bytes, those of the small ones too.
    pub pictures: u32,
    pub bytes: u64,
    /// Small pictures handed on ([`How::small`]).
    pub small: u32,
    /// Pictures the encoder left out to hold its bit rate, and those not
    /// made because there was no room for them ([`Taker::room`]).
    pub skipped: u32,
    /// Looks that found the screen as it was, of which nothing was
    /// encoded: whoever watches has that picture.
    pub still: u32,
    /// Time spent on the pictures that were encoded, in microseconds:
    /// looking at the screen, making it the size and colours sent, and
    /// encoding.
    pub grab_us: u64,
    pub fit_us: u64,
    pub encode_us: u64,
}

/// Who takes what a share makes. Called on the share's thread, one call
/// after the other; the next look at the screen waits for it to return.
pub trait Taker: Send + 'static {
    /// An encoded picture, and whether it is a whole one (a keyframe:
    /// the first, one asked for, the first of a new size).
    fn picture(&mut self, codec: Codec, frame: Vec<u8>, whole: bool);

    /// An encoded picture of the small size ([`How::small`]).
    fn small_picture(&mut self, _codec: Codec, _frame: Vec<u8>) {}

    /// Whether a picture made now would go out now. While it would only
    /// wait behind others, none is made: the next one shows the screen as
    /// it is then, and nobody watches what was on it a while ago. Asked
    /// before every picture.
    fn room(&mut self) -> bool {
        true
    }

    /// A small picture of what is shared, where [`Options::preview`]
    /// asked for one.
    fn preview(&mut self, _picture: Picture) {}

    /// What the share did in the second that ended.
    fn second(&mut self, _did: Second) {}

    /// What the desktop gave to be asked with the next time
    /// ([`Options::restore`]), or that it gave nothing: what was kept is
    /// good no more. Said once, before the first picture, where a desktop
    /// was asked.
    fn restore(&mut self, _token: Option<&str>) {}

    /// The share ended, and why. Said once, and nothing after it.
    fn failed(&mut self, why: String);
}

/// A share that runs. Dropping it stops it.
pub struct Share {
    told: Arc<screen::Told>,
    /// The screen's sound, while it is shared with it.
    sound: Option<ShareSound>,
    thread: JoinHandle<()>,
}

impl Drop for Share {
    fn drop(&mut self) {
        self.told.stop.store(true, Ordering::Relaxed);
    }
}

impl Share {
    /// Starts sharing. `sound` is called with every 20 ms of the screen's
    /// sound, from the sound's own thread, where `options.sound` asks for
    /// it and it is to be had.
    ///
    /// `Err` only when the share's thread could not be started; every
    /// failure after that is the taker's to hear.
    pub fn start(
        options: Options,
        how: How,
        taker: impl Taker,
        sound: impl FnMut(&[f32]) + Send + 'static,
    ) -> Result<Share, String> {
        let sound = if options.sound {
            #[cfg(target_os = "linux")]
            let started = ShareSound::start(options.programs.clone(), sound);
            #[cfg(windows)]
            let started = ShareSound::start(sound);
            started
                .inspect_err(|why| log::info!("the screen is shared without its sound: {why}"))
                .ok()
        } else {
            None
        };
        let told = Arc::new(screen::Told {
            stop: Arc::default(),
            // The first picture has to be a whole one.
            whole: AtomicBool::new(true),
            whole_small: AtomicBool::new(true),
            paused: AtomicBool::new(false),
            unseen: AtomicBool::new(options.unseen),
            how: Mutex::new(how),
        });
        let thread = std::thread::Builder::new()
            .name("share".into())
            .spawn({
                let told = told.clone();
                move || screen::run(options, told, taker)
            })
            .map_err(|e| e.to_string())?;
        Ok(Share {
            told,
            sound,
            thread,
        })
    }

    /// As [`Share::start`], for whoever would rather receive than be
    /// called: what the share makes waits in [`Taken`]'s queues, at most
    /// `pictures` pictures (at least one) and a second of sound. A
    /// picture or a frame of sound that finds its queue full is dropped
    /// and counted; the share does not wait for anyone.
    pub fn queued(options: Options, how: How, pictures: usize) -> Result<(Share, Taken), String> {
        let (picture_tx, picture_rx) = sync_channel(pictures.max(1));
        let (preview_tx, preview_rx) = sync_channel(1);
        let (second_tx, second_rx) = sync_channel(1);
        let (sound_tx, sound_rx) = sync_channel::<Vec<f32>>(SOUND_QUEUED);
        let (failed_tx, failed_rx) = sync_channel(1);
        let lost_pictures = Arc::new(AtomicU64::new(0));
        let lost_sound = Arc::new(AtomicU64::new(0));
        let taker = Queues {
            pictures: picture_tx,
            previews: preview_tx,
            seconds: second_tx,
            failed: failed_tx,
            lost: lost_pictures.clone(),
        };
        let lost = lost_sound.clone();
        let share = Share::start(options, how, taker, move |pcm| {
            if sound_tx.try_send(pcm.to_vec()).is_err() {
                lost.fetch_add(1, Ordering::Relaxed);
            }
        })?;
        let taken = Taken {
            pictures: picture_rx,
            previews: preview_rx,
            seconds: second_rx,
            sound: sound_rx,
            failed: failed_rx,
            lost_pictures,
            lost_sound,
        };
        Ok((share, taken))
    }

    /// The next picture is to be a whole one: for someone who begins to
    /// watch, or who lost one.
    pub fn whole_picture(&self) {
        self.told.whole.store(true, Ordering::Relaxed);
    }

    /// The same of the small ones ([`How::small`]).
    pub fn whole_small_picture(&self) {
        self.told.whole_small.store(true, Ordering::Relaxed);
    }

    /// Shares like this from the next picture on. Rates go on in the same
    /// stream; another size, codec, kind of picture or encoder begins a new
    /// one, with a whole picture.
    pub fn set(&self, how: How) {
        *self.told.how.lock().unwrap_or_else(|e| e.into_inner()) = how;
    }

    /// While paused nothing is looked at and nothing handed on (the sound
    /// goes on).
    pub fn pause(&self, paused: bool) {
        self.told.paused.store(paused, Ordering::Relaxed);
    }

    /// What was only looked at goes to the taker from the next picture on,
    /// which is a whole one.
    pub fn seen(&self) {
        self.whole_picture();
        self.told.unseen.store(false, Ordering::Relaxed);
    }

    /// Only looked at again, as at first: nothing of it is encoded.
    pub fn unseen(&self) {
        self.told.unseen.store(true, Ordering::Relaxed);
    }

    /// Whose sound is heard from now on, where it can be told apart
    /// (Linux): the share and its pictures go on as they are.
    pub fn hear(&self, programs: Pick) {
        #[cfg(target_os = "linux")]
        if let Some(sound) = &self.sound {
            sound.hear(programs);
        }
        #[cfg(not(target_os = "linux"))]
        let _ = programs;
    }

    /// Whether the screen's sound is shared too. On Linux its thread runs
    /// then, and says in the log where there is no sound to be had.
    pub fn has_sound(&self) -> bool {
        self.sound.is_some()
    }

    /// Stops sharing, as dropping does: the screen's sound at once, the
    /// pictures within one look at the screen and its encoding, and the
    /// time to the next look (a second at one picture a second).
    pub fn stop(&mut self) {
        self.told.stop.store(true, Ordering::Relaxed);
        self.sound = None;
    }

    /// Whether the share's thread has ended: after [`Share::stop`], or
    /// after it failed. Nothing is handed to the taker from then on, and
    /// the taker has been dropped.
    pub fn ended(&self) -> bool {
        self.thread.is_finished()
    }
}

/// Frames of sound that wait in [`Taken::sound`]: one second.
const SOUND_QUEUED: usize = 50;

/// An encoded picture of a share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Coded {
    pub codec: Codec,
    /// H.264 (Annex B, one access unit) or VP8.
    pub frame: Vec<u8>,
    /// Whether it is a whole picture (a keyframe).
    pub whole: bool,
}

/// What a share started with [`Share::queued`] made and nobody has taken
/// yet. Each queue has an end; when the share's thread has ended, the
/// queues of pictures and previews say so (they are disconnected once
/// empty).
pub struct Taken {
    /// Encoded pictures, oldest first.
    pub pictures: Receiver<Coded>,
    /// The newest small picture of what is shared, where one was asked
    /// for; at most one waits.
    pub previews: Receiver<Picture>,
    /// What the share did, once a second; at most one waits.
    pub seconds: Receiver<Second>,
    /// The screen's sound in frames of 20 ms; at most a second waits.
    pub sound: Receiver<Vec<f32>>,
    /// Why the share ended, if it failed.
    pub failed: Receiver<String>,
    lost_pictures: Arc<AtomicU64>,
    lost_sound: Arc<AtomicU64>,
}

impl Taken {
    /// How many pictures were dropped because nobody had taken those
    /// before them. What follows a dropped picture builds on it: ask for
    /// a whole one ([`Share::whole_picture`]) when this has moved.
    pub fn lost_pictures(&self) -> u64 {
        self.lost_pictures.load(Ordering::Relaxed)
    }

    /// How many frames of sound were dropped likewise.
    pub fn lost_sound(&self) -> u64 {
        self.lost_sound.load(Ordering::Relaxed)
    }
}

/// The taker behind [`Share::queued`].
struct Queues {
    pictures: SyncSender<Coded>,
    previews: SyncSender<Picture>,
    seconds: SyncSender<Second>,
    failed: SyncSender<String>,
    lost: Arc<AtomicU64>,
}

impl Taker for Queues {
    fn picture(&mut self, codec: Codec, frame: Vec<u8>, whole: bool) {
        let coded = Coded {
            codec,
            frame,
            whole,
        };
        if self.pictures.try_send(coded).is_err() {
            self.lost.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn preview(&mut self, picture: Picture) {
        // One that was not looked at is not kept for later either.
        let _ = self.previews.try_send(picture);
    }

    fn second(&mut self, did: Second) {
        let _ = self.seconds.try_send(did);
    }

    fn failed(&mut self, why: String) {
        // Said once, into a queue of one: it always has room.
        let _ = self.failed.try_send(why);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The queues behind [`Share::queued`] without a share: what is not
    /// taken is dropped and counted, and a failure arrives all the same.
    #[test]
    fn full_queues_drop_and_count() {
        let (picture_tx, pictures) = sync_channel(2);
        let (preview_tx, previews) = sync_channel(1);
        let (second_tx, seconds) = sync_channel(1);
        let (failed_tx, failed) = sync_channel(1);
        let lost = Arc::new(AtomicU64::new(0));
        let mut taker = Queues {
            pictures: picture_tx,
            previews: preview_tx,
            seconds: second_tx,
            failed: failed_tx,
            lost: lost.clone(),
        };
        for n in 0..10u8 {
            taker.picture(Codec::H264, vec![n], n == 0);
            taker.second(Second::default());
            taker.preview(Picture {
                width: 2,
                height: 2,
                bgra: vec![n; 16],
            });
        }
        taker.failed("gone".into());
        drop(taker);
        assert_eq!(lost.load(Ordering::Relaxed), 8);
        let got: Vec<Coded> = pictures.try_iter().collect();
        assert_eq!(
            got,
            [
                Coded {
                    codec: Codec::H264,
                    frame: vec![0],
                    whole: true
                },
                Coded {
                    codec: Codec::H264,
                    frame: vec![1],
                    whole: false
                }
            ]
        );
        assert_eq!(previews.try_iter().count(), 1);
        assert_eq!(seconds.try_iter().count(), 1);
        assert_eq!(failed.try_recv().as_deref(), Ok("gone"));
        // The share is over: the queue says so.
        assert!(matches!(
            pictures.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        ));
    }
}
