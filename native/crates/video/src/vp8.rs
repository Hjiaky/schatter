//! VP8 in and out, for a viewer whose browser cannot show H.264: the
//! encoder and decoder of the `vp8-encoder` and `vp8-decoder` crates, in
//! Rust (the decoder's loop filter has SSE2 and NEON kernels, the rest is
//! safe code), so nothing is built from C and nothing is needed on the
//! system.
//!
//! A share is sent in VP8 only when a viewer needs it (the server says so,
//! `screen_codecs`); H.264 stays the codec a share starts in. The stream is
//! what a browser's own VP8 is: keyframes first and when asked and at no
//! other time, no temporal layers, colours BT.601 in limited range (the
//! only ones RFC 6386 names).

use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::codec::{MAX_BITRATE, MIN_BITRATE, checked_size};
use crate::{Colour, Encode, I420, MAX_DIMENSION, MAX_FRAME_BYTES, Picture, Yuv, i420_to_bgra_as};

/// Encodes pictures of one size into a VP8 stream, on the processor, on
/// the thread that calls it.
///
/// It is held to what [`Encode`] says of H.264 where the codec allows: one
/// frame a picture, a keyframe first and when asked for and none at
/// intervals, nothing above [`MAX_FRAME_BYTES`], the same sizes, frame
/// rates and bit rates. A picture it leaves out to hold the bit rate is an
/// empty `Vec`; a keyframe is never left out.
pub struct Vp8Encoder {
    inner: vp8_encoder::Encoder,
    width: u32,
    height: u32,
    fps: f32,
    bitrate: u32,
}

impl Vp8Encoder {
    /// An encoder for pictures of exactly `width` × `height` (even, at most
    /// 3840 × 2160 as the H.264 one), at about `fps` pictures a second
    /// (brought into 1..=60) and `bitrate_bps` (brought into 50 kbit/s..=50
    /// Mbit/s).
    pub fn new(width: u32, height: u32, fps: f32, bitrate_bps: u32) -> Result<Self, String> {
        let fps = checked_size(width, height, fps)?;
        let bitrate = bitrate_bps.clamp(MIN_BITRATE, MAX_BITRATE);
        let config = vp8_encoder::EncoderConfig::new(width, height, whole(fps), bitrate);
        let inner = vp8_encoder::Encoder::new(config)
            .map_err(|e| format!("cannot start the VP8 encoder: {e}"))?;
        Ok(Self {
            inner,
            width,
            height,
            fps,
            bitrate,
        })
    }
}

/// A frame rate as the encoder takes it: whole pictures a second, 1..=60.
fn whole(fps: f32) -> u32 {
    fps.round().clamp(1.0, 60.0) as u32
}

impl Encode for Vp8Encoder {
    fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn bitrate(&self) -> u32 {
        self.bitrate
    }

    fn fps(&self) -> f32 {
        self.fps
    }

    fn set_bitrate(&mut self, bitrate_bps: u32) -> Result<(), String> {
        self.bitrate = bitrate_bps.clamp(MIN_BITRATE, MAX_BITRATE);
        self.inner.set_rates(self.bitrate, whole(self.fps));
        Ok(())
    }

    fn set_fps(&mut self, fps: f32) -> Result<(), String> {
        if !fps.is_finite() {
            return Err("frame rate is not a number".into());
        }
        self.fps = fps.clamp(1.0, 60.0);
        self.inner.set_rates(self.bitrate, whole(self.fps));
        Ok(())
    }

    fn encode_i420(&mut self, frame: &I420, keyframe: bool) -> Result<Vec<u8>, String> {
        if (frame.width, frame.height) != (self.width, self.height) {
            return Err(format!(
                "picture is {}x{}, the encoder takes {}x{}",
                frame.width, frame.height, self.width, self.height
            ));
        }
        let picture = vp8_decoder::Picture::from_i420(&frame.data, frame.width, frame.height)
            .ok_or("picture is shorter than its size")?;
        // The encoder is Rust and checks what it is given; should it fail
        // all the same, that ends the share, not the program.
        let encoded = catch_unwind(AssertUnwindSafe(|| self.inner.encode(&picture, keyframe)))
            .map_err(|_| "the VP8 encoder failed".to_string())?
            .map_err(|e| format!("cannot encode: {e}"))?;
        let Some(encoded) = encoded else {
            // Left out to hold the bit rate; a keyframe asked for comes
            // with the next picture (`key_pending` in the encoder).
            if keyframe {
                self.inner.request_keyframe();
            }
            return Ok(Vec::new());
        };
        if encoded.data.len() > MAX_FRAME_BYTES {
            // Too large to be taken by a receiver: the next is a whole
            // picture again, at the rate control's next quantizer.
            self.inner.request_keyframe();
            return Err(format!(
                "frame of {} bytes is too large",
                encoded.data.len()
            ));
        }
        Ok(encoded.data)
    }

    fn hardware(&self) -> bool {
        false
    }

    fn name(&self) -> &'static str {
        "VP8"
    }
}

/// Decodes one VP8 stream (one person's screen) into pictures.
///
/// What it is fed comes from the network and is hostile. A frame above
/// [`MAX_FRAME_BYTES`] is refused, as is a keyframe that announces a
/// picture wider or higher than [`MAX_DIMENSION`], before the decoder
/// allocates for it; interframes are not passed on until a keyframe has
/// been decoded; and a decoder that fails anyway is a frame that does not
/// decode, never a panic.
pub struct Vp8Decoder {
    inner: vp8_decoder::Decoder,
    /// Whether the next picture has to be a keyframe: at the start and
    /// after every frame that failed.
    need_keyframe: bool,
    /// Whether a keyframe was decoded at some point.
    started: bool,
    /// The most pixels a keyframe may announce.
    max_pixels: u64,
}

impl Default for Vp8Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Vp8Decoder {
    /// A decoder for a new stream.
    pub fn new() -> Self {
        Self::with_max_pixels(u64::from(MAX_DIMENSION) * u64::from(MAX_DIMENSION))
    }

    /// A decoder whose keyframes may announce at most `max_pixels` (and
    /// [`MAX_DIMENSION`] a side): a film's are held to fewer than a
    /// screen's.
    pub fn with_max_pixels(max_pixels: u64) -> Self {
        let mut inner = vp8_decoder::Decoder::new();
        inner.set_max_pixels(max_pixels);
        Self {
            inner,
            need_keyframe: true,
            started: false,
            max_pixels,
        }
    }

    /// One frame as it came off the network: a raw VP8 frame, from its
    /// frame tag on (RFC 7741 takes the payload descriptor off).
    ///
    /// The same as [`crate::Decoder::decode`]: `Ok(None)` is nothing to
    /// show (before the first keyframe, an empty frame, a frame that is not
    /// to be shown); `Err` is a frame that did not decode, and every
    /// interframe after it is one too until the next keyframe; the caller
    /// asks the sender for one. Never panics, whatever the bytes.
    pub fn decode(&mut self, frame: &[u8]) -> Result<Option<Picture>, String> {
        self.decode_with(frame, |yuv| {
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
        .inspect_err(|_| {
            self.need_keyframe = true;
            self.inner.reset();
        })
    }

    /// [`Vp8Decoder::decode`], with the picture handed to `show` as the
    /// decoder holds it ([`Yuv`]), as [`crate::Decoder::decode_with`] does
    /// for H.264: converted once, at the size it is wanted at, or not at
    /// all. `show` is called for every picture that `decode` would give.
    pub fn decode_with<R>(
        &mut self,
        frame: &[u8],
        show: impl FnOnce(Yuv<'_>) -> R,
    ) -> Result<Option<R>, String> {
        let result = self.decode_checked(frame, show);
        if result.is_err() {
            self.need_keyframe = true;
            self.inner.reset();
        }
        result
    }

    /// A frame before the next one never arrived (the caller knows by the
    /// packets' numbers, or dropped one it could not keep up with). VP8
    /// cannot tell by itself, and would draw what follows on a picture
    /// that is not there: nothing is decoded again until a keyframe.
    pub fn lost(&mut self) {
        self.need_keyframe = true;
        self.inner.reset();
    }

    fn decode_checked<R>(
        &mut self,
        frame: &[u8],
        show: impl FnOnce(Yuv<'_>) -> R,
    ) -> Result<Option<R>, String> {
        if frame.is_empty() {
            return Ok(None);
        }
        if frame.len() > MAX_FRAME_BYTES {
            return Err(format!("frame of {} bytes is too large", frame.len()));
        }
        let info = vp8_decoder::frame_info(frame).map_err(|e| format!("damaged frame: {e}"))?;
        if let Some(size) = info.dimensions {
            let (width, height) = (u32::from(size.width), u32::from(size.height));
            if width > MAX_DIMENSION
                || height > MAX_DIMENSION
                || u64::from(width) * u64::from(height) > self.max_pixels
            {
                return Err(format!("picture of {width}x{height} is not accepted"));
            }
        } else if self.need_keyframe {
            return if self.started {
                Err("waiting for a keyframe".into())
            } else {
                Ok(None)
            };
        }
        let decoded = catch_unwind(AssertUnwindSafe(|| match self.inner.decode(frame) {
            Ok(Some(picture)) => Ok(Some(show(Yuv {
                y: picture.y,
                u: picture.u,
                v: picture.v,
                strides: (picture.y_stride, picture.uv_stride, picture.uv_stride),
                width: picture.width,
                height: picture.height,
                colour: Colour::default(),
            }))),
            Ok(None) => Ok(None),
            Err(e) => Err(format!("cannot decode frame: {e}")),
        }))
        .map_err(|_| "the VP8 decoder failed".to_string())??;
        if info.keyframe {
            self.started = true;
            self.need_keyframe = false;
        }
        Ok(decoded)
    }
}
