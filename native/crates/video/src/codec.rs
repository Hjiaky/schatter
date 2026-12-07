//! H.264 in and out, by way of OpenH264. (The encoders of a graphics card
//! are beside it: see [`crate::Encode`].)

use std::os::raw::c_int;

use openh264::Timestamp;
use openh264::decoder::Decoder as H264Decoder;
use openh264::encoder::{
    BitRate, Complexity, Encoder as H264Encoder, EncoderConfig, FrameRate, FrameType,
    IntraFramePeriod, Profile, RateControlMode, SpsPpsStrategy, UsageType, VuiConfig,
};
use openh264::formats::{YUVSlices, YUVSource};

use crate::nal::{self, NAL_IDR, NAL_PARTITION_A, NAL_PARTITION_C, NAL_PPS, NAL_SLICE, NAL_SPS};
use crate::{
    Colour, MAX_DIMENSION, MAX_FRAME_BYTES, Picture, Yuv, bgra_to_i420, i420_to_bgra_as,
};

/// Decodes one H.264 stream (one person's screen) into pictures.
///
/// OpenH264 is C++; so that as little as possible of a hostile stream reaches
/// it, a frame is taken apart here first. Only slices and parameter sets are
/// passed on (other NAL units, such as SEI, are dropped), a sequence
/// parameter set that announces pictures above [`MAX_DIMENSION`] is refused
/// before the decoder allocates for it, and slices that depend on earlier
/// pictures are not passed on until a keyframe has been decoded.
pub struct Decoder {
    inner: H264Decoder,
    /// Whether a keyframe was decoded at some point.
    started: bool,
    /// Whether the next picture has to be a keyframe: at the start and after
    /// every frame that failed.
    need_keyframe: bool,
    /// What of a frame is handed to OpenH264.
    scratch: Vec<u8>,
    /// How the stream says its colours are to be read.
    colour: Colour,
}

impl Decoder {
    /// A decoder for a new stream.
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            inner: H264Decoder::new()
                .map_err(|e| format!("cannot start the H.264 decoder: {e}"))?,
            started: false,
            need_keyframe: true,
            scratch: Vec::new(),
            colour: Colour::default(),
        })
    }

    /// One frame as it came off the network: an access unit in Annex B
    /// format.
    ///
    /// `Ok(None)`: nothing to show yet, which is the case before the first
    /// keyframe, for an empty frame and for a frame of parameter sets alone.
    /// `Err`: this frame could not be decoded, and neither can those after it
    /// until the next keyframe (each of them is an `Err` too); the caller
    /// asks the sender for a keyframe. Never panics, whatever the bytes.
    ///
    /// Frames above [`MAX_FRAME_BYTES`] and pictures above [`MAX_DIMENSION`]
    /// in width or height are refused.
    ///
    /// A frame that never arrived cannot be noticed here in every case; the
    /// caller, who numbers the frames, should treat a gap like an `Err`.
    pub fn decode(&mut self, annexb: &[u8]) -> Result<Option<Picture>, String> {
        self.decode_with(annexb, |yuv| {
            i420_to_bgra_as(
                yuv.y,
                yuv.u,
                yuv.v,
                yuv.strides,
                yuv.width,
                yuv.height,
                yuv.colour,
            )
        })?
        .transpose()
        .inspect_err(|_| self.need_keyframe = true)
    }

    /// [`Decoder::decode`], with the picture handed to `show` as the
    /// decoder holds it ([`Yuv`]), so that it is converted once, at the
    /// size it is wanted at, or not at all. `show` is called for every
    /// picture that `decode` would give.
    pub fn decode_with<R>(
        &mut self,
        annexb: &[u8],
        show: impl FnOnce(Yuv<'_>) -> R,
    ) -> Result<Option<R>, String> {
        let result = self.decode_checked(annexb, show);
        if result.is_err() {
            self.need_keyframe = true;
        }
        result
    }

    fn decode_checked<R>(
        &mut self,
        annexb: &[u8],
        show: impl FnOnce(Yuv<'_>) -> R,
    ) -> Result<Option<R>, String> {
        if annexb.is_empty() {
            return Ok(None);
        }
        if annexb.len() > MAX_FRAME_BYTES {
            return Err(format!("frame of {} bytes is too large", annexb.len()));
        }
        self.scratch.clear();
        let (mut units, mut idr, mut other) = (0usize, false, false);
        for unit in nal::units(annexb) {
            units += 1;
            let header = unit.first().copied().unwrap_or(0x80);
            if header & 0x80 != 0 {
                return Err("damaged NAL unit".into());
            }
            match header & 0x1f {
                NAL_SLICE => other = true,
                NAL_IDR => idr = true,
                NAL_SPS => {
                    nal::sps_size(unit)?;
                    self.colour = nal::sps_colour(unit);
                }
                NAL_PPS => {}
                NAL_PARTITION_A..=NAL_PARTITION_C => {
                    return Err("data partitioning is not supported".into());
                }
                _ => continue,
            }
            self.scratch.extend_from_slice(&[0, 0, 0, 1]);
            self.scratch.extend_from_slice(unit);
        }
        if units == 0 {
            return Err("no NAL unit in frame".into());
        }
        if idr && other {
            return Err("keyframe mixed with other slices".into());
        }
        if self.scratch.is_empty() {
            return Ok(None);
        }
        if other && self.need_keyframe {
            return if self.started {
                Err("waiting for a keyframe".into())
            } else {
                Ok(None)
            };
        }

        let decoded = self
            .inner
            .decode(&self.scratch)
            .map_err(|_| "cannot decode frame".to_string())?;
        let Some(yuv) = decoded else {
            return if idr || other {
                // A whole access unit gives a picture; this was part of one.
                Err("frame is incomplete".into())
            } else {
                Ok(None)
            };
        };
        let (width, height) = yuv.dimensions();
        let max = MAX_DIMENSION as usize;
        if width == 0 || height == 0 || width > max || height > max {
            return Err(format!("picture of {width}x{height} is not accepted"));
        }
        let shown = show(Yuv {
            y: yuv.y(),
            u: yuv.u(),
            v: yuv.v(),
            strides: yuv.strides(),
            width: width as u32,
            height: height as u32,
            colour: self.colour,
        });
        if idr {
            self.started = true;
            self.need_keyframe = false;
        }
        Ok(Some(shown))
    }
}

/// The bit rates an encoder is held to.
pub(crate) const MIN_BITRATE: u32 = 50_000;
pub(crate) const MAX_BITRATE: u32 = 50_000_000;

/// The sizes and frame rates every encoder is held to: `Err` when the
/// size is odd, empty or more than OpenH264 encodes (3840×2160, or
/// 2160×3840 upright), or the rate is not a number; otherwise the rate,
/// brought into 1..=60. An encoder on a graphics card may do more, but a
/// share has to be able to go on in software.
pub(crate) fn checked_size(width: u32, height: u32, fps: f32) -> Result<f32, String> {
    if width == 0 || height == 0 || !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        return Err(format!("cannot encode {width}x{height}: not even"));
    }
    if width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(format!("cannot encode {width}x{height}: too large"));
    }
    if width.max(height) > 3840 || width.min(height) > 2160 {
        return Err(format!(
            "cannot encode {width}x{height}: the encoder stops at 3840x2160"
        ));
    }
    if !fps.is_finite() {
        return Err("frame rate is not a number".into());
    }
    Ok(fps.clamp(1.0, 60.0))
}

// What `Encoder::set_bitrate` hands to OpenH264's `SetOption`. The crate that
// has these (`openh264-sys2`) is not one this one depends on, so they are
// written out again from `codec_api.h`: `ENCODER_OPTION_FRAME_RATE`,
// `ENCODER_OPTION_BITRATE`, `ENCODER_OPTION_MAX_BITRATE` and
// `SPATIAL_LAYER_ALL`, and `SBitrateInfo` (two `int`s). Their values are part
// of the library's interface and do not change.
const OPTION_FRAME_RATE: c_int = 4;
const OPTION_BITRATE: c_int = 5;
const OPTION_MAX_BITRATE: c_int = 6;
const SPATIAL_LAYER_ALL: c_int = 4;

#[repr(C)]
struct BitrateInfo {
    layer: c_int,
    bitrate: c_int,
}

/// Encodes pictures of one size into an H.264 stream: constrained baseline,
/// Annex B, one access unit per picture, tuned for screen content, with the
/// parameter sets (SPS, PPS) in front of every keyframe.
pub struct Encoder {
    inner: H264Encoder,
    width: u32,
    height: u32,
    /// The frame rate and bit rate asked for, and those the encoder has: OpenH264
    /// takes options only after the first picture, so until then they differ.
    fps: f32,
    bitrate: u32,
    live_fps: f32,
    live_bitrate: u32,
    /// The time stamp, in milliseconds, of the next picture: the rate control
    /// wants them, and they must keep rising when `fps` changes.
    clock_ms: f64,
    /// Pictures handed in so far.
    count: u64,
    /// A keyframe was asked for and has not come out yet.
    keyframe_due: bool,
}

impl Encoder {
    /// For pictures of exactly this size. `Err` when the size is odd, empty
    /// or more than OpenH264 encodes: 3840×2160, or 2160×3840 upright (which
    /// is below [`MAX_DIMENSION`]).
    ///
    /// `fps` is the rate pictures will be handed in at and `bitrate_bps` the
    /// rate aimed for; the encoder skips pictures rather than exceed it by
    /// much. `fps` is held to 1..=60, the bit rate to 50 kbit/s..=50 Mbit/s.
    /// Keyframes come first and when asked for, not at intervals.
    pub fn new(width: u32, height: u32, fps: f32, bitrate_bps: u32) -> Result<Self, String> {
        let fps = checked_size(width, height, fps)?;
        let bitrate = bitrate_bps.clamp(MIN_BITRATE, MAX_BITRATE);
        let config = EncoderConfig::new()
            .usage_type(UsageType::ScreenContentRealTime)
            .profile(Profile::Baseline)
            .rate_control_mode(RateControlMode::Bitrate)
            .bitrate(BitRate::from_bps(bitrate))
            .max_frame_rate(FrameRate::from_hz(fps))
            .skip_frames(true)
            // Neither works with screen content; asking for them only makes
            // OpenH264 print a warning.
            .adaptive_quantization(false)
            .background_detection(false)
            .sps_pps_strategy(SpsPpsStrategy::ConstantId)
            .intra_frame_period(IntraFramePeriod::from_num_frames(0))
            .complexity(Complexity::Medium)
            .num_threads(1)
            .vui(VuiConfig::bt601());
        let inner = H264Encoder::with_api_config(openh264::OpenH264API::from_source(), config)
            .map_err(|e| format!("cannot start the H.264 encoder: {e}"))?;
        Ok(Self {
            inner,
            width,
            height,
            fps,
            bitrate,
            live_fps: fps,
            live_bitrate: bitrate,
            clock_ms: 0.0,
            count: 0,
            keyframe_due: false,
        })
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
    /// no keyframe. Held to 50 kbit/s..=50 Mbit/s like in [`Encoder::new`]
    /// (a value outside is brought into it, not refused); the rate it already
    /// has changes nothing. The pictures after it follow the new rate within
    /// a few frames. Before the first picture the rate is only noted, and
    /// takes hold after it.
    pub fn set_bitrate(&mut self, bitrate_bps: u32) -> Result<(), String> {
        self.bitrate = bitrate_bps.clamp(MIN_BITRATE, MAX_BITRATE);
        self.sync()
    }

    /// Changes the rate pictures are handed in at while the encoder runs,
    /// held to 1..=60 like in [`Encoder::new`]; `NaN` and infinity are
    /// refused. Time stamps go on from where they were, so they keep rising.
    /// Before the first picture the rate is only noted, and takes hold after
    /// it.
    pub fn set_fps(&mut self, fps: f32) -> Result<(), String> {
        if !fps.is_finite() {
            return Err("frame rate is not a number".into());
        }
        self.fps = fps.clamp(1.0, 60.0);
        self.sync()
    }

    /// Hands what was asked for to OpenH264, if it can take it yet and does
    /// not have it already.
    fn sync(&mut self) -> Result<(), String> {
        if self.count == 0 {
            return Ok(());
        }
        if self.fps != self.live_fps {
            let mut value = self.fps;
            // SAFETY: the option takes a pointer to a `float` and only reads
            // it during the call. The encoder is initialised, as a picture
            // went in.
            let code = unsafe {
                self.inner
                    .raw_api()
                    .set_option(OPTION_FRAME_RATE, (&raw mut value).cast())
            };
            if code != 0 {
                return Err(format!("cannot change the frame rate: error {code}"));
            }
            self.live_fps = self.fps;
        }
        if self.bitrate != self.live_bitrate {
            // `Encoder::new` made the ceiling of the layer as high as the
            // target, and OpenH264 refuses a target above it. So the ceiling
            // goes up before the target and down after it.
            let order = if self.bitrate > self.live_bitrate {
                [OPTION_MAX_BITRATE, OPTION_BITRATE]
            } else {
                [OPTION_BITRATE, OPTION_MAX_BITRATE]
            };
            for option in order {
                let mut info = BitrateInfo {
                    layer: SPATIAL_LAYER_ALL,
                    bitrate: self.bitrate as c_int,
                };
                // SAFETY: the option takes a pointer to an `SBitrateInfo`,
                // which `BitrateInfo` has the layout of, and only reads it
                // during the call. The encoder is initialised, and these
                // options are not among those the wrapper relies on staying
                // as they are.
                let code = unsafe {
                    self.inner
                        .raw_api()
                        .set_option(option, (&raw mut info).cast())
                };
                if code != 0 {
                    return Err(format!("cannot change the bit rate: error {code}"));
                }
            }
            self.live_bitrate = self.bitrate;
        }
        Ok(())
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
            &crate::I420 {
                width: picture.width,
                height: picture.height,
                data,
            },
            keyframe,
        )
    }

    /// [`Encoder::encode`] for a picture that is I420 already
    /// ([`crate::to_i420`]).
    pub fn encode_i420(&mut self, frame: &crate::I420, keyframe: bool) -> Result<Vec<u8>, String> {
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
        let source = YUVSlices::new((y, u, v), (w, h), (w, w / 2, w / 2));

        self.keyframe_due |= keyframe;
        if self.keyframe_due && self.count > 0 {
            self.inner.force_intra_frame();
        }
        let millis = self.clock_ms as u64;
        let stream = self
            .inner
            .encode_at(&source, Timestamp::from_millis(millis))
            .map_err(|e| format!("cannot encode picture: {e}"))?;
        let bytes = if stream.frame_type() == FrameType::Skip {
            Vec::new()
        } else {
            stream.to_vec()
        };
        self.clock_ms += 1000.0 / self.fps as f64;
        self.count += 1;
        if self.count == 1 {
            // The first picture started the encoder; what was asked for
            // before it goes in now. A failure leaves the encoder at the rate
            // it has, which is good enough to go on with.
            if let Err(e) = self.sync() {
                log::warn!("{e}");
                (self.live_fps, self.live_bitrate) = (self.fps, self.bitrate);
            }
        }
        if nal::is_keyframe(&bytes) {
            self.keyframe_due = false;
        }
        Ok(bytes)
    }
}
