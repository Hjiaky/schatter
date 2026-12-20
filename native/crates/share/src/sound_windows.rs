//! The sound of a shared screen, on Windows, as the desktop app asks
//! Electron for it there (`desktop/main.js`, `audio: 'loopback'`): what the
//! default output device plays, read back by WASAPI's loopback, and handed
//! on in frames of 20 ms, stereo, at 48 kHz. As there, it is everything the
//! device plays, this program's own sound included.
//!
//! Tested by `tests/loopback.rs`, on a real Windows: Wine refuses the
//! loopback (`native/windows.sh` says how).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SizedSample};

use crate::stereo48::OnFrame;

/// The sound of the screen while it is shared. Dropping it stops reading.
pub struct ShareSound {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for ShareSound {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl ShareSound {
    /// Starts reading back what is played, and calls `frame` with every
    /// 20 ms of it (interleaved stereo) from the sound system's thread.
    pub fn start(frame: impl FnMut(&[f32]) + Send + 'static) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let (ready, is_ready) = mpsc::channel::<Result<(), String>>();
        let frame: OnFrame = Box::new(frame);
        let stopping = stop.clone();
        // The stream lives on a thread of its own: it may not be moved
        // between threads.
        let thread = std::thread::Builder::new()
            .name("share-sound".into())
            .spawn(move || {
                let stream = match open(frame) {
                    Ok(stream) => stream,
                    Err(why) => {
                        let _ = ready.send(Err(why));
                        return;
                    }
                };
                let _ = ready.send(Ok(()));
                while !stopping.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(100));
                }
                drop(stream);
            })
            .map_err(|e| e.to_string())?;
        let opened = is_ready
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|_| Err("the sound system did not answer".into()));
        let share = ShareSound {
            stop,
            thread: Some(thread),
        };
        opened.map(|()| share)
    }
}

/// The system's sound, as cpal has it, with COM held open for the life of
/// the process before cpal is first asked: cpal keeps the system's list of
/// devices (a COM object) for as long, and makes it on whichever thread
/// asks first. When that thread was the last of the process that had COM
/// open, COM went down with it, and the next thread to ask read a list
/// that was gone. (The audio crate does the same for the sound card;
/// holding it twice does no harm.)
fn host() -> cpal::Host {
    static HELD: std::sync::Once = std::sync::Once::new();
    HELD.call_once(|| {
        let mut cookie = std::ptr::null_mut();
        // SAFETY: `cookie` is a place for the one pointer the call
        // writes; it is never given back, which is the point.
        let held = unsafe { windows_sys::Win32::System::Com::CoIncrementMTAUsage(&mut cookie) };
        if held < 0 {
            log::warn!("COM is not held open: {held:#x}");
        }
    });
    cpal::default_host()
}

fn open(frame: OnFrame) -> Result<cpal::Stream, String> {
    let host = host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no output device".to_string())?;
    let supported = device
        .default_output_config()
        .map_err(|e| format!("no output device: {e}"))?;
    let config = supported.config();
    let channels = usize::from(config.channels);
    let rate = config.sample_rate.0;
    if channels == 0 || channels > 32 || !(8_000..=384_000).contains(&rate) {
        return Err(format!("an output of {channels} channels at {rate} Hz"));
    }
    let to_frames = (
        crate::stereo48::Frames::new(rate, channels, frame),
        Vec::new(),
    );
    // An input stream on an output device is WASAPI's loopback.
    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => build::<f32>(&device, &config, to_frames),
        cpal::SampleFormat::I16 => build::<i16>(&device, &config, to_frames),
        cpal::SampleFormat::U16 => build::<u16>(&device, &config, to_frames),
        cpal::SampleFormat::I32 => build::<i32>(&device, &config, to_frames),
        other => return Err(format!("samples as {other}")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    (mut to_frames, mut scratch): (crate::stereo48::Frames, Vec<f32>),
) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    device
        .build_input_stream(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                scratch.clear();
                scratch.extend(data.iter().map(|s| f32::from_sample(*s)));
                to_frames.push(&scratch);
            },
            |error| log::warn!("the screen's sound: {error}"),
            None,
        )
        .map_err(|e| e.to_string())
}
