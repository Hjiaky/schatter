//! The sound of a shared screen on Windows 10 2004 and later: what every
//! other program plays, without this program's own (the call's voices, its
//! tones, the soundboard, a game's sounds), as Linux has it
//! (`native/src/share_sound.rs`). WASAPI's process loopback, activated
//! with `PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE` for this
//! process; it follows the default output device by itself.
//!
//! One thread, `share-sound`, as the loopback of the whole output had: it
//! waits for the system's event at most 100 ms at a time, takes what
//! arrived (at most 64 packets of at most two seconds each a turn), and
//! ends when the [`ShareSound`] is dropped or the stream fails. Activation
//! is waited for at most five seconds. Where it is refused (an older
//! Windows), the caller falls back to the loopback of the whole output.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AUDIOCLIENT_ACTIVATION_PARAMS,
    AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync,
    IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
    IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient,
    PROCESS_LOOPBACK_MODE, PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{BLOB, COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{HRESULT, IUnknown, Interface};

use crate::loopback::ShareSound;
use crate::pcm::{FORMATS, Format, packet_bytes, to_f32};
use crate::stereo48::{Frames, OnFrame};

/// How long activation may take.
const ACTIVATION: Duration = Duration::from_secs(5);
/// The stream's buffer: 100 ms, in units of 100 ns.
const BUFFER: i64 = 1_000_000;
/// Packets taken in one turn, at most.
const PACKETS: usize = 64;

/// Starts the process loopback, without this process's own sound, and
/// calls `frame` with every 20 ms of the rest (interleaved stereo, 48 kHz)
/// from a thread of its own. Where it cannot start, the reason, and
/// `frame` back if it can be had back (not after a thread that did not
/// answer).
pub(crate) fn start(frame: OnFrame) -> Result<ShareSound, (String, Option<OnFrame>)> {
    start_with(PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE, frame)
}

fn start_with(
    mode: PROCESS_LOOPBACK_MODE,
    frame: OnFrame,
) -> Result<ShareSound, (String, Option<OnFrame>)> {
    let stop = Arc::new(AtomicBool::new(false));
    let (ready, is_ready) = mpsc::channel::<Result<(), (String, OnFrame)>>();
    let stopping = stop.clone();
    let spawned = std::thread::Builder::new()
        .name("share-sound".into())
        .spawn(move || {
            let _com = Com::init();
            match Stream::open(mode) {
                Ok(stream) => {
                    let _ = ready.send(Ok(()));
                    stream.run(frame, &stopping);
                }
                Err(why) => {
                    let _ = ready.send(Err((why, frame)));
                }
            }
        });
    let thread = spawned.map_err(|e| (e.to_string(), None))?;
    match is_ready.recv_timeout(ACTIVATION + Duration::from_secs(1)) {
        Ok(Ok(())) => Ok(ShareSound::running(stop, thread, false)),
        Ok(Err((why, frame))) => {
            let _ = thread.join();
            Err((why, Some(frame)))
        }
        // Not joined: it ends by itself once activation gives up.
        Err(_) => {
            stop.store(true, Ordering::Relaxed);
            Err(("the sound system did not answer".into(), None))
        }
    }
}

/// COM on this thread, in the multithreaded apartment, for as long as it
/// is held.
struct Com(bool);

impl Com {
    fn init() -> Self {
        // SAFETY: no reserved pointer; undone in drop on the same thread.
        Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: pairs the successful CoInitializeEx of this thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// An event of the system's, closed when dropped.
struct Event(HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: made by CreateEventW and closed once, here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Says when activation completed; only the first time counts.
#[windows_core::implement(IActivateAudioInterfaceCompletionHandler)]
struct Activated(Mutex<Option<mpsc::Sender<()>>>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(
        &self,
        _: windows_core::Ref<IActivateAudioInterfaceAsyncOperation>,
    ) -> windows_core::Result<()> {
        if let Some(done) = self.0.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = done.send(());
        }
        Ok(())
    }
}

/// An audio client on the process loopback, not yet initialised.
fn activate(mode: PROCESS_LOOPBACK_MODE) -> Result<IAudioClient, String> {
    let params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: std::process::id(),
                ProcessLoopbackMode: mode,
            },
        },
    };
    let mut blob = PROPVARIANT::default();
    // SAFETY: a PROPVARIANT of this function's, made a blob that points at
    // `params`; both outlive the activation, which is waited for below.
    // This type has no drop of its own, so nothing frees the pointer.
    unsafe {
        let inner = &mut *blob.Anonymous.Anonymous;
        inner.vt = VT_BLOB;
        inner.Anonymous.blob = BLOB {
            cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
            pBlobData: &params as *const _ as *mut u8,
        };
    }
    let (done, is_done) = mpsc::channel();
    let handler: IActivateAudioInterfaceCompletionHandler =
        Activated(Mutex::new(Some(done))).into();
    // SAFETY: the arguments live until the activation completed (or was
    // given up, after which nothing of it is read).
    let operation = unsafe {
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&blob),
            &handler,
        )
    }
    .map_err(|e| format!("no process loopback: {e}"))?;
    is_done
        .recv_timeout(ACTIVATION)
        .map_err(|_| "the process loopback did not answer".to_string())?;
    let mut result = HRESULT(0);
    let mut activated: Option<IUnknown> = None;
    // SAFETY: out-pointers to locals, after completion.
    unsafe { operation.GetActivateResult(&mut result, &mut activated) }
        .map_err(|e| format!("no process loopback: {e}"))?;
    result
        .ok()
        .map_err(|e| format!("no process loopback: {e}"))?;
    activated
        .ok_or("no process loopback")?
        .cast()
        .map_err(|e| e.to_string())
}

struct Stream {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    event: Event,
    format: Format,
}

impl Stream {
    fn open(mode: PROCESS_LOOPBACK_MODE) -> Result<Stream, String> {
        // SAFETY: an unnamed auto-reset event, closed by `Event`.
        let event =
            Event(unsafe { CreateEventW(None, false, false, None) }.map_err(|e| e.to_string())?);
        let mut refused = String::new();
        for format in FORMATS {
            // A client whose Initialize failed is not used again: each
            // format gets one of its own.
            let client = activate(mode)?;
            let wave = format.wave();
            let ask = WAVEFORMATEX {
                wFormatTag: wave.tag,
                nChannels: format.channels,
                nSamplesPerSec: format.rate,
                nAvgBytesPerSec: wave.bytes_per_second,
                nBlockAlign: wave.block_align,
                wBitsPerSample: wave.bits,
                cbSize: 0,
            };
            // SAFETY: a format of this function's, read during the call.
            let initialised = unsafe {
                client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_LOOPBACK
                        | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                        | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                        | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                    BUFFER,
                    0,
                    &ask,
                    None,
                )
            };
            if let Err(e) = initialised {
                refused = e.to_string();
                continue;
            }
            // SAFETY: an initialised client and an event of this stream's.
            let capture: IAudioCaptureClient = unsafe {
                client.SetEventHandle(event.0).map_err(|e| e.to_string())?;
                client.GetService().map_err(|e| e.to_string())?
            };
            // SAFETY: an initialised client.
            unsafe { client.Start() }.map_err(|e| e.to_string())?;
            return Ok(Stream {
                client,
                capture,
                event,
                format,
            });
        }
        Err(format!("the process loopback takes no format: {refused}"))
    }

    /// Hands on what arrives until `stop` is set or the stream fails.
    fn run(self, frame: OnFrame, stop: &AtomicBool) {
        let channels = usize::from(self.format.channels.max(1));
        let block_align = self.format.wave().block_align;
        let mut frames = Frames::new(self.format.rate, channels, frame);
        let mut samples = Vec::new();
        while !stop.load(Ordering::Relaxed) {
            // SAFETY: the stream's own event.
            unsafe { WaitForSingleObject(self.event.0, 100) };
            for _ in 0..PACKETS {
                match self.packet(block_align, channels, &mut samples) {
                    Ok(true) => frames.push(&samples),
                    Ok(false) => break,
                    Err(why) => {
                        log::warn!("the screen's sound ended: {why}");
                        // SAFETY: a started client.
                        let _ = unsafe { self.client.Stop() };
                        return;
                    }
                }
            }
        }
        // SAFETY: a started client.
        let _ = unsafe { self.client.Stop() };
    }

    /// The next packet into `samples`: `Ok(false)` when none is waiting.
    fn packet(
        &self,
        block_align: u16,
        channels: usize,
        samples: &mut Vec<f32>,
    ) -> Result<bool, String> {
        // SAFETY: a started client's capture service.
        if unsafe { self.capture.GetNextPacketSize() }.map_err(|e| e.to_string())? == 0 {
            return Ok(false);
        }
        let mut data = std::ptr::null_mut();
        let mut count = 0u32;
        let mut flags = 0u32;
        // SAFETY: out-pointers to locals; the buffer is read before it is
        // released, within the bytes its frames hold.
        unsafe {
            self.capture
                .GetBuffer(&mut data, &mut count, &mut flags, None, None)
                .map_err(|e| e.to_string())?;
        }
        samples.clear();
        let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
        if let Some(len) = packet_bytes(count, block_align) {
            if silent || data.is_null() {
                samples.resize(count as usize * channels, 0.0);
            } else {
                // SAFETY: WASAPI hands `count` frames of `block_align` bytes.
                let bytes = unsafe { std::slice::from_raw_parts(data as *const u8, len) };
                to_f32(self.format.sample, bytes, samples);
            }
        }
        // SAFETY: releases what GetBuffer handed out.
        unsafe { self.capture.ReleaseBuffer(count) }.map_err(|e| e.to_string())?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    //! On a real Windows 10 2004 or later with a sound device:
    //! `cargo test -p schatter-audio --lib -- --ignored --nocapture process_loopback`.

    use super::*;
    use crate::{Backend, Devices, Mixer};
    use windows::Win32::Media::Audio::PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE;

    /// Plays a tone of 700 Hz here for three seconds while the process
    /// loopback in `mode` runs; how loud what came back was.
    fn tone_through(mode: PROCESS_LOOPBACK_MODE) -> f32 {
        let got: Arc<Mutex<Vec<f32>>> = Arc::default();
        let into = got.clone();
        let sound = start_with(
            mode,
            Box::new(move |pcm: &[f32]| {
                let mut got = into.lock().unwrap();
                if got.len() < 48_000 * 2 * 6 {
                    got.extend_from_slice(pcm);
                }
            }),
        )
        .map_err(|(why, _)| why)
        .expect("process loopback");
        let mixer = Mixer::new();
        let devices = Devices::open_playback(mixer.clone(), Backend::System);
        let tone: Vec<f32> = (0..48_000 * 3)
            .map(|i| (i as f32 * 700.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5)
            .collect();
        mixer.play_local(&tone);
        std::thread::sleep(Duration::from_secs(4));
        drop(devices);
        drop(sound);
        let got = got.lock().unwrap();
        got.iter().fold(0f32, |m, s| m.max(s.abs()))
    }

    #[test]
    #[ignore = "needs Windows 10 2004 or later and a sound device"]
    fn this_programs_own_sound_is_left_out() {
        let own = tone_through(PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE);
        let others = tone_through(PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE);
        println!(
            "this program's tone: {own:.3} when only it is taken, {others:.3} when it is left out"
        );
        assert!(
            own > 0.1,
            "the process loopback heard nothing of this program"
        );
        assert!(others < 0.01, "this program's own sound came back");
    }
}
