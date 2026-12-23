//! H.264 out, by way of OpenH264, asked directly: the picture is cut into
//! as many slices as threads encode it. (The `openh264` crate's encoder
//! knows one slice and so one thread, at any number of them asked for.)

use std::ffi::{c_int, c_void};
use std::ptr::null_mut;

use openh264_sys2 as sys;

use crate::codec::{MAX_BITRATE, MIN_BITRATE, checked_size};
use crate::{I420, Picture, bgra_to_i420, nal};

/// What is shared decides what is given up when bits or time are short.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Content {
    /// Text and code: sharp, and pictures are left out before sharpness is.
    #[default]
    Sharp,
    /// Games and video: every picture, less sharp where it has to be.
    Motion,
}

/// The most threads one encoder works on. More slices cost sharpness at
/// the same bit rate, and the rest of the program wants cores too.
const MAX_THREADS: usize = 4;

/// Encodes pictures of one size into an H.264 stream: constrained baseline,
/// Annex B, one access unit per picture, with the parameter sets (SPS, PPS)
/// in front of every keyframe.
pub struct Encoder {
    /// OpenH264's encoder, made by `WelsCreateSVCEncoder` and destroyed in
    /// `drop`; never null, never shared.
    raw: *mut sys::ISVCEncoder,
    width: u32,
    height: u32,
    fps: f32,
    bitrate: u32,
    /// The time stamp, in milliseconds, of the next picture: the rate control
    /// wants them, and they must keep rising when `fps` changes.
    clock_ms: f64,
    /// Pictures handed in so far.
    count: u64,
    /// A keyframe was asked for and has not come out yet.
    keyframe_due: bool,
    /// What the encoder says of the picture it made; large, so kept.
    info: Box<sys::SFrameBSInfo>,
}

// SAFETY: the encoder is one object behind a pointer nobody else holds; it
// has no ties to the thread that made it (OpenH264 starts its own).
unsafe impl Send for Encoder {}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: `raw` came from WelsCreateSVCEncoder and is let go once.
        unsafe {
            if let Some(uninitialize) = (**self.raw).Uninitialize {
                uninitialize(self.raw);
            }
            sys::source::APILoader::WelsDestroySVCEncoder(self.raw);
        }
    }
}

/// How many threads (and slices) a picture of this height is encoded on:
/// what the machine has, [`MAX_THREADS`] at most, and no slice lower than
/// some 270 rows, under which slices cost more than they save.
fn threads_for(height: u32) -> usize {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    cores.min(MAX_THREADS).min((height as usize / 270).max(1))
}

impl Encoder {
    /// For pictures of exactly this size, sharp. See [`Encoder::with`].
    pub fn new(width: u32, height: u32, fps: f32, bitrate_bps: u32) -> Result<Self, String> {
        Self::with(width, height, fps, bitrate_bps, Content::Sharp)
    }

    /// For pictures of exactly this size. `Err` when the size is odd, empty
    /// or more than OpenH264 encodes: 3840×2160, or 2160×3840 upright (which
    /// is below [`crate::MAX_DIMENSION`]).
    ///
    /// `fps` is the rate pictures will be handed in at and `bitrate_bps` the
    /// rate aimed for; the encoder skips pictures rather than exceed it by
    /// much. `fps` is held to 1..=60, the bit rate to 50 kbit/s..=50 Mbit/s.
    /// Keyframes come first and when asked for, not at intervals; OpenH264
    /// adds one where nearly all of the picture changed at once (which it
    /// does not let be switched off for screen content).
    pub fn with(
        width: u32,
        height: u32,
        fps: f32,
        bitrate_bps: u32,
        content: Content,
    ) -> Result<Self, String> {
        Self::make(width, height, fps, bitrate_bps, content, false)
    }

    /// [`Encoder::with`], but as a graphics card's encoder does it, for the
    /// stand-ins of one: a whole picture comes only first and when asked
    /// for, never because the picture changed all over, and the bit rate
    /// is held by giving up sharpness, not pictures.
    pub(crate) fn steady(
        width: u32,
        height: u32,
        fps: f32,
        bitrate_bps: u32,
        content: Content,
    ) -> Result<Self, String> {
        Self::make(width, height, fps, bitrate_bps, content, true)
    }

    fn make(
        width: u32,
        height: u32,
        fps: f32,
        bitrate_bps: u32,
        content: Content,
        steady: bool,
    ) -> Result<Self, String> {
        let fps = checked_size(width, height, fps)?;
        let bitrate = bitrate_bps.clamp(MIN_BITRATE, MAX_BITRATE);
        let threads = threads_for(height);

        let mut raw: *mut sys::ISVCEncoder = null_mut();
        // SAFETY: the call writes the new encoder to `raw` or fails.
        let made = unsafe { sys::source::APILoader::WelsCreateSVCEncoder(&raw mut raw) };
        if made != 0 || raw.is_null() {
            return Err("cannot start the H.264 encoder".into());
        }
        // From here on dropping `encoder` lets go of `raw`.
        let encoder = Self {
            raw,
            width,
            height,
            fps,
            bitrate,
            clock_ms: 0.0,
            count: 0,
            keyframe_due: false,
            info: Box::default(),
        };
        let fail = || "cannot start the H.264 encoder".to_string();
        // SAFETY: `raw` is a live encoder; every structure handed to it is
        // one of its own, filled in by it first, and outlives the call.
        unsafe {
            let table = &**raw;
            let mut quiet: c_int = sys::WELS_LOG_QUIET as c_int;
            if let Some(set) = table.SetOption {
                set(
                    raw,
                    sys::ENCODER_OPTION_TRACE_LEVEL,
                    (&raw mut quiet).cast::<c_void>(),
                );
            }
            let mut p = sys::SEncParamExt::default();
            if table.GetDefaultParams.ok_or_else(fail)?(raw, &raw mut p) != 0 {
                return Err(fail());
            }
            p.iUsageType = match content {
                Content::Sharp => sys::SCREEN_CONTENT_REAL_TIME,
                Content::Motion => sys::CAMERA_VIDEO_REAL_TIME,
            };
            p.iPicWidth = width as c_int;
            p.iPicHeight = height as c_int;
            p.iRCMode = sys::RC_BITRATE_MODE;
            p.iTargetBitrate = bitrate as c_int;
            p.fMaxFrameRate = fps;
            p.bEnableFrameSkip = !steady;
            p.bEnableDenoise = false;
            // Neither works with screen content; asking for them only makes
            // OpenH264 print a warning.
            p.bEnableAdaptiveQuant = false;
            p.bEnableBackgroundDetection = false;
            p.bEnableSceneChangeDetect = !steady;
            p.bEnableLongTermReference = false;
            p.eSpsPpsIdStrategy = sys::CONSTANT_ID;
            p.uiIntraPeriod = 0;
            p.iComplexityMode = match content {
                Content::Sharp => sys::MEDIUM_COMPLEXITY,
                Content::Motion => sys::LOW_COMPLEXITY,
            };
            p.iMultipleThreadIdc = threads as u16;
            p.iLoopFilterDisableIdc = 0;
            p.iSpatialLayerNum = 1;
            // Screen content: every other picture is one no picture refers
            // to (a P picture with nal_ref_idc 0, plain baseline). OpenH264
            // hashes every reference picture on one thread to search text
            // that moved, and when little changes that is most of a
            // picture's time; this way it does so half as often, which
            // takes a quarter to a third off the time a picture of text
            // takes (`examples/measure.rs`). The pictures in between are
            // allowed a QP 2 higher, and what they change is sent again
            // with the next reference; text is as sharp as before, scrolling
            // costs some 7% more bits and a jump less. Moving pictures gain
            // nothing from it and lose pictures where all of it scrolls.
            // Three layers would need two references, which OpenH264's
            // screen content does not take (it asserts there is one); the
            // one is named so that nothing else decides it.
            match content {
                Content::Sharp => {
                    p.iTemporalLayerNum = 2;
                    p.iNumRefFrame = 1;
                }
                Content::Motion => p.iTemporalLayerNum = 1,
            }
            let layer = &mut p.sSpatialLayers[0];
            layer.uiProfileIdc = sys::PRO_BASELINE;
            layer.iVideoWidth = width as c_int;
            layer.iVideoHeight = height as c_int;
            layer.fFrameRate = fps;
            layer.iSpatialBitrate = bitrate as c_int;
            layer.iMaxSpatialBitrate = bitrate as c_int;
            // BT.601, limited range: what `bgra_to_i420` writes.
            layer.bVideoSignalTypePresent = true;
            layer.bFullRange = false;
            layer.bColorDescriptionPresent = true;
            layer.uiColorPrimaries = 6;
            layer.uiTransferCharacteristics = 6;
            layer.uiColorMatrix = 6;
            if threads > 1 {
                layer.sSliceArgument.uiSliceMode = sys::SM_FIXEDSLCNUM_SLICE;
                layer.sSliceArgument.uiSliceNum = threads as u32;
            } else {
                layer.sSliceArgument.uiSliceMode = sys::SM_SINGLE_SLICE;
                layer.sSliceArgument.uiSliceNum = 1;
            }
            if table.InitializeExt.ok_or_else(fail)?(raw, &raw const p) != 0 {
                return Err(fail());
            }
            let mut format: c_int = sys::videoFormatI420 as c_int;
            let set = table.SetOption.ok_or_else(fail)?;
            if set(
                raw,
                sys::ENCODER_OPTION_DATAFORMAT,
                (&raw mut format).cast::<c_void>(),
            ) != 0
            {
                return Err(fail());
            }
        }
        Ok(encoder)
    }

    /// The size of the pictures this encoder takes.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The bit rate aimed for, in bits per second.
    pub fn bitrate(&self) -> u32 {
        self.bitrate
    }

    /// The rate pictures are expected at, in frames per second.
    pub fn fps(&self) -> f32 {
        self.fps
    }

    /// Changes the bit rate aimed for while the encoder runs: no new encoder,
    /// no keyframe. Held to 50 kbit/s..=50 Mbit/s like in [`Encoder::with`]
    /// (a value outside is brought into it, not refused); the rate it already
    /// has changes nothing. The pictures after it follow the new rate within
    /// a few frames.
    pub fn set_bitrate(&mut self, bitrate_bps: u32) -> Result<(), String> {
        let bitrate = bitrate_bps.clamp(MIN_BITRATE, MAX_BITRATE);
        if bitrate == self.bitrate {
            return Ok(());
        }
        // The layer was made with a ceiling as high as its target, and
        // OpenH264 refuses a target above it. So the ceiling goes up before
        // the target and down after it. The layer is named: asked for all
        // of them, OpenH264 leaves the ceiling of each where it was.
        let order = if bitrate > self.bitrate {
            [sys::ENCODER_OPTION_MAX_BITRATE, sys::ENCODER_OPTION_BITRATE]
        } else {
            [sys::ENCODER_OPTION_BITRATE, sys::ENCODER_OPTION_MAX_BITRATE]
        };
        for option in order {
            let mut info = sys::SBitrateInfo {
                iLayer: sys::SPATIAL_LAYER_0,
                iBitrate: bitrate as c_int,
            };
            // SAFETY: these options take a pointer to an `SBitrateInfo`.
            let code = unsafe { self.set_option(option, (&raw mut info).cast()) };
            if code != 0 {
                return Err(format!("cannot change the bit rate: error {code}"));
            }
        }
        self.bitrate = bitrate;
        Ok(())
    }

    /// Changes the rate pictures are handed in at while the encoder runs,
    /// held to 1..=60 like in [`Encoder::with`]; `NaN` and infinity are
    /// refused. Time stamps go on from where they were, so they keep rising.
    pub fn set_fps(&mut self, fps: f32) -> Result<(), String> {
        if !fps.is_finite() {
            return Err("frame rate is not a number".into());
        }
        let mut fps = fps.clamp(1.0, 60.0);
        if fps == self.fps {
            return Ok(());
        }
        // SAFETY: the option takes a pointer to a `float`.
        let code =
            unsafe { self.set_option(sys::ENCODER_OPTION_FRAME_RATE, (&raw mut fps).cast()) };
        if code != 0 {
            return Err(format!("cannot change the frame rate: error {code}"));
        }
        self.fps = fps;
        Ok(())
    }

    /// OpenH264's `SetOption`; 0 when it took it.
    ///
    /// # Safety
    /// `value` points to what `option` takes, for as long as the call.
    unsafe fn set_option(&mut self, option: sys::ENCODER_OPTION, value: *mut c_void) -> c_int {
        // SAFETY: the encoder is live; the rest is the caller's to keep.
        unsafe {
            match (**self.raw).SetOption {
                Some(set) => set(self.raw, option, value),
                None => -1,
            }
        }
    }

    /// Encodes one picture (must have the encoder's size, else `Err`).
    /// `keyframe` forces an IDR frame; the first frame is one anyway. An
    /// empty `Vec` means the encoder skipped the frame to hold the bit rate;
    /// a keyframe that was asked for and skipped comes with the next frame
    /// that is not.
    pub fn encode(&mut self, picture: &Picture, keyframe: bool) -> Result<Vec<u8>, String> {
        if (picture.width, picture.height) != (self.width, self.height) {
            return Err(format!(
                "picture is {}x{}, the encoder takes {}x{}",
                picture.width, picture.height, self.width, self.height
            ));
        }
        let data = bgra_to_i420(&picture.bgra, picture.width, picture.height)?;
        self.encode_i420(
            &I420 {
                width: picture.width,
                height: picture.height,
                data,
            },
            keyframe,
        )
    }

    /// [`Encoder::encode`] for a picture that is I420 already
    /// ([`crate::to_i420`]).
    pub fn encode_i420(&mut self, frame: &I420, keyframe: bool) -> Result<Vec<u8>, String> {
        if (frame.width, frame.height) != (self.width, self.height) {
            return Err(format!(
                "picture is {}x{}, the encoder takes {}x{}",
                frame.width, frame.height, self.width, self.height
            ));
        }
        let (w, h) = (self.width as usize, self.height as usize);
        let (y, u, v) = frame.planes();
        if y.len() != w * h {
            return Err("the picture's bytes do not match its size".into());
        }

        self.keyframe_due |= keyframe;
        let source = sys::SSourcePicture {
            iColorFormat: sys::videoFormatI420 as c_int,
            iStride: [w as c_int, (w / 2) as c_int, (w / 2) as c_int, 0],
            pData: [
                y.as_ptr().cast_mut(),
                u.as_ptr().cast_mut(),
                v.as_ptr().cast_mut(),
                null_mut(),
            ],
            iPicWidth: w as c_int,
            iPicHeight: h as c_int,
            uiTimeStamp: self.clock_ms as i64,
            bPsnrY: false,
            bPsnrU: false,
            bPsnrV: false,
        };
        let fail = || "cannot encode picture".to_string();
        // SAFETY: a live encoder; the planes have the size and strides
        // named, are only read (its interface has no word for that) and
        // outlive the call; `info` is its own structure and lives as long
        // as this object.
        unsafe {
            let table = &**self.raw;
            if self.keyframe_due && self.count > 0 {
                table.ForceIntraFrame.ok_or_else(fail)?(self.raw, true);
            }
            let done = table.EncodeFrame.ok_or_else(fail)?(
                self.raw,
                &raw const source,
                &raw mut *self.info,
            );
            if done != 0 {
                return Err(fail());
            }
        }
        self.clock_ms += 1000.0 / self.fps as f64;
        self.count += 1;
        if self.info.eFrameType == sys::videoFrameTypeSkip {
            return Ok(Vec::new());
        }
        let mut bytes = Vec::with_capacity(self.info.iFrameSizeInBytes.max(0) as usize);
        let layers = usize::try_from(self.info.iLayerNum).unwrap_or(0);
        for layer in self.info.sLayerInfo.iter().take(layers) {
            let units = usize::try_from(layer.iNalCount).unwrap_or(0);
            if layer.pBsBuf.is_null() || layer.pNalLengthInByte.is_null() {
                continue;
            }
            // SAFETY: OpenH264 says the layer has `units` lengths, and that
            // many bytes in all behind `pBsBuf`, until the next call.
            unsafe {
                let lengths = std::slice::from_raw_parts(layer.pNalLengthInByte, units);
                let total: usize = lengths.iter().map(|&n| n.max(0) as usize).sum();
                bytes.extend_from_slice(std::slice::from_raw_parts(layer.pBsBuf, total));
            }
        }
        if nal::is_keyframe(&bytes) {
            self.keyframe_due = false;
        }
        Ok(bytes)
    }
}
