//! Sound for the desktop client: microphone samples become Opus frames,
//! the Opus frames of other people become sound, and both meet the sound
//! card here.
//!
//! Voice is Opus at 48 kHz in frames of 20 ms. Three parts:
//!
//! - [`VoiceEncoder`] turns [`FRAME`] mono samples into one Opus frame.
//! - [`Mixer`] takes the Opus frames of everyone else, keeps a short jitter
//!   queue per source and mixes them to interleaved stereo on demand.
//! - [`EchoCanceller`] takes out of the microphone what the speakers
//!   played ([`Mixer::reference`]), as a browser does (WebRTC's AEC3).
//! - [`Devices`] is the sound card: it delivers capture in [`FRAME`]-sized
//!   chunks and plays what the [`Mixer`] gives. A machine without a sound
//!   card is an ordinary case: nothing panics or blocks, [`Devices::input`]
//!   and [`Devices::output`] say what is missing and the mixer is drained
//!   by a timer instead. Other devices are taken in place
//!   ([`Devices::reopen`]), and one that is lost while in use is made up
//!   for by itself ([`Devices::tend`]).
//!
//! What arrives in [`Mixer::push`] comes from the network and is not
//! trusted: every length is checked, every queue and the number of sources
//! has an end, and a frame that does not decode is dropped.

mod codec;
#[cfg(feature = "devices")]
mod devices;
#[cfg_attr(not(feature = "devices"), allow(dead_code))]
mod echo;
mod mixer;
#[cfg(feature = "devices")]
mod recover;
mod tones;

pub use codec::{MonoDecoder, VoiceEncoder, decode_mono, purity};
#[cfg(feature = "devices")]
pub use devices::{Backend, Devices, OnFrame, Status, Tended, Told, choose, names};
pub use echo::EchoCanceller;
pub use mixer::{FILES, Mixer};
pub use tones::Tone;

/// Sample rate of everything in this crate, in Hz.
pub const RATE: u32 = 48_000;
/// Samples in one voice frame: 20 ms, mono.
pub const FRAME: usize = 960;

use std::sync::{Mutex, MutexGuard};

/// The system's sound, as cpal has it. Whatever asks cpal for anything
/// asks here first.
///
/// On Windows cpal keeps the system's list of devices (a COM object) for
/// the life of the process, and makes it on whichever thread asks first,
/// which is one of ours that ends soon. When that was the last thread of
/// the process that had COM open, COM was taken down with it, and the next
/// thread to ask read a list that was gone: an access violation, seen
/// where nothing else in the process holds COM (the tests; the program's
/// window does). So COM is held open for the life of the process, once,
/// before cpal is first asked.
#[cfg(feature = "devices")]
pub(crate) fn host() -> cpal::Host {
    #[cfg(windows)]
    {
        static HELD: std::sync::Once = std::sync::Once::new();
        HELD.call_once(|| {
            // SAFETY: no pointers go in; the cookie that comes back is never
            // given back, which is the point.
            if let Err(e) = unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() } {
                log::warn!("COM is not held open: {e}");
            }
        });
    }
    cpal::default_host()
}

/// Locks a mutex and carries on after a panic elsewhere: what these
/// mutexes guard stays usable, and sound must not stop for good because
/// one thread died.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod testing {
    use crate::{FRAME, RATE, VoiceEncoder};

    /// A continuous sine in frames of 20 ms.
    pub struct Tone {
        hz: f32,
        amplitude: f32,
        at: u64,
    }

    impl Tone {
        pub fn new(hz: f32) -> Self {
            Tone {
                hz,
                amplitude: 0.3,
                at: 0,
            }
        }

        pub fn frame(&mut self) -> Vec<f32> {
            (0..FRAME)
                .map(|_| {
                    let t = self.at as f64 / RATE as f64;
                    self.at += 1;
                    (self.amplitude as f64 * (std::f64::consts::TAU * self.hz as f64 * t).sin())
                        as f32
                })
                .collect()
        }
    }

    /// A voice that says one tone: Opus frames of 20 ms.
    pub struct Voice {
        tone: Tone,
        encoder: VoiceEncoder,
    }

    impl Voice {
        pub fn new(hz: f32) -> Self {
            Voice {
                tone: Tone::new(hz),
                encoder: VoiceEncoder::new().expect("encoder"),
            }
        }

        pub fn frame(&mut self) -> Vec<u8> {
            let pcm = self.tone.frame();
            self.encoder.encode(&pcm).expect("encode")
        }
    }

    pub fn rms(pcm: &[f32]) -> f32 {
        if pcm.is_empty() {
            return 0.0;
        }
        (pcm.iter().map(|s| (*s as f64) * (*s as f64)).sum::<f64>() / pcm.len() as f64).sqrt()
            as f32
    }

    /// Bytes that mean nothing, the same on every run.
    pub fn noise(len: usize, seed: u64) -> Vec<u8> {
        let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 24) as u8
            })
            .collect()
    }
}
