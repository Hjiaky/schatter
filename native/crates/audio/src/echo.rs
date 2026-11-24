//! Echo cancellation: what the speakers played is taken out of what the
//! microphone captured, by WebRTC's AEC3 (the `aec3` crate, a port to Rust
//! of what browsers use). It finds the delay between the two itself.
//!
//! Only the echo canceller runs here: the high-pass, noise suppression and
//! level control are the voice gate's (`schatter-gate`). Should the
//! canceller fail or panic on a frame, the frame goes on as captured and
//! the canceller is not used again in this call: sound is never lost for
//! it.

use std::panic::{AssertUnwindSafe, catch_unwind};

use aec3::nodes::audio::AudioFormat;
use aec3::pipelines::linear::{self, LinearPipeline};

use crate::{FRAME, Mixer, RATE};

/// Samples in the canceller's frames: 10 ms, mono.
const TEN_MS: usize = RATE as usize / 100;

pub struct EchoCanceller {
    pipeline: Option<LinearPipeline>,
    render: [f32; TEN_MS],
    out: [f32; TEN_MS],
}

impl EchoCanceller {
    /// A canceller for 48 kHz mono, or `None` should it not be made.
    pub fn new() -> Option<Self> {
        let format = AudioFormat::ten_ms(RATE, 1);
        let pipeline = catch_unwind(|| {
            linear::builder(format, format)
                .enable_high_pass_filter(false)
                .enable_noise_suppression(false)
                .enable_gain_controller2(false)
                .build()
                .ok()
        })
        .ok()
        .flatten()?;
        Some(EchoCanceller {
            pipeline: Some(pipeline),
            render: [0.0; TEN_MS],
            out: [0.0; TEN_MS],
        })
    }

    /// Takes out of `frame` ([`FRAME`] samples, in place) what `mixer`
    /// played. Whether the canceller still works.
    pub fn process(&mut self, mixer: &Mixer, frame: &mut [f32]) -> bool {
        if frame.len() != FRAME {
            return self.pipeline.is_some();
        }
        for part in frame.as_chunks_mut::<TEN_MS>().0 {
            mixer.reference(&mut self.render);
            let Some(pipeline) = self.pipeline.as_mut() else {
                continue;
            };
            for s in part.iter_mut().chain(self.render.iter_mut()) {
                if !s.is_finite() {
                    *s = 0.0;
                }
            }
            let (render, out) = (&self.render, &mut self.out);
            let done = catch_unwind(AssertUnwindSafe(|| {
                pipeline.handle_render_frame(render)?;
                pipeline.process_capture_frame(part, out)
            }));
            match done {
                Ok(Ok(true)) => {
                    for (to, from) in part.iter_mut().zip(self.out.iter()) {
                        *to = if from.is_finite() {
                            from.clamp(-1.0, 1.0)
                        } else {
                            0.0
                        };
                    }
                }
                // Not yet primed: the frame goes as it was captured.
                Ok(Ok(false)) => {}
                Ok(Err(e)) => {
                    log::warn!("echo cancellation stopped: {e}");
                    self.pipeline = None;
                }
                Err(_) => {
                    log::warn!("echo cancellation stopped: it panicked");
                    self.pipeline = None;
                }
            }
        }
        self.pipeline.is_some()
    }
}

thread_local! {
    /// The canceller of the thread that captures: AEC3's graph cannot be
    /// sent between threads, so it is made where it is used. `failed`
    /// keeps a canceller that broke from being made again in this call.
    static HERE: std::cell::RefCell<(Option<EchoCanceller>, bool)> =
        const { std::cell::RefCell::new((None, false)) };
}

/// [`EchoCanceller::process`] with the canceller of this thread, made on
/// first use. False once it no longer works (the frame is then as it was).
pub(crate) fn process_here(mixer: &Mixer, frame: &mut [f32]) -> bool {
    HERE.with(|here| {
        let mut here = here.borrow_mut();
        let (canceller, failed) = &mut *here;
        if *failed {
            return false;
        }
        if canceller.is_none() {
            *canceller = EchoCanceller::new();
        }
        let works = canceller.as_mut().is_some_and(|c| c.process(mixer, frame));
        if !works {
            *canceller = None;
            *failed = true;
        }
        works
    })
}

/// Lets go of this thread's canceller: the next frame starts afresh. A
/// canceller that panics on its way out is left at that.
pub(crate) fn forget_here() {
    let _ = HERE.try_with(|here| {
        let gone = std::mem::take(&mut *here.borrow_mut());
        let _ = catch_unwind(AssertUnwindSafe(move || drop(gone)));
    });
}

/// Lets go of the canceller of the thread it is dropped on. The capture
/// keeps one, so that the canceller goes while the thread still runs, not
/// among the thread's last things, where AEC3 panics.
pub(crate) struct ForgetHere;

impl Drop for ForgetHere {
    fn drop(&mut self) {
        forget_here();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Noise of a fixed seed, at about -20 dBFS.
    fn noise(seed: &mut u32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|_| {
                *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((*seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.35
            })
            .collect()
    }

    fn energy(s: &[f32]) -> f32 {
        s.iter().map(|x| x * x).sum::<f32>() / s.len().max(1) as f32
    }

    /// The far side's sound comes back into the microphone 60 ms later and
    /// half as loud: the echo goes. Then the far side is quiet and the near
    /// side speaks: that stays.
    #[test]
    fn what_the_speakers_played_is_taken_out_of_the_microphone() {
        let mixer = Mixer::new();
        mixer.keep_reference(true);
        let mut echo = EchoCanceller::new().expect("a canceller");
        let (mut far_seed, mut near_seed) = (1u32, 77u32);
        let delay = RATE as usize * 60 / 1000;
        let mut played: Vec<f32> = vec![0.0; delay];
        let (mut echo_in, mut echo_out) = (0f32, 0f32);
        let (mut near_in, mut near_out) = (0f32, 0f32);
        for i in 0..400 {
            // 20 ms of the far side, through the mixer's own path; from
            // 6 s on, the far side is quiet and the near side speaks.
            let speaking = i >= 300;
            let far = if speaking {
                vec![0.0; FRAME]
            } else {
                noise(&mut far_seed, FRAME)
            };
            mixer.play_local(&far);
            let mut stereo = vec![0f32; FRAME * 2];
            mixer.mix(&mut stereo);
            played.extend(stereo.as_chunks::<2>().0.iter().map(|p| p[0]));
            let mut mic: Vec<f32> = played.drain(..FRAME).map(|s| s * 0.5).collect();
            let near = noise(&mut near_seed, FRAME);
            if speaking {
                for (m, n) in mic.iter_mut().zip(&near) {
                    *m += n;
                }
            }
            let before = energy(&mic);
            assert!(echo.process(&mixer, &mut mic));
            let after = energy(&mic);
            if (200..300).contains(&i) {
                echo_in += before;
                echo_out += after;
            }
            if i >= 340 {
                near_in += energy(&near);
                near_out += after;
            }
        }
        let gone = 10.0 * (echo_in / echo_out.max(1e-12)).log10();
        println!("echo {gone:.1} dB quieter");
        assert!(gone > 15.0, "the echo was {gone:.1} dB quieter");
        let kept = 10.0 * (near_out / near_in).log10();
        println!("near side {kept:.1} dB");
        assert!(
            kept > -3.0,
            "the near side's sound was {kept:.1} dB quieter"
        );
    }

    #[test]
    fn what_is_not_sound_breaks_nothing() {
        let mixer = Mixer::new();
        mixer.keep_reference(true);
        let mut echo = EchoCanceller::new().expect("a canceller");
        let mut frame = [f32::NAN; FRAME];
        echo.process(&mixer, &mut frame);
        let mut frame = [1e30f32; FRAME];
        echo.process(&mixer, &mut frame);
        assert!(frame.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
        let mut short = [0.0f32; 10];
        echo.process(&mixer, &mut short);
    }
}
