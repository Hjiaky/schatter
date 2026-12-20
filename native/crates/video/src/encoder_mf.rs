//! H.264 out of the graphics card, on Windows: Media Foundation's encoders,
//! which is where NVIDIA's, Intel's and AMD's are found under one
//! interface. The same pictures in and the same frames out as
//! [`crate::Encoder`], which stays what encodes wherever this cannot.
//!
//! A graphics card's encoder works on its own time: it says when it wants a
//! picture and when it has a frame. [`MfEncoder::encode`] waits for both,
//! but not for long, so that a driver that says nothing ends the encoder
//! and not the share. Every wait here has an end: for a picture to be
//! wanted 500 ms, for its frame 100 ms (it comes with a later picture
//! then), 8 frames that wait at most, a stream named anew twice at most.
//! What has none is a call into the driver that does not return; that is
//! why a share calls this on a thread of its own and waits for the thread
//! only so long (`card.rs`).
//!
//! Nothing this hands back is sent as it is: a share holds every frame
//! to the stream this client sends, has its own decoder decode it, and
//! tries an encoder with made-up pictures before it is used (`card.rs`,
//! `held.rs`). The parameter sets a card writes are not what goes out.
//!
//! Never run by its author on a graphics card: written against the Windows
//! API and checked by the compiler (see `native/RELEASE.md`). What is the
//! same for the system's own encoder, which needs no card, is tried where
//! Windows has one: by `tests/video.rs` as it is, and by the test at the
//! end of this file behind everything a card's encoder is behind.

use std::collections::VecDeque;
use std::mem::ManuallyDrop;
use std::time::{Duration, Instant};

use windows::Win32::Media::MediaFoundation::{
    CODECAPI_AVEncCommonMeanBitRate, CODECAPI_AVEncCommonRateControlMode,
    CODECAPI_AVEncMPVDefaultBPictureCount, CODECAPI_AVEncMPVGOPSize,
    CODECAPI_AVEncVideoForceKeyFrame, CODECAPI_AVLowLatencyMode, ICodecAPI, IMFActivate,
    IMFMediaEventGenerator, IMFMediaType, IMFSample, IMFTransform, METransformHaveOutput,
    METransformNeedInput, MF_E_NO_EVENTS_AVAILABLE, MF_E_TRANSFORM_NEED_MORE_INPUT,
    MF_E_TRANSFORM_STREAM_CHANGE, MF_EVENT_FLAG_NO_WAIT, MF_LOW_LATENCY, MF_MT_AVG_BITRATE,
    MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE,
    MF_MT_MPEG_SEQUENCE_HEADER, MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE,
    MF_TRANSFORM_ASYNC, MF_TRANSFORM_ASYNC_UNLOCK, MF_VERSION, MFCreateMediaType,
    MFCreateMemoryBuffer, MFCreateSample, MFMediaType_Video, MFSTARTUP_LITE, MFShutdown, MFStartup,
    MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG, MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_SORTANDFILTER,
    MFT_ENUM_FLAG_SYNCMFT, MFT_MESSAGE_COMMAND_FLUSH, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
    MFT_MESSAGE_NOTIFY_END_OF_STREAM, MFT_MESSAGE_NOTIFY_END_STREAMING,
    MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER, MFT_OUTPUT_STREAM_PROVIDES_SAMPLES,
    MFT_REGISTER_TYPE_INFO, MFTEnumEx, MFVideoFormat_H264, MFVideoFormat_NV12,
    MFVideoInterlace_Progressive,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{GUID, Interface};

use crate::encoder::BITRATE;
use crate::{MAX_DIMENSION, MAX_FRAME_BYTES, Picture, nal};

/// Encoders tried of those Windows names, in its order.
const MAX_TRIED: usize = 4;

/// How long a picture is waited to be wanted, and its frame to come. A
/// frame that takes longer comes with the next picture.
const WANTED_WITHIN: Duration = Duration::from_millis(500);
const FRAME_WITHIN: Duration = Duration::from_millis(100);

/// Frames held that came late; more than that and the encoder is not one
/// to go on with.
const MAX_WAITING: usize = 8;

/// `eAVEncH264VProfile_ConstrainedBase`: what the call says it sends.
const PROFILE_CONSTRAINED_BASE: u32 = 256;
/// `eAVEncCommonRateControlMode_CBR`.
const RATE_CONTROL_CBR: u32 = 0;

/// Media Foundation, started for as long as this lives.
struct Started;

impl Started {
    fn new() -> Option<Self> {
        // SAFETY: plain calls. The thread may already be in COM, in either
        // way; that is all the same here, and it is never left again by
        // this, since the thread ends with the encoder (`card.rs`) or
        // with the share.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_LITE).ok()?;
        }
        Some(Self)
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        // SAFETY: once for the one start above.
        unsafe {
            let _ = MFShutdown();
        }
    }
}

/// An H.264 encoder of Media Foundation's, for pictures of one size.
pub struct MfEncoder {
    transform: IMFTransform,
    /// Where it says what it wants, if it works on its own time.
    events: Option<IMFMediaEventGenerator>,
    codec: Option<ICodecAPI>,
    width: u32,
    height: u32,
    fps: u32,
    bitrate: u32,
    ceiling: u32,
    count: u64,
    keyframe_due: bool,
    /// The parameter sets (SPS, PPS) as the encoder names them, put in
    /// front of a keyframe that comes without.
    header: Vec<u8>,
    /// The picture as planes, and as Y with U and V interleaved (NV12).
    i420: Vec<u8>,
    nv12: Vec<u8>,
    /// Pictures the encoder has asked for and not been given.
    wanted: u32,
    /// Frames that came while a picture was waited to be wanted.
    waiting: VecDeque<Vec<u8>>,
    /// Whether the encoder brings the memory its frames come in.
    brings_samples: bool,
    frame_room: u32,
    hardware: bool,
    // Last: Media Foundation is left after everything of it is let go.
    _started: Started,
}

impl Drop for MfEncoder {
    fn drop(&mut self) {
        // SAFETY: messages to a live transform; what it answers is all one.
        unsafe {
            let _ = self
                .transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self
                .transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
        }
    }
}

fn err(what: &str) -> impl Fn(windows::core::Error) -> String + '_ {
    move |e| format!("{what}: {:#x}", e.code().0)
}

impl MfEncoder {
    /// A graphics card's encoder for pictures of this size, or `Err` where
    /// there is none that takes them. Sizes, rates and bit rates are held
    /// as [`crate::Encoder::with`] holds them.
    pub fn new(width: u32, height: u32, fps: f32, bitrate_bps: u32) -> Result<Self, String> {
        Self::find(width, height, fps, bitrate_bps, true)
    }

    /// The system's own encoder, which needs no graphics card. Slower and
    /// later than [`crate::Encoder`]: here so that what both kinds share
    /// can be tried on a machine without a card.
    pub fn system(width: u32, height: u32, fps: f32, bitrate_bps: u32) -> Result<Self, String> {
        Self::find(width, height, fps, bitrate_bps, false)
    }

    fn find(
        width: u32,
        height: u32,
        fps: f32,
        bitrate_bps: u32,
        hardware: bool,
    ) -> Result<Self, String> {
        if width == 0 || height == 0 || !width.is_multiple_of(2) || !height.is_multiple_of(2) {
            return Err(format!("cannot encode {width}x{height}: not even"));
        }
        if width > MAX_DIMENSION || height > MAX_DIMENSION {
            return Err(format!("cannot encode {width}x{height}: too large"));
        }
        if !fps.is_finite() {
            return Err("frame rate is not a number".into());
        }
        let fps = fps.clamp(1.0, 60.0).round() as u32;
        let bitrate = bitrate_bps.clamp(BITRATE.0, BITRATE.1);
        let kind = if hardware {
            MFT_ENUM_FLAG_HARDWARE
        } else {
            MFT_ENUM_FLAG_SYNCMFT
        };
        let mut why = String::from("no such encoder");
        for activate in activates(MFT_ENUM_FLAG(kind.0 | MFT_ENUM_FLAG_SORTANDFILTER.0)) {
            let started = Started::new().ok_or("Media Foundation does not start")?;
            // SAFETY: a live activation object, asked for the transform it
            // stands for.
            let transform = unsafe { activate.ActivateObject::<IMFTransform>() };
            let made = transform
                .map_err(err("cannot be made"))
                .and_then(|t| Self::set_up(t, started, width, height, fps, bitrate, hardware));
            match made {
                Ok(encoder) => return Ok(encoder),
                Err(e) => why = e,
            }
        }
        Err(format!("no H.264 encoder of Media Foundation's: {why}"))
    }

    fn set_up(
        transform: IMFTransform,
        started: Started,
        width: u32,
        height: u32,
        fps: u32,
        bitrate: u32,
        hardware: bool,
    ) -> Result<Self, String> {
        // SAFETY: COM calls on live objects; every pointer handed over
        // points at something that outlives the call.
        unsafe {
            let mut events = None;
            if let Ok(attributes) = transform.GetAttributes() {
                if attributes.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0 {
                    attributes
                        .SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)
                        .map_err(err("cannot be unlocked"))?;
                    events = Some(
                        transform
                            .cast::<IMFMediaEventGenerator>()
                            .map_err(err("has no events"))?,
                    );
                }
                let _ = attributes.SetUINT32(&MF_LOW_LATENCY, 1);
            }
            // What is asked of it before it is told the pictures: a steady
            // bit rate, nothing held back, no pictures that need later ones,
            // and keyframes when asked for (an hour apart otherwise).
            let codec = transform.cast::<ICodecAPI>().ok();
            if let Some(codec) = &codec {
                let set = |what: &GUID, value: VARIANT| {
                    let _ = codec.SetValue(what, &value);
                };
                set(
                    &CODECAPI_AVEncCommonRateControlMode,
                    VARIANT::from(RATE_CONTROL_CBR),
                );
                set(&CODECAPI_AVEncCommonMeanBitRate, VARIANT::from(bitrate));
                set(&CODECAPI_AVLowLatencyMode, VARIANT::from(true));
                set(&CODECAPI_AVEncMPVDefaultBPictureCount, VARIANT::from(0u32));
                set(&CODECAPI_AVEncMPVGOPSize, VARIANT::from(fps * 3600));
            }
            let size = (u64::from(width) << 32) | u64::from(height);
            let rate = (u64::from(fps) << 32) | 1;
            let kind = |subtype: &GUID| -> windows::core::Result<IMFMediaType> {
                let kind = MFCreateMediaType()?;
                kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                kind.SetGUID(&MF_MT_SUBTYPE, subtype)?;
                kind.SetUINT64(&MF_MT_FRAME_SIZE, size)?;
                kind.SetUINT64(&MF_MT_FRAME_RATE, rate)?;
                kind.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1 << 32) | 1)?;
                kind.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                Ok(kind)
            };
            let out = kind(&MFVideoFormat_H264).map_err(err("no media type"))?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)
                .and_then(|()| out.SetUINT32(&MF_MT_MPEG2_PROFILE, PROFILE_CONSTRAINED_BASE))
                .map_err(err("no media type"))?;
            transform
                .SetOutputType(0, &out, 0)
                .map_err(err("does not make such a stream"))?;
            let input = kind(&MFVideoFormat_NV12).map_err(err("no media type"))?;
            transform
                .SetInputType(0, &input, 0)
                .map_err(err("does not take such pictures"))?;
            let info = transform
                .GetOutputStreamInfo(0)
                .map_err(err("does not say how frames come"))?;
            let header = transform
                .GetOutputCurrentType(0)
                .ok()
                .and_then(|kind| {
                    let len = kind.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER).ok()?;
                    if len == 0 || len > 4096 {
                        return None;
                    }
                    let mut blob = vec![0u8; len as usize];
                    kind.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut blob, None)
                        .ok()?;
                    Some(blob)
                })
                .unwrap_or_default();
            let _ = transform.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)
                .and_then(|()| transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0))
                .map_err(err("does not start"))?;
            Ok(Self {
                transform,
                events,
                codec,
                width,
                height,
                fps,
                bitrate,
                ceiling: bitrate,
                count: 0,
                keyframe_due: false,
                header,
                i420: Vec::new(),
                nv12: Vec::new(),
                wanted: 0,
                waiting: VecDeque::new(),
                brings_samples: info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0,
                frame_room: info.cbSize,
                hardware,
                _started: started,
            })
        }
    }

    /// The size of the pictures this encoder takes.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Whether a graphics card encodes.
    pub fn hardware(&self) -> bool {
        self.hardware
    }

    /// The bit rate aimed for now.
    pub fn bitrate(&self) -> u32 {
        self.bitrate
    }

    /// As [`crate::Encoder::set_bitrate`]: at most what it was made with.
    /// An encoder that cannot be told goes on at the rate it has.
    pub fn set_bitrate(&mut self, bitrate_bps: u32) {
        let bitrate = bitrate_bps.clamp(BITRATE.0, self.ceiling);
        if bitrate == self.bitrate {
            return;
        }
        if let Some(codec) = &self.codec {
            // SAFETY: a live interface and a value of the kind it names.
            let told = unsafe {
                codec.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &VARIANT::from(bitrate))
            };
            if told.is_ok() {
                self.bitrate = bitrate;
            }
        }
    }

    /// As [`crate::Encoder::encode`]. An empty `Vec`: no frame came in
    /// time; it comes with a later picture, in its place in the stream.
    /// `Err` ends this encoder: the caller goes on with another.
    pub fn encode(&mut self, picture: &Picture, keyframe: bool) -> Result<Vec<u8>, String> {
        if (picture.width, picture.height) != (self.width, self.height) {
            return Err(format!(
                "picture is {}x{}, the encoder takes {}x{}",
                picture.width, picture.height, self.width, self.height
            ));
        }
        crate::convert::bgra_to_i420_into(
            &picture.bgra,
            picture.width,
            picture.height,
            &mut self.i420,
        )?;
        let (w, h) = (self.width as usize, self.height as usize);
        self.nv12.resize(w * h * 3 / 2, 0);
        let (y, chroma) = self.i420.split_at(w * h);
        let (u, v) = chroma.split_at(w * h / 4);
        self.nv12[..w * h].copy_from_slice(y);
        for ((out, &u), &v) in self.nv12[w * h..]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(u)
            .zip(v)
        {
            *out = [u, v];
        }

        self.keyframe_due |= keyframe;
        if self.keyframe_due
            && self.count > 0
            && let Some(codec) = &self.codec
        {
            // SAFETY: a live interface and a value of the kind it names.
            unsafe {
                let _ = codec.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32));
            }
        }
        let sample = self.sample().map_err(err("cannot hand over the picture"))?;
        self.count += 1;

        if self.events.is_some() {
            // On its own time: wait to be asked, hand over, wait for the
            // frame.
            // Whatever it says meanwhile, and however much of it: the time
            // is looked at every turn, and so is what has piled up.
            let until = Instant::now() + WANTED_WITHIN;
            while self.wanted == 0 {
                let said = self.listen()?;
                if Instant::now() >= until {
                    return Err("the encoder does not ask for pictures".into());
                }
                if self.waiting.len() > MAX_WAITING {
                    return Err("the encoder's frames pile up".into());
                }
                if !said {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            self.wanted -= 1;
            // SAFETY: a live transform and a whole sample.
            unsafe { self.transform.ProcessInput(0, &sample, 0) }
                .map_err(err("does not take the picture"))?;
            let until = Instant::now() + FRAME_WITHIN;
            while self.waiting.is_empty() && Instant::now() < until {
                if !self.listen()? {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        } else {
            // SAFETY: as above.
            unsafe { self.transform.ProcessInput(0, &sample, 0) }
                .map_err(err("does not take the picture"))?;
            // No more than may wait: an encoder that never runs out of
            // frames is not asked for ever.
            while self.waiting.len() <= MAX_WAITING
                && let Some(frame) = self.frame()?
            {
                self.waiting.push_back(frame);
            }
        }
        if self.waiting.len() > MAX_WAITING {
            return Err("the encoder's frames pile up".into());
        }
        let Some(mut bytes) = self.waiting.pop_front() else {
            return Ok(Vec::new());
        };
        if !(bytes.starts_with(&[0, 0, 1]) || bytes.starts_with(&[0, 0, 0, 1])) {
            return Err("the encoder's frames are not in the byte stream format".into());
        }
        if nal::is_keyframe(&bytes) {
            self.keyframe_due = false;
            let has_sets = nal::units(&bytes)
                .any(|unit| unit.first().is_some_and(|h| h & 0x1f == nal::NAL_SPS));
            if !has_sets && !self.header.is_empty() {
                let mut whole = self.header.clone();
                whole.append(&mut bytes);
                bytes = whole;
            }
        }
        Ok(bytes)
    }

    /// The picture in `nv12` as Media Foundation takes it.
    fn sample(&self) -> windows::core::Result<IMFSample> {
        let len = self.nv12.len() as u32;
        // SAFETY: the buffer is locked while it is written, for no more
        // than the room it was made with.
        unsafe {
            let buffer = MFCreateMemoryBuffer(len)?;
            let mut at = std::ptr::null_mut();
            buffer.Lock(&mut at, None, None)?;
            std::ptr::copy_nonoverlapping(self.nv12.as_ptr(), at, self.nv12.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(len)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            let fps = i64::from(self.fps.max(1));
            sample.SetSampleTime(self.count as i64 * 10_000_000 / fps)?;
            sample.SetSampleDuration(10_000_000 / fps)?;
            Ok(sample)
        }
    }

    /// Hears one thing the encoder has to say, if it has: that it wants a
    /// picture, or that a frame is ready (which is then taken). `false`:
    /// it said nothing.
    fn listen(&mut self) -> Result<bool, String> {
        let Some(events) = &self.events else {
            return Ok(false);
        };
        // SAFETY: a live interface; without waiting.
        let event = match unsafe { events.GetEvent(MF_EVENT_FLAG_NO_WAIT) } {
            Ok(event) => event,
            Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => return Ok(false),
            Err(e) => return Err(err("the encoder failed")(e)),
        };
        // SAFETY: a live event.
        let kind = unsafe { event.GetType() }.map_err(err("the encoder failed"))?;
        if kind == METransformNeedInput.0 as u32 {
            self.wanted = self.wanted.saturating_add(1);
        } else if kind == METransformHaveOutput.0 as u32
            && let Some(frame) = self.frame()?
        {
            self.waiting.push_back(frame);
        }
        Ok(true)
    }

    /// The next frame the encoder has, or `None` when it wants a picture
    /// first.
    fn frame(&mut self) -> Result<Option<Vec<u8>>, String> {
        for _ in 0..2 {
            let mut out = MFT_OUTPUT_DATA_BUFFER::default();
            // SAFETY: COM calls on live objects. `out` is the transform's
            // own structure; what it leaves in it is taken out below,
            // whatever the call answered, and so let go once.
            unsafe {
                if !self.brings_samples {
                    let room = self.frame_room.max(self.width * self.height);
                    let made = MFCreateSample().and_then(|sample| {
                        sample.AddBuffer(&MFCreateMemoryBuffer(room)?)?;
                        Ok(sample)
                    });
                    out.pSample = ManuallyDrop::new(Some(made.map_err(err("no memory"))?));
                }
                let mut status = 0u32;
                let mut outs = [out];
                let done = self.transform.ProcessOutput(0, &mut outs, &mut status);
                let [mut out] = outs;
                let sample = ManuallyDrop::take(&mut out.pSample);
                drop(ManuallyDrop::take(&mut out.pEvents));
                match done {
                    Ok(()) => {}
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(None),
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                        // It names its stream anew: take the first it
                        // offers, and ask again.
                        let kind = self
                            .transform
                            .GetOutputAvailableType(0, 0)
                            .map_err(err("the encoder changed its stream"))?;
                        self.transform
                            .SetOutputType(0, &kind, 0)
                            .map_err(err("the encoder changed its stream"))?;
                        continue;
                    }
                    Err(e) => return Err(err("the encoder failed")(e)),
                }
                let Some(sample) = sample else {
                    return Ok(None);
                };
                let buffer = sample
                    .ConvertToContiguousBuffer()
                    .map_err(err("the frame cannot be read"))?;
                let (mut at, mut len) = (std::ptr::null_mut(), 0u32);
                buffer
                    .Lock(&mut at, None, Some(&mut len))
                    .map_err(err("the frame cannot be read"))?;
                let fits = !at.is_null() && len as usize <= MAX_FRAME_BYTES;
                let bytes = if fits {
                    std::slice::from_raw_parts(at, len as usize).to_vec()
                } else {
                    Vec::new()
                };
                let _ = buffer.Unlock();
                if !fits {
                    return Err("the encoder's frame is too large".into());
                }
                if bytes.is_empty() {
                    return Ok(None);
                }
                return Ok(Some(bytes));
            }
        }
        Err("the encoder keeps changing its stream".into())
    }
}

/// The H.264 encoders Windows names for `flags`, [`MAX_TRIED`] at most.
fn activates(flags: MFT_ENUM_FLAG) -> Vec<IMFActivate> {
    let Some(_started) = Started::new() else {
        return Vec::new();
    };
    let from = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: MFVideoFormat_NV12,
    };
    let to = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: MFVideoFormat_H264,
    };
    let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    // SAFETY: Windows writes a list of `count` objects it has made for
    // the caller; each is taken out once and the list's memory freed.
    unsafe {
        let found = MFTEnumEx(
            MFT_CATEGORY_VIDEO_ENCODER,
            flags,
            Some(&from),
            Some(&to),
            &mut list,
            &mut count,
        );
        if found.is_err() || list.is_null() {
            return Vec::new();
        }
        let all: Vec<IMFActivate> = (0..count as usize)
            .filter_map(|i| std::ptr::read(list.add(i)))
            .collect();
        CoTaskMemFree(Some(list.cast()));
        all.into_iter().take(MAX_TRIED).collect()
    }
}

impl crate::card::Card for MfEncoder {
    fn encode(&mut self, picture: &Picture, keyframe: bool) -> Result<Vec<u8>, String> {
        MfEncoder::encode(self, picture, keyframe)
    }

    fn set_bitrate(&mut self, bitrate_bps: u32) {
        MfEncoder::set_bitrate(self, bitrate_bps);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::MfEncoder;
    use crate::card::{self, Card, Limits, Maker, Trust};
    use crate::{Content, Decoder, ScreenEncoder, nal};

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
        if let Err(why) = MfEncoder::system(1280, 720, 30.0, 4_000_000) {
            assert!(
                std::env::var_os("SCHATTER_MF_MUST_RUN").is_none(),
                "the system's encoder is not here: {why}"
            );
            println!("not run: the system's encoder is not here ({why})");
            return;
        }
        let cards: Maker = Arc::new(|width, height, fps, bitrate| {
            MfEncoder::system(width, height, fps, bitrate)
                .map(|encoder| Box::new(encoder) as Box<dyn Card>)
        });
        // A build for debugging on a machine that does other things:
        // longer than a share waits.
        let patient = Limits {
            made_within: Duration::from_secs(20),
            answer_within: Duration::from_secs(10),
            silent_for: Duration::from_secs(10),
        };
        let trust = Arc::new(Trust::new());
        for size in [(1280u32, 720u32), (1920, 1080), (1366, 768), (322, 182)] {
            let (width, height) = size;
            let at = Instant::now();
            let mut encoder = ScreenEncoder::with_cards(
                size,
                30.0,
                4_000_000,
                Content::Sharp,
                Some(cards.clone()),
                trust.clone(),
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
                    encoder.set_bitrate(1_000_000);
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
