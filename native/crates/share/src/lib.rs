//! A screen shared: looked at, encoded, and handed to whoever asked,
//! with its sound. How the pictures and the sound travel is the caller's
//! business; nothing here knows of a server, a call or a window.
//!
//! [`Share::start`] takes [`Options`] (what is shared and how), a
//! [`Taker`] for the pictures and a function for the sound, and starts a
//! thread named `share` that looks at the screen at an even pace. A look
//! is encoded when the screen changed, when a whole picture was asked for
//! ([`Share::whole_picture`]), or once a second, so that whoever watches a
//! still screen knows the share is alive. Pictures are H.264 as
//! `schatter_video`'s encoder gives them (Annex B, one access unit each),
//! no larger than [`Options::max`]. The one failure that ends a share is
//! told to [`Taker::failed`]: a target that is not there (never the whole
//! screen in its place), a screen that cannot be read, an encoder that
//! cannot be made.
//!
//! The sound is what the screen plays, in frames of 20 ms ([`FRAME`]
//! stereo pairs at 48 kHz, interleaved `f32`), as it is read: on Linux
//! from a PipeWire sink every other program is linked into, this
//! program's own sound left out; on Windows from WASAPI's loopback of the
//! output device. Where it is not to be had the share goes on without
//! ([`Share::has_sound`]).
//!
//! Nothing is queued here. The taker is called on the share's thread and
//! the sound's function on the sound's, and what they do not take at once
//! is theirs to drop: a taker that waits holds up the next look at the
//! screen and nothing else, and nothing grows. [`Share::queued`] is a
//! taker for whoever would rather receive: queues with an end, pictures
//! and sound that found theirs full counted and dropped.
//!
//! What can be shared is listed by `schatter_video`, where the capture
//! is: [`targets`] and [`Target`] are handed on from there, and a
//! target's key (`screen`, `monitor:<n>`, `window:<id>`; `portal` for the
//! desktop's own dialog under Wayland) is what [`Options::target`] takes.

mod screen;
#[cfg(target_os = "linux")]
#[path = "sound_linux.rs"]
mod sound;
#[cfg(windows)]
#[path = "sound_windows.rs"]
mod sound;
#[cfg(any(windows, test))]
mod stereo48;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::JoinHandle;

pub use schatter_video::Picture;
pub use schatter_video::capture::{Target, choose, targets};
pub use sound::ShareSound;

/// Samples per channel in a frame of the screen's sound: 20 ms at 48 kHz.
pub const FRAME: usize = 960;

/// What is shared, and how.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// A target's key: `screen`, `monitor:<n>`, `window:<id>`, or
    /// `portal` for the desktop's own dialog (Wayland, where it is the
    /// only way whatever this says).
    pub target: String,
    /// The pointer too.
    pub pointer: bool,
    /// Looks at the screen a second: 1 to 60.
    pub fps: u32,
    /// The widest and highest a picture is; a larger screen is made
    /// smaller, keeping its shape.
    pub max: (u32, u32),
    /// Bits a second the encoder aims for.
    pub bitrate: u32,
    /// Moving pictures (games, video) rather than sharp ones (text, code).
    pub motion: bool,
    /// The screen's sound too.
    pub sound: bool,
    /// The size a small picture of what is shared fits into, handed to
    /// [`Taker::preview`] once a second; `None` for none.
    pub preview: Option<(u32, u32)>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            target: "screen".into(),
            pointer: true,
            fps: 15,
            max: (1920, 1080),
            bitrate: 2_500_000,
            motion: false,
            sound: false,
            preview: None,
        }
    }
}

/// Who takes what a share makes. Called on the share's thread, one call
/// after the other; the next look at the screen waits for it to return.
pub trait Taker: Send + 'static {
    /// An encoded picture, and whether it is a whole one (a keyframe:
    /// the first, one asked for, the first of a new size).
    fn picture(&mut self, h264: Vec<u8>, whole: bool);

    /// A small picture of what is shared, where [`Options::preview`]
    /// asked for one.
    fn preview(&mut self, _picture: Picture) {}

    /// The share ended, and why. Said once, and nothing after it.
    fn failed(&mut self, why: String);
}

/// A share that runs. Dropping it stops it.
pub struct Share {
    stop: Arc<AtomicBool>,
    whole: Arc<AtomicBool>,
    bitrate: Arc<AtomicU32>,
    /// The screen's sound, while it is shared with it.
    sound: Option<ShareSound>,
    thread: JoinHandle<()>,
}

impl Drop for Share {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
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
        taker: impl Taker,
        sound: impl FnMut(&[f32]) + Send + 'static,
    ) -> Result<Share, String> {
        let stop = Arc::new(AtomicBool::new(false));
        // The first picture has to be a whole one.
        let whole = Arc::new(AtomicBool::new(true));
        let bitrate = Arc::new(AtomicU32::new(options.bitrate));
        let sound = if options.sound {
            match ShareSound::start(sound) {
                Ok(sound) => Some(sound),
                Err(why) => {
                    log::info!("the screen is shared without its sound: {why}");
                    None
                }
            }
        } else {
            None
        };
        let told = screen::Told {
            stop: stop.clone(),
            whole: whole.clone(),
            bitrate: bitrate.clone(),
        };
        let thread = std::thread::Builder::new()
            .name("share".into())
            .spawn(move || screen::run(options, told, taker))
            .map_err(|e| e.to_string())?;
        Ok(Share {
            stop,
            whole,
            bitrate,
            sound,
            thread,
        })
    }

    /// As [`Share::start`], for whoever would rather receive than be
    /// called: what the share makes waits in [`Taken`]'s queues, at most
    /// `pictures` pictures (at least one) and a second of sound. A
    /// picture or a frame of sound that finds its queue full is dropped
    /// and counted; the share does not wait for anyone.
    pub fn queued(options: Options, pictures: usize) -> Result<(Share, Taken), String> {
        let (picture_tx, picture_rx) = sync_channel(pictures.max(1));
        let (preview_tx, preview_rx) = sync_channel(1);
        let (sound_tx, sound_rx) = sync_channel::<Vec<f32>>(SOUND_QUEUED);
        let (failed_tx, failed_rx) = sync_channel(1);
        let lost_pictures = Arc::new(AtomicU64::new(0));
        let lost_sound = Arc::new(AtomicU64::new(0));
        let taker = Queues {
            pictures: picture_tx,
            previews: preview_tx,
            failed: failed_tx,
            lost: lost_pictures.clone(),
        };
        let lost = lost_sound.clone();
        let share = Share::start(options, taker, move |pcm| {
            if sound_tx.try_send(pcm.to_vec()).is_err() {
                lost.fetch_add(1, Ordering::Relaxed);
            }
        })?;
        let taken = Taken {
            pictures: picture_rx,
            previews: preview_rx,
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
        self.whole.store(true, Ordering::Relaxed);
    }

    /// Aims for another bit rate from the next picture on. Less than the
    /// share has had goes on in the same stream; more begins a new one,
    /// with a whole picture.
    pub fn set_bitrate(&self, bits_per_second: u32) {
        self.bitrate.store(bits_per_second, Ordering::Relaxed);
    }

    /// Whether the screen's sound is read.
    pub fn has_sound(&self) -> bool {
        self.sound.is_some()
    }

    /// Stops sharing, as dropping does: the screen's sound at once, the
    /// pictures within one look at the screen and its encoding, and the
    /// time to the next look (a second at one picture a second).
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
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
    /// H.264, Annex B, one access unit.
    pub h264: Vec<u8>,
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
    failed: SyncSender<String>,
    lost: Arc<AtomicU64>,
}

impl Taker for Queues {
    fn picture(&mut self, h264: Vec<u8>, whole: bool) {
        if self.pictures.try_send(Coded { h264, whole }).is_err() {
            self.lost.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn preview(&mut self, picture: Picture) {
        // One that was not looked at is not kept for later either.
        let _ = self.previews.try_send(picture);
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
        let (failed_tx, failed) = sync_channel(1);
        let lost = Arc::new(AtomicU64::new(0));
        let mut taker = Queues {
            pictures: picture_tx,
            previews: preview_tx,
            failed: failed_tx,
            lost: lost.clone(),
        };
        for n in 0..10u8 {
            taker.picture(vec![n], n == 0);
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
                    h264: vec![0],
                    whole: true
                },
                Coded {
                    h264: vec![1],
                    whole: false
                }
            ]
        );
        assert_eq!(previews.try_iter().count(), 1);
        assert_eq!(failed.try_recv().as_deref(), Ok("gone"));
        // The share is over: the queue says so.
        assert!(matches!(
            pictures.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        ));
    }
}
