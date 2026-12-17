//! H.264 in, by way of OpenH264 (out is `encoder.rs`).

use openh264::decoder::Decoder as H264Decoder;
use openh264::formats::YUVSource;

use crate::convert::{Order, Planes, planes_to_pixels};
use crate::nal::{self, NAL_IDR, NAL_PARTITION_A, NAL_PARTITION_C, NAL_PPS, NAL_SLICE, NAL_SPS};
use crate::{Colour, MAX_DIMENSION, MAX_FRAME_BYTES, Picture};

/// What a frame came to in [`Decoder::decode_into`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decoded {
    /// Nothing to show yet: before the first keyframe, for an empty frame
    /// and for a frame of parameter sets alone.
    Nothing,
    /// A picture, and it is the one handed out last: the buffer was not
    /// touched, and what shows it can stay as it is.
    Unchanged,
    /// A new picture, of this size, is in the buffer.
    Picture { width: u32, height: u32 },
    /// A picture was decoded and, as asked, not turned into pixels.
    Unseen,
}

/// What is to become of a decoded picture.
enum Want<'a> {
    /// Pixels in a buffer of their own, whatever came before.
    Fresh(&'a mut Vec<u8>),
    /// Pixels in `order` in this buffer, unless they are the last ones.
    Changed(Order, &'a mut Vec<u8>),
    /// None: a newer frame is waiting.
    Nothing,
}

/// The planes of the picture handed out last, as they came from the
/// decoder but without padding, to tell the same picture again by.
#[derive(Default)]
struct Last {
    size: (u32, u32),
    colour: Colour,
    planes: Vec<u8>,
}

impl Last {
    /// Makes this the planes of `p` and says whether they were already: in
    /// one pass, which copies only the rows that differ.
    fn update(&mut self, p: &Planes, colour: Colour) -> bool {
        let size = (p.width(), p.height());
        let len: usize = p.rows().map(<[u8]>::len).sum();
        if self.size != size || self.colour != colour || self.planes.len() != len {
            self.planes.clear();
            self.planes.reserve(len);
            p.rows().for_each(|row| self.planes.extend_from_slice(row));
            (self.size, self.colour) = (size, colour);
            return false;
        }
        let mut same = true;
        let mut kept = self.planes.as_mut_slice();
        for row in p.rows() {
            let (this, rest) = kept.split_at_mut(row.len());
            kept = rest;
            if this != row {
                this.copy_from_slice(row);
                same = false;
            }
        }
        same
    }
}

/// Whether a frame of `bytes` for a picture of `width` by `height` is worth
/// comparing with the last picture: one that spends no more than a bit on
/// each block of 16 by 16 pixels has left nearly all of them as they were.
/// Larger ones, which are nearly all that moving pictures send, are not
/// compared, so that they cost nothing more than they did.
fn maybe_still(bytes: usize, width: u32, height: u32) -> bool {
    let blocks = width.div_ceil(16) as usize * height.div_ceil(16) as usize;
    bytes.saturating_mul(8) <= blocks
}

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
    /// What `decode_into` handed out last; empty when that is to be
    /// forgotten.
    last: Last,
}

impl Decoder {
    /// A decoder for a new stream.
    ///
    /// OpenH264 decodes on the caller's thread. Its own threads (which it
    /// calls experimental) are not used: they decode whole frames side by
    /// side, not the slices of one, so they would put a frame of delay in,
    /// and on this client's own stream (1920 × 1080 in 4 slices, openh264
    /// 0.9.10, by way of `DecodeFrameNoDelay` as the crate calls it) one
    /// thread ended the process in a failed assertion of glibc's mutexes
    /// and two or three hung on their locks at once. A hostile stream would
    /// only be worse. (`examples/decode.rs` tries it with a fourth number.)
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            inner: H264Decoder::new()
                .map_err(|e| format!("cannot start the H.264 decoder: {e}"))?,
            started: false,
            need_keyframe: true,
            scratch: Vec::new(),
            colour: Colour::default(),
            last: Last::default(),
        })
    }

    /// Something before the next frame was lost (it was dropped, or never
    /// arrived): what depends on it cannot be shown, so nothing is until the
    /// next keyframe, and the frames before that are an `Err` each, as after
    /// one that failed.
    pub fn lost(&mut self) {
        self.need_keyframe = true;
    }

    /// The picture `decode_into` handed out last was not shown after all:
    /// the next one is a [`Decoded::Picture`] even if it is the same.
    pub fn forget_shown(&mut self) {
        self.last = Last::default();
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
    /// A frame that never arrived cannot be noticed here in every case
    /// (what follows it mostly decodes, into the wrong picture); the
    /// caller, who numbers the frames, says so with [`Decoder::lost`].
    pub fn decode(&mut self, annexb: &[u8]) -> Result<Option<Picture>, String> {
        let mut bgra = Vec::new();
        Ok(match self.run(annexb, Want::Fresh(&mut bgra))? {
            Decoded::Picture { width, height } => Some(Picture {
                width,
                height,
                bgra,
            }),
            _ => None,
        })
    }

    /// [`Decoder::decode`], with the pixels in `order` and in `out`, which
    /// is written over without being allocated anew or cleared when it has
    /// the length a picture of that size needs (it is made that length
    /// otherwise). A picture that is the same as the one this handed out
    /// last is [`Decoded::Unchanged`] and costs no conversion: `out` is not
    /// touched then, nor on `Err`.
    ///
    /// The same checks and the same `Err`s as `decode`.
    pub fn decode_into(
        &mut self,
        annexb: &[u8],
        order: Order,
        out: &mut Vec<u8>,
    ) -> Result<Decoded, String> {
        self.run(annexb, Want::Changed(order, out))
    }

    /// [`Decoder::decode`] without turning the picture into pixels, for a
    /// frame that a newer one already waits behind: it has to be decoded,
    /// since what comes after builds on it, but nobody would see it.
    /// [`Decoded::Unseen`] when there was a picture.
    pub fn decode_unseen(&mut self, annexb: &[u8]) -> Result<Decoded, String> {
        self.run(annexb, Want::Nothing)
    }

    fn run(&mut self, annexb: &[u8], want: Want) -> Result<Decoded, String> {
        let result = self.decode_checked(annexb, want);
        if result.is_err() {
            self.need_keyframe = true;
        }
        result
    }

    fn decode_checked(&mut self, annexb: &[u8], want: Want) -> Result<Decoded, String> {
        if annexb.is_empty() {
            return Ok(Decoded::Nothing);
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
            return Ok(Decoded::Nothing);
        }
        if other && self.need_keyframe {
            return if self.started {
                Err("waiting for a keyframe".into())
            } else {
                Ok(Decoded::Nothing)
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
                Ok(Decoded::Nothing)
            };
        };
        let (width, height) = yuv.dimensions();
        let max = MAX_DIMENSION as usize;
        if width == 0 || height == 0 || width > max || height > max {
            return Err(format!("picture of {width}x{height} is not accepted"));
        }
        let (width, height) = (width as u32, height as u32);
        let planes = Planes::new(yuv.y(), yuv.u(), yuv.v(), yuv.strides(), width, height)?;
        if idr {
            self.started = true;
            self.need_keyframe = false;
        }
        let picture = Decoded::Picture { width, height };
        Ok(match want {
            Want::Fresh(out) => {
                planes_to_pixels(planes, self.colour, Order::Bgra, out);
                picture
            }
            Want::Changed(order, out) => {
                let still = maybe_still(annexb.len(), width, height);
                if still && self.last.update(&planes, self.colour) {
                    return Ok(Decoded::Unchanged);
                }
                if !still {
                    // What was kept is not this picture: it must not be
                    // taken for it.
                    self.last = Last::default();
                }
                planes_to_pixels(planes, self.colour, order, out);
                picture
            }
            Want::Nothing => Decoded::Unseen,
        })
    }
}
