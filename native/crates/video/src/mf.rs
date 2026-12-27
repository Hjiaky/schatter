//! H.264 from the graphics card on Windows, by way of Media Foundation: the
//! encoder (an MFT) the card's driver registers, found with `MFTEnumEx`
//! among those marked as hardware, Intel's, AMD's or Nvidia's.
//!
//! What is Windows' is here; what is not (the order in which the MFT is
//! handed pictures and asked for them, its events, the thread it runs on
//! and every wait) is in `mft.rs`, where it is tested on any system with a
//! stand-in, and what comes back is held to the stream in `foreign.rs`
//! before it is sent: the encoder writes its own parameter sets, and the
//! sequence parameter set is written again there in this crate's words.
//!
//! The order of the calls is the one Chromium
//! (`media/gpu/windows/media_foundation_video_encode_accelerator_win.cc`)
//! uses, which is what the drivers are tried with: the output's format,
//! then the input's, then the settings (`ICodecAPI`), then the stream
//! begins. Pictures are handed in system memory at the size of whole
//! macroblocks, NV12 where the encoder takes it, else I420, without a
//! Direct3D device.
//!
//! The MFT is made, used and let go of on the `share-card` thread only
//! (`card.rs`): nothing of it is sent to another. And nothing it hands back
//! is sent on before `card.rs` has tried, checked and decoded it.
//!
//! Bounds: one MFT open at a time per encoder, one event asked for at a
//! time (the channel it comes by holds one), one sample for the encoded
//! picture where the MFT does not bring its own, of at most
//! [`MAX_FRAME_BYTES`]; at most [`MAX_TRIED`] MFTs tried when one is
//! opened.

use std::ffi::c_void;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::Instant;

use windows::Win32::Foundation::{E_NOTIMPL, VARIANT_FALSE, VARIANT_TRUE};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::Variant::{VARIANT, VT_BOOL, VT_UI4};
use windows::core::{GUID, HRESULT, Interface, PWSTR, implement};

use crate::MAX_FRAME_BYTES;
use crate::foreign::MAX_SETS_BYTES;
use crate::headers::Stream;
use crate::mft::{Event, Layout, Output, Pumped, Transform, picture_len};

/// The MFTs tried, in the order Windows sorts them, before the card is
/// given up for this share.
const MAX_TRIED: usize = 4;
/// The longest name of an MFT that is read, in UTF-16 units.
const MAX_NAME: u32 = 256;
/// What the encoder is told the distance between keyframes is: none but
/// those asked for. (One it makes on its own is passed on.)
const KEYFRAME_DISTANCE: u32 = 0x7fff_ffff;

/// The hardware encoders of H.264 Windows lists, by the names they give
/// themselves, in the order they are tried (at most [`MAX_TRIED`]), and
/// whether each is asynchronous; for a test to print on a real machine.
pub fn hardware_encoders() -> Result<Vec<(String, bool)>, String> {
    let _session = Session::start()?;
    let mut out = Vec::new();
    for activate in mfts(Which::Cards)? {
        // SAFETY: an attribute of the activation object, read.
        let asynchronous = unsafe { activate.GetUINT32(&MF_TRANSFORM_ASYNC) }.is_ok_and(|v| v != 0);
        out.push((friendly_name(&activate), asynchronous));
    }
    Ok(out)
}

/// Which encoders Windows is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Which {
    /// Those on a graphics card.
    Cards,
    /// Those in software, for the test of this code on a machine without a
    /// card. Not for a share: the processor's encoder is OpenH264's.
    #[cfg(test)]
    Software,
}

/// On the `share-card` thread: the first encoder on a graphics card that
/// takes this stream.
pub(crate) fn open(stream: Stream, fps: f32, bitrate: u32) -> Result<Pumped<Mft>, String> {
    open_one(Which::Cards, stream, fps, bitrate)
}

fn open_one(which: Which, stream: Stream, fps: f32, bitrate: u32) -> Result<Pumped<Mft>, String> {
    let _session = Session::start()?;
    let found = mfts(which)?;
    if found.is_empty() {
        return Err("no encoder of H.264 on a graphics card (Media Foundation)".into());
    }
    let mut why = String::new();
    for activate in found {
        let name = friendly_name(&activate);
        match Mft::open(&activate, stream, fps, bitrate) {
            Ok((mft, sets)) => {
                let layout = mft.layout;
                log::info!("the encoder on the graphics card is {name}");
                return Pumped::new(mft, stream, sets.as_deref(), layout, bitrate)
                    .map_err(|e| format!("{name}: {e}"));
            }
            Err(e) => {
                log::debug!("{name} does not encode this share: {e}");
                // SAFETY: lets go of what `ActivateObject` made, if it did.
                let _ = unsafe { activate.ShutdownObject() };
                why = format!("{name}: {e}");
            }
        }
    }
    Err(why)
}

/// COM and Media Foundation, started on this thread for as long as it is
/// held.
pub(crate) struct Session {
    com: bool,
}

impl Session {
    pub(crate) fn start() -> Result<Self, String> {
        // SAFETY: once on this thread for each `Session`, undone in its
        // drop on the same thread (a `Session` is never sent).
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        // SAFETY: as above; counted by Media Foundation.
        if let Err(e) = unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE) } {
            if com {
                // SAFETY: the `CoInitializeEx` above succeeded.
                unsafe { CoUninitialize() };
            }
            return Err(format!("Media Foundation does not start: {e}"));
        }
        Ok(Self { com })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: the calls `start` made, undone in reverse.
        unsafe {
            let _ = MFShutdown();
            if self.com {
                CoUninitialize();
            }
        }
    }
}

/// The encoders of H.264 Windows knows, in its order, at most
/// [`MAX_TRIED`].
fn mfts(which: Which) -> Result<Vec<IMFActivate>, String> {
    let output = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: MFVideoFormat_H264,
    };
    let kind = match which {
        Which::Cards => MFT_ENUM_FLAG_HARDWARE.0,
        #[cfg(test)]
        Which::Software => MFT_ENUM_FLAG_SYNCMFT.0 | MFT_ENUM_FLAG_ASYNCMFT.0,
    };
    let flags = MFT_ENUM_FLAG(kind | MFT_ENUM_FLAG_SORTANDFILTER.0);
    let mut array: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    // SAFETY: the out pointers are this frame's; the array is read below
    // as `MFTEnumEx` documents it and freed with `CoTaskMemFree`.
    unsafe {
        MFTEnumEx(
            MFT_CATEGORY_VIDEO_ENCODER,
            flags,
            None,
            Some(&output),
            &mut array,
            &mut count,
        )
    }
    .map_err(|e| format!("cannot list the encoders: {e}"))?;
    let mut found = Vec::new();
    if !array.is_null() {
        for i in 0..count as usize {
            // SAFETY: `count` entries, each a reference that is now ours
            // (released when dropped, here or with `found`).
            let entry = unsafe { std::ptr::read(array.add(i)) };
            if let Some(activate) = entry
                && found.len() < MAX_TRIED
            {
                found.push(activate);
            }
        }
        // SAFETY: the array `MFTEnumEx` allocated, its entries taken.
        unsafe { CoTaskMemFree(Some(array as *const c_void)) };
    }
    Ok(found)
}

/// The name an MFT gives itself, for the log.
fn friendly_name(activate: &IMFActivate) -> String {
    let mut text = PWSTR::null();
    let mut len = 0u32;
    // SAFETY: a string the attribute store allocates, read up to its
    // length (bounded) and freed.
    unsafe {
        if activate
            .GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut text, &mut len)
            .is_err()
            || text.is_null()
        {
            return "an encoder without a name".into();
        }
        let units = std::slice::from_raw_parts(text.0, len.min(MAX_NAME) as usize);
        let name = String::from_utf16_lossy(units);
        CoTaskMemFree(Some(text.0 as *const c_void));
        name
    }
}

/// What an event says: its type and its status.
type Said = Result<(u32, HRESULT), String>;

/// Fetches the MFT's events one at a time (`BeginGetEvent`) and hands each
/// over through a channel that holds one.
#[implement(IMFAsyncCallback)]
struct Callback {
    generator: IMFMediaEventGenerator,
    said: SyncSender<Said>,
}

#[allow(non_snake_case)]
impl IMFAsyncCallback_Impl for Callback_Impl {
    fn GetParameters(&self, _flags: *mut u32, _queue: *mut u32) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Invoke(&self, result: windows::core::Ref<IMFAsyncResult>) -> windows::core::Result<()> {
        let said = match result.ok() {
            // SAFETY: the result of the `BeginGetEvent` this answers.
            Ok(result) => match unsafe { self.generator.EndGetEvent(result) } {
                // SAFETY: an event, read.
                Ok(event) => unsafe {
                    match (event.GetType(), event.GetStatus()) {
                        (Ok(kind), Ok(status)) => Ok((kind, status)),
                        _ => Err("an event that cannot be read".into()),
                    }
                },
                Err(e) => Err(format!("no event: {e}")),
            },
            Err(e) => Err(format!("no event: {e}")),
        };
        // Only one is asked for at a time: there is room for it. If the
        // encoder was closed meanwhile, nobody waits for it.
        let _ = self.said.try_send(said);
        Ok(())
    }
}

/// A hardware MFT, opened for one stream.
pub(crate) struct Mft {
    transform: IMFTransform,
    codec: ICodecAPI,
    /// The MFT's events, where it is asynchronous.
    events: Option<(IMFMediaEventGenerator, IMFAsyncCallback, Receiver<Said>)>,
    /// An event was asked for and has not come yet.
    asked: bool,
    activate: IMFActivate,
    input_id: u32,
    output_id: u32,
    output_info: MFT_OUTPUT_STREAM_INFO,
    /// The sample the encoded picture is put in, where the MFT does not
    /// bring its own.
    output_sample: Option<IMFSample>,
    layout: Layout,
    picture_len: usize,
    /// Last: Media Foundation stays started until everything above is
    /// let go of.
    _session: Session,
}

impl Mft {
    /// Makes the MFT of `activate` and agrees on the stream with it; the
    /// parameter sets it says it has, if any.
    fn open(
        activate: &IMFActivate,
        stream: Stream,
        fps: f32,
        bitrate: u32,
    ) -> Result<(Self, Option<Vec<u8>>), String> {
        let session = Session::start()?;
        let (across, down) = stream.macroblocks();
        let (wide, high) = (across * 16, down * 16);
        // SAFETY: COM calls on objects of this thread, with arguments
        // that live through each call.
        unsafe {
            let transform: IMFTransform = activate
                .ActivateObject()
                .map_err(|e| format!("cannot make it: {e}"))?;
            let attributes = transform.GetAttributes().ok();
            let asynchronous = attributes
                .as_ref()
                .is_some_and(|a| a.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0);
            if let Some(attributes) = &attributes {
                if asynchronous {
                    attributes
                        .SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)
                        .map_err(|e| format!("cannot be unlocked: {e}"))?;
                }
                let _ = attributes.SetUINT32(&MF_LOW_LATENCY, 1);
            }
            let (input_id, output_id) = stream_ids(&transform);

            // The output's format first, constrained baseline if it is
            // said so, else baseline (the checks hold it to constrained).
            let level = u32::from(stream.level());
            let mut said = Err("no profile".to_string());
            for profile in [eAVEncH264VProfile_ConstrainedBase, eAVEncH264VProfile_Base] {
                let kind = output_type(wide, high, fps, bitrate, profile.0 as u32, level)
                    .map_err(|e| e.to_string())?;
                said = transform
                    .SetOutputType(output_id, &kind, 0)
                    .map_err(|e| format!("does not take the stream's format: {e}"));
                if said.is_ok() {
                    break;
                }
            }
            said?;

            let mut layout = None;
            for (subtype, how) in [
                (MFVideoFormat_NV12, Layout::Nv12),
                (MFVideoFormat_IYUV, Layout::I420),
                (MFVideoFormat_I420, Layout::I420),
            ] {
                let kind = input_type(&subtype, wide, high, fps).map_err(|e| e.to_string())?;
                if transform.SetInputType(input_id, &kind, 0).is_ok() {
                    layout = Some(how);
                    break;
                }
            }
            let layout = layout.ok_or("takes neither NV12 nor I420")?;

            let codec: ICodecAPI = transform
                .cast()
                .map_err(|_| "takes no settings (ICodecAPI)".to_string())?;
            set(&codec, &CODECAPI_AVEncCommonMeanBitRate, number(bitrate))
                .map_err(|e| format!("does not take a bit rate: {e}"))?;
            for (what, value) in [
                (
                    &CODECAPI_AVEncCommonRateControlMode,
                    number(eAVEncCommonRateControlMode_CBR.0 as u32),
                ),
                (&CODECAPI_AVEncCommonBufferSize, number(bitrate / 2)),
                (&CODECAPI_AVLowLatencyMode, truth(true)),
                (&CODECAPI_AVEncMPVDefaultBPictureCount, number(0)),
                (&CODECAPI_AVEncMPVGOPSize, number(KEYFRAME_DISTANCE)),
                (&CODECAPI_AVEncH264CABACEnable, truth(false)),
                (&CODECAPI_AVEncVideoMaxNumRefFrame, number(1)),
            ] {
                // What one does not take, it does its own way; the stream
                // is checked whatever it does.
                if let Err(e) = set(&codec, what, value) {
                    log::debug!("the encoder does not take {what:?}: {e}");
                }
            }

            let output_info = transform
                .GetOutputStreamInfo(output_id)
                .map_err(|e| format!("says nothing of its output: {e}"))?;
            transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)
                .map_err(|e| format!("does not begin: {e}"))?;
            transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)
                .map_err(|e| format!("does not begin: {e}"))?;

            let events = if asynchronous {
                let generator: IMFMediaEventGenerator = transform
                    .cast()
                    .map_err(|e| format!("has no events: {e}"))?;
                let (said, heard) = sync_channel(1);
                let callback: IMFAsyncCallback = Callback {
                    generator: generator.clone(),
                    said,
                }
                .into();
                Some((generator, callback, heard))
            } else {
                None
            };
            let sets = transform
                .GetOutputCurrentType(output_id)
                .ok()
                .and_then(|kind| sequence_header(&kind));
            let mft = Self {
                transform,
                codec,
                events,
                asked: false,
                activate: activate.clone(),
                input_id,
                output_id,
                output_info,
                output_sample: None,
                layout,
                picture_len: picture_len(wide as usize, high as usize),
                _session: session,
            };
            Ok((mft, sets))
        }
    }

    /// A sample to put the encoded picture in, where the MFT brings none.
    fn output_sample(&mut self) -> Result<Option<IMFSample>, String> {
        let provides = MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32
            | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0 as u32;
        if self.output_info.dwFlags & provides != 0 {
            return Ok(None);
        }
        if let Some(sample) = &self.output_sample {
            return Ok(Some(sample.clone()));
        }
        // What it says it needs, within what a frame may be.
        let size = (self.output_info.cbSize as usize).clamp(64 * 1024, MAX_FRAME_BYTES) as u32;
        // SAFETY: a sample and a buffer of Media Foundation's, made here.
        let sample = unsafe {
            let buffer = MFCreateMemoryBuffer(size).map_err(|e| e.to_string())?;
            let sample = MFCreateSample().map_err(|e| e.to_string())?;
            sample.AddBuffer(&buffer).map_err(|e| e.to_string())?;
            sample
        };
        self.output_sample = Some(sample.clone());
        Ok(Some(sample))
    }
}

impl Drop for Mft {
    fn drop(&mut self) {
        // SAFETY: the MFT's own calls; what fails here cannot be helped.
        // `Shutdown` ends an event that was asked for and not given.
        unsafe {
            let _ = self
                .transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self
                .transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            if let Ok(shutdown) = self.transform.cast::<IMFShutdown>() {
                let _ = shutdown.Shutdown();
            }
            let _ = self.activate.ShutdownObject();
        }
    }
}

impl Transform for Mft {
    fn asynchronous(&self) -> bool {
        self.events.is_some()
    }

    fn event(&mut self, until: Instant) -> Result<Option<Event>, String> {
        let Some((generator, callback, heard)) = &self.events else {
            return Err("a synchronous encoder has no events".into());
        };
        if !self.asked {
            // SAFETY: one `BeginGetEvent` at a time, with a callback that
            // lives as long as the encoder.
            unsafe { generator.BeginGetEvent(callback, None) }
                .map_err(|e| format!("cannot ask for its events: {e}"))?;
            self.asked = true;
        }
        let said = match heard.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(said) => said,
            Err(RecvTimeoutError::Timeout) => return Ok(None),
            Err(RecvTimeoutError::Disconnected) => return Err("its events ended".into()),
        };
        self.asked = false;
        let (kind, status) = said?;
        if status.is_err() {
            return Ok(Some(Event::Failed(format!("{status}"))));
        }
        Ok(Some(match kind as i32 {
            k if k == METransformNeedInput.0 => Event::NeedInput,
            k if k == METransformHaveOutput.0 => Event::HaveOutput,
            k if k == MEError.0 => Event::Failed("MEError".into()),
            _ => Event::Other,
        }))
    }

    fn input(
        &mut self,
        picture: &[u8],
        time: i64,
        length: i64,
        keyframe: bool,
    ) -> Result<bool, String> {
        if picture.len() != self.picture_len {
            return Err("a picture of another size".into());
        }
        // SAFETY: a buffer made here for this picture, written within
        // the length it was locked with.
        unsafe {
            if keyframe {
                set(&self.codec, &CODECAPI_AVEncVideoForceKeyFrame, number(1))
                    .map_err(|e| format!("cannot be asked for a keyframe: {e}"))?;
            }
            let len = picture.len() as u32;
            let buffer = MFCreateMemoryBuffer(len).map_err(|e| e.to_string())?;
            let mut at: *mut u8 = std::ptr::null_mut();
            let mut room = 0u32;
            buffer
                .Lock(&mut at, Some(&mut room), None)
                .map_err(|e| e.to_string())?;
            if at.is_null() || room < len {
                let _ = buffer.Unlock();
                return Err("a buffer smaller than asked for".into());
            }
            std::ptr::copy_nonoverlapping(picture.as_ptr(), at, picture.len());
            buffer.Unlock().map_err(|e| e.to_string())?;
            buffer.SetCurrentLength(len).map_err(|e| e.to_string())?;
            let sample = MFCreateSample().map_err(|e| e.to_string())?;
            sample.AddBuffer(&buffer).map_err(|e| e.to_string())?;
            sample.SetSampleTime(time).map_err(|e| e.to_string())?;
            sample
                .SetSampleDuration(length)
                .map_err(|e| e.to_string())?;
            match self.transform.ProcessInput(self.input_id, &sample, 0) {
                Ok(()) => Ok(true),
                Err(e) if e.code() == MF_E_NOTACCEPTING => Ok(false),
                Err(e) => Err(format!("does not take the picture: {e}")),
            }
        }
    }

    fn output(&mut self) -> Result<Output, String> {
        let ours = self.output_sample()?;
        let mut buffers = [MFT_OUTPUT_DATA_BUFFER {
            dwStreamID: self.output_id,
            pSample: std::mem::ManuallyDrop::new(ours.clone()),
            dwStatus: 0,
            pEvents: std::mem::ManuallyDrop::new(None),
        }];
        let mut status = 0u32;
        // SAFETY: the buffer's sample is a reference of ours, or none for
        // the MFT to put one of its own in; whichever is there after the
        // call is ours to let go of, and is, as are its events.
        let result = unsafe { self.transform.ProcessOutput(0, &mut buffers, &mut status) };
        let [buffer] = buffers;
        let sample = std::mem::ManuallyDrop::into_inner(buffer.pSample);
        drop(std::mem::ManuallyDrop::into_inner(buffer.pEvents));
        match result {
            Ok(()) => {}
            Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(Output::NeedInput),
            Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => return Ok(Output::StreamChange),
            Err(e) => return Err(format!("does not give back the picture: {e}")),
        }
        let sample = sample.ok_or("gave back no sample")?;
        // SAFETY: the sample's one buffer (made one), read within the
        // length it was locked with, then unlocked.
        unsafe {
            let time = sample.GetSampleTime().ok();
            let buffer = sample
                .ConvertToContiguousBuffer()
                .map_err(|e| e.to_string())?;
            let mut at: *mut u8 = std::ptr::null_mut();
            let mut len = 0u32;
            buffer
                .Lock(&mut at, None, Some(&mut len))
                .map_err(|e| e.to_string())?;
            let bytes = if at.is_null() {
                Err("an empty buffer".to_string())
            } else if len as usize > MAX_FRAME_BYTES {
                Err(format!("an encoded picture of {len} bytes"))
            } else {
                Ok(std::slice::from_raw_parts(at, len as usize).to_vec())
            };
            let _ = buffer.Unlock();
            if ours.is_some() {
                // Ours again for the next picture.
                let _ = buffer.SetCurrentLength(0);
            }
            Ok(Output::Frame {
                bytes: bytes?,
                time,
            })
        }
    }

    fn output_changed(&mut self) -> Result<Option<Vec<u8>>, String> {
        // SAFETY: the MFT's own calls, with a type it gave.
        unsafe {
            let kind = self
                .transform
                .GetOutputAvailableType(self.output_id, 0)
                .map_err(|e| e.to_string())?;
            self.transform
                .SetOutputType(self.output_id, &kind, 0)
                .map_err(|e| e.to_string())?;
            self.output_info = self
                .transform
                .GetOutputStreamInfo(self.output_id)
                .map_err(|e| e.to_string())?;
            self.output_sample = None;
            Ok(sequence_header(&kind))
        }
    }

    fn set_bitrate(&mut self, bitrate_bps: u32) -> Result<(), String> {
        // SAFETY: a setting of the MFT's, with a value that lives through
        // the call.
        unsafe {
            set(
                &self.codec,
                &CODECAPI_AVEncCommonMeanBitRate,
                number(bitrate_bps),
            )
            .map_err(|e| e.to_string())?;
            let _ = set(
                &self.codec,
                &CODECAPI_AVEncCommonBufferSize,
                number(bitrate_bps / 2),
            );
        }
        Ok(())
    }
}

/// The ids of the MFT's one input and one output (0 and 0 where it does
/// not say).
fn stream_ids(transform: &IMFTransform) -> (u32, u32) {
    let (mut inputs, mut outputs) = (0u32, 0u32);
    // SAFETY: out values of this frame.
    let counted = unsafe { transform.GetStreamCount(&mut inputs, &mut outputs) };
    if counted.is_err() || inputs != 1 || outputs != 1 {
        return (0, 0);
    }
    let (mut input, mut output) = ([0u32], [0u32]);
    // SAFETY: room for one of each, as counted.
    match unsafe { transform.GetStreamIDs(&mut input, &mut output) } {
        Ok(()) => (input[0], output[0]),
        Err(_) => (0, 0),
    }
}

/// The frame rate as Media Foundation writes it: a fraction.
fn rate(fps: f32) -> u64 {
    let thousandths = (f64::from(fps.clamp(1.0, 60.0)) * 1000.0).round() as u64;
    (thousandths << 32) | 1000
}

/// What both formats say: a video of this size and rate, progressive,
/// square pixels, BT.601 in limited range.
unsafe fn video_type(
    subtype: &GUID,
    wide: u32,
    high: u32,
    fps: f32,
) -> windows::core::Result<IMFMediaType> {
    // SAFETY: a type made here, its attributes set.
    unsafe {
        let kind = MFCreateMediaType()?;
        kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        kind.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        kind.SetUINT64(&MF_MT_FRAME_SIZE, (u64::from(wide) << 32) | u64::from(high))?;
        kind.SetUINT64(&MF_MT_FRAME_RATE, rate(fps))?;
        kind.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1 << 32) | 1)?;
        kind.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        kind.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
        kind.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT601.0 as u32)?;
        kind.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_SMPTE170M.0 as u32)?;
        kind.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
        Ok(kind)
    }
}

unsafe fn output_type(
    wide: u32,
    high: u32,
    fps: f32,
    bitrate: u32,
    profile: u32,
    level: u32,
) -> windows::core::Result<IMFMediaType> {
    // SAFETY: as `video_type`.
    unsafe {
        let kind = video_type(&MFVideoFormat_H264, wide, high, fps)?;
        kind.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
        kind.SetUINT32(&MF_MT_MPEG2_PROFILE, profile)?;
        kind.SetUINT32(&MF_MT_MPEG2_LEVEL, level)?;
        Ok(kind)
    }
}

unsafe fn input_type(
    subtype: &GUID,
    wide: u32,
    high: u32,
    fps: f32,
) -> windows::core::Result<IMFMediaType> {
    // SAFETY: as `video_type`.
    unsafe {
        let kind = video_type(subtype, wide, high, fps)?;
        kind.SetUINT32(&MF_MT_DEFAULT_STRIDE, wide)?;
        kind.SetUINT32(&MF_MT_FIXED_SIZE_SAMPLES, 1)?;
        kind.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
        kind.SetUINT32(
            &MF_MT_SAMPLE_SIZE,
            picture_len(wide as usize, high as usize) as u32,
        )?;
        Ok(kind)
    }
}

/// The parameter sets a format says the stream has
/// (`MF_MT_MPEG_SEQUENCE_HEADER`), if it says them in at most
/// [`MAX_SETS_BYTES`].
fn sequence_header(kind: &IMFMediaType) -> Option<Vec<u8>> {
    // SAFETY: a blob read into a buffer of the size it says, bounded.
    unsafe {
        let size = kind.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER).ok()? as usize;
        if size == 0 || size > MAX_SETS_BYTES {
            return None;
        }
        let mut blob = vec![0u8; size];
        let mut got = 0u32;
        kind.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut blob, Some(&mut got))
            .ok()?;
        blob.truncate(got as usize);
        Some(blob)
    }
}

fn number(value: u32) -> VARIANT {
    let mut variant = VARIANT::default();
    // SAFETY: the union's fields as `VT_UI4` says them.
    unsafe {
        let inner = &mut *variant.Anonymous.Anonymous;
        inner.vt = VT_UI4;
        inner.Anonymous.ulVal = value;
    }
    variant
}

fn truth(value: bool) -> VARIANT {
    let mut variant = VARIANT::default();
    // SAFETY: the union's fields as `VT_BOOL` says them.
    unsafe {
        let inner = &mut *variant.Anonymous.Anonymous;
        inner.vt = VT_BOOL;
        inner.Anonymous.boolVal = if value { VARIANT_TRUE } else { VARIANT_FALSE };
    }
    variant
}

/// Sets one of the encoder's settings.
unsafe fn set(codec: &ICodecAPI, what: &GUID, value: VARIANT) -> windows::core::Result<()> {
    // SAFETY: a value that lives through the call.
    unsafe { codec.SetValue(what, &value) }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::{Stream, Which, open_one};
    use crate::card::{self, Cards, Limits, Trust};
    use crate::encode::encoder_on;
    use crate::{Content, Decoder, nal};

    /// The system's own encoder, which needs no graphics card, put where
    /// a card's is: behind the trial, the check of every frame and this
    /// client's decoder (`card.rs`), on a real Media Foundation. It has
    /// to prove itself at each size, stay in use for a whole stream, make
    /// a whole picture when asked, take another bit rate, and whoever
    /// watches has to be shown what went in.
    ///
    /// Where Windows has no such encoder (Wine, a Windows Server without
    /// the Media Foundation feature) this says so and passes; with
    /// `SCHATTER_MF_MUST_RUN` set, as in CI, that is a failure instead.
    #[test]
    fn the_systems_encoder_passes_what_a_cards_has_to() {
        let small = Stream {
            width: 1280,
            height: 720,
        };
        if let Err(why) = open_one(Which::Software, small, 30.0, 4_000_000) {
            assert!(
                std::env::var_os("SCHATTER_MF_MUST_RUN").is_none(),
                "the system's encoder is not here: {why}"
            );
            println!("not run: the system's encoder is not here ({why})");
            return;
        }
        let cards = Cards::new("the system's encoder", |stream, fps, bitrate| {
            open_one(Which::Software, stream, fps, bitrate).map(|card| Box::new(card) as _)
        });
        // A build for debugging on a machine that does other things:
        // longer than a share waits.
        let patient = Limits {
            made_within: Duration::from_secs(20),
            answer_within: Duration::from_secs(10),
            silent_for: Duration::from_secs(10),
            tried_within: Duration::from_secs(60),
        };
        let trust = Arc::new(Trust::new());
        for size in [(1280u32, 720u32), (1920, 1080), (1366, 768), (322, 182)] {
            let (width, height) = size;
            let at = Instant::now();
            let mut encoder = encoder_on(
                Some(&cards),
                &trust,
                size,
                30.0,
                4_000_000,
                Content::Sharp,
                patient,
            )
            .unwrap();
            let trial = at.elapsed();
            assert!(
                encoder.hardware(),
                "{width}x{height}: left at its trial: {:?}",
                trust.left()
            );
            let mut watcher = Decoder::new().unwrap();
            let mut went_in = std::collections::VecDeque::new();
            let (mut frames, mut whole, mut worst) = (0u32, 0u32, 0u64);
            // Bytes before and after the bit rate is brought down.
            let mut bytes = [0usize; 2];
            let at = Instant::now();
            for step in 0..60u32 {
                if step == 40 {
                    encoder.set_bitrate(1_000_000).unwrap();
                }
                let picture = card::pattern(width, height, 500 + step);
                let frame = encoder.encode(&picture, step == 0 || step == 20).unwrap();
                assert!(
                    encoder.hardware(),
                    "{width}x{height}: left at picture {step}: {:?}",
                    trust.left()
                );
                went_in.push_back(picture);
                if went_in.len() > 10 {
                    went_in.pop_front();
                }
                if frame.is_empty() {
                    continue;
                }
                frames += 1;
                bytes[usize::from(step >= 40)] += frame.len();
                whole += u32::from(nal::is_keyframe(&frame));
                let shown = watcher
                    .decode(&frame)
                    .unwrap_or_else(|e| panic!("{width}x{height}: picture {step}: {e}"))
                    .expect("a picture a frame");
                assert_eq!((shown.width, shown.height), size);
                // One of the last pictures that went in (an encoder may
                // be late), as closely as tells a picture from another
                // or from none: the stream has a sixth of the trial's
                // bits and then a quarter of that, and all of it moves.
                let apart = went_in
                    .iter()
                    .rev()
                    .filter_map(|was| card::apart(was, &shown))
                    .map(|(block, _)| block)
                    .min()
                    .unwrap();
                assert!(
                    apart <= 64,
                    "{width}x{height}: picture {step} is {apart} of 255 from what went in"
                );
                worst = worst.max(apart);
            }
            println!(
                "the system's encoder, {width}x{height}: trial {} ms, its worst block {} of 255 \
                 from what went in ({} allowed); then {frames} frames of 60, {whole} whole, \
                 worst block {worst} of 255 apart, {:.1} ms a picture, \
                 {} bytes a frame at 4 Mbit/s and {} after 1 Mbit/s was asked for",
                trial.as_millis(),
                trust.proven(size).unwrap_or(u64::MAX),
                card::BLOCK_APART,
                at.elapsed().as_secs_f64() * 1000.0 / 60.0,
                bytes[0] / 40,
                bytes[1] / 20,
            );
            assert!(frames >= 50, "{width}x{height}: {frames} frames of 60");
            assert!(whole >= 2, "{width}x{height}: {whole} whole pictures");
        }
        assert_eq!(trust.left(), None);
    }
}
