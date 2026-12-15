//! H.264 in, by way of OpenH264 (out is `encoder.rs`).

use openh264::decoder::Decoder as H264Decoder;
use openh264::formats::YUVSource;

use crate::nal::{self, NAL_IDR, NAL_PARTITION_A, NAL_PARTITION_C, NAL_PPS, NAL_SLICE, NAL_SPS};
use crate::{Colour, MAX_DIMENSION, MAX_FRAME_BYTES, Picture, i420_to_bgra_as};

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
        let result = self.decode_checked(annexb);
        if result.is_err() {
            self.need_keyframe = true;
        }
        result
    }

    fn decode_checked(&mut self, annexb: &[u8]) -> Result<Option<Picture>, String> {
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
        let picture = i420_to_bgra_as(
            yuv.y(),
            yuv.u(),
            yuv.v(),
            yuv.strides(),
            width as u32,
            height as u32,
            self.colour,
        )?;
        if idr {
            self.started = true;
            self.need_keyframe = false;
        }
        Ok(Some(picture))
    }
}
