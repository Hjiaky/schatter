//! One way to every encoder: the software one ([`Encoder`], OpenH264) and
//! those of a graphics card (VA-API under Linux, Media Foundation under
//! Windows; [`hardware_encoder`] is where a system's plugs in).

use std::sync::atomic::{AtomicBool, Ordering};

use crate::{Content, Encoder, I420, Picture, bgra_to_i420};

/// Encodes pictures of one size into an H.264 stream ([`crate::Vp8Encoder`]:
/// into a VP8 one, to which what follows holds where it is not H.264's).
///
/// What comes out is the same whoever makes it, since a call was agreed on
/// it (`profile-level-id=42e01f`, `packetization-mode=1`) and a receiver
/// cannot ask which encoder it has before it:
///
/// - constrained baseline, so no B-frames and no CABAC;
/// - Annex B, one access unit per picture;
/// - the parameter sets (SPS, PPS) in front of every keyframe;
/// - a keyframe first and when asked for, none at intervals;
/// - no frame above [`crate::MAX_FRAME_BYTES`];
/// - colours BT.601, limited range, and the stream says so (VUI).
///
/// The frame rate is held to 1..=60, the bit rate to 50 kbit/s..=50
/// Mbit/s; a value outside is brought into it, not refused.
pub trait Encode {
    /// The size of the pictures this encoder takes.
    fn size(&self) -> (u32, u32);

    /// The bit rate aimed for, in bits per second.
    fn bitrate(&self) -> u32;

    /// The rate pictures are expected at, in frames per second.
    fn fps(&self) -> f32;

    /// Changes the bit rate aimed for while the encoder runs: no new
    /// encoder, no keyframe.
    fn set_bitrate(&mut self, bitrate_bps: u32) -> Result<(), String>;

    /// Changes the rate pictures are handed in at while the encoder runs;
    /// `NaN` and infinity are refused.
    fn set_fps(&mut self, fps: f32) -> Result<(), String>;

    /// Encodes one picture (must have the encoder's size, else `Err`).
    /// `keyframe` forces an IDR frame; the first frame is one anyway. An
    /// empty `Vec` means the picture was left out to hold the bit rate; a
    /// keyframe that was asked for and left out comes with the next
    /// picture that is not.
    ///
    /// After an `Err` the encoder may be used again, and starts with a
    /// keyframe if it has to; one in hardware is better replaced
    /// ([`encode_or_fall_back`]).
    fn encode_i420(&mut self, frame: &I420, keyframe: bool) -> Result<Vec<u8>, String>;

    /// [`Encode::encode_i420`] for a picture as the screen gives it.
    fn encode(&mut self, picture: &Picture, keyframe: bool) -> Result<Vec<u8>, String> {
        let (width, height) = self.size();
        if (picture.width, picture.height) != (width, height) {
            return Err(format!(
                "picture is {}x{}, the encoder takes {width}x{height}",
                picture.width, picture.height
            ));
        }
        let data = bgra_to_i420(&picture.bgra, width, height)?;
        let frame = I420 {
            width,
            height,
            data,
        };
        self.encode_i420(&frame, keyframe)
    }

    /// Whether the graphics card encodes, not the processor.
    fn hardware(&self) -> bool;

    /// What encodes, in a word or two, for a log or a statistic.
    fn name(&self) -> &'static str;
}

impl Encode for Encoder {
    fn size(&self) -> (u32, u32) {
        Encoder::size(self)
    }

    fn bitrate(&self) -> u32 {
        Encoder::bitrate(self)
    }

    fn fps(&self) -> f32 {
        Encoder::fps(self)
    }

    fn set_bitrate(&mut self, bitrate_bps: u32) -> Result<(), String> {
        Encoder::set_bitrate(self, bitrate_bps)
    }

    fn set_fps(&mut self, fps: f32) -> Result<(), String> {
        Encoder::set_fps(self, fps)
    }

    fn encode_i420(&mut self, frame: &I420, keyframe: bool) -> Result<Vec<u8>, String> {
        Encoder::encode_i420(self, frame, keyframe)
    }

    fn encode(&mut self, picture: &Picture, keyframe: bool) -> Result<Vec<u8>, String> {
        Encoder::encode(self, picture, keyframe)
    }

    fn hardware(&self) -> bool {
        false
    }

    fn name(&self) -> &'static str {
        "OpenH264"
    }
}

/// An encoder on the graphics card, for pictures of exactly this size
/// (see [`Encoder::new`] for what the numbers are held to). `Err` says
/// why there is none: no card, no driver, no libva (Linux), no hardware
/// MFT (Windows), a size or a profile the card does not do.
///
/// Making one proves little: that the card encodes shows with the first
/// picture.
pub fn hardware_encoder(
    width: u32,
    height: u32,
    fps: f32,
    bitrate_bps: u32,
) -> Result<Box<dyn Encode + Send>, String> {
    #[cfg(target_os = "linux")]
    {
        let encoder = crate::vaapi::Vaapi::new(width, height, fps, bitrate_bps)?;
        Ok(Box::new(encoder))
    }
    #[cfg(windows)]
    {
        crate::mf::encoder(width, height, fps, bitrate_bps)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = (width, height, fps, bitrate_bps);
        Err("no encoder for the graphics card on this system yet".into())
    }
}

/// An encoder for pictures of exactly this size: on the graphics card if
/// that is asked for and there is one, in software otherwise. Why the
/// card does not encode is said in the log, once while the program runs
/// (and after that where only someone looking for it reads). `content` is
/// for the software one; a card is not told.
pub fn encoder(
    width: u32,
    height: u32,
    fps: f32,
    bitrate_bps: u32,
    prefer_hardware: bool,
    content: Content,
) -> Result<Box<dyn Encode + Send>, String> {
    if prefer_hardware {
        match hardware_encoder(width, height, fps, bitrate_bps) {
            Ok(encoder) => return Ok(encoder),
            Err(why) => say_once(&format!(
                "the graphics card does not encode, the processor does: {why}"
            )),
        }
    }
    Ok(Box::new(Encoder::with(
        width,
        height,
        fps,
        bitrate_bps,
        content,
    )?))
}

/// Encodes with `encoder`. One on the graphics card that fails is
/// replaced by one in software for `content`, of the same size and rates,
/// which goes on with this picture as a keyframe: a driver that stops is
/// not the end of a share. `Err` only when the software encoder fails, or cannot be made.
///
/// Whoever calls sees by [`Encode::hardware`] that this happened, and
/// does not ask for the card again.
pub fn encode_or_fall_back(
    encoder: &mut Box<dyn Encode + Send>,
    frame: &I420,
    keyframe: bool,
    content: Content,
) -> Result<Vec<u8>, String> {
    let why = match encoder.encode_i420(frame, keyframe) {
        Err(why) if encoder.hardware() => why,
        result => return result,
    };
    log::warn!(
        "{} stopped encoding, the processor goes on: {why}",
        encoder.name()
    );
    let (width, height) = encoder.size();
    let software = Encoder::with(width, height, encoder.fps(), encoder.bitrate(), content)?;
    *encoder = Box::new(software);
    encoder.encode_i420(frame, true)
}

/// Into the log as a warning the first time, since the card was asked
/// for; after that only where someone looks for it.
fn say_once(what: &str) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if SAID.swap(true, Ordering::Relaxed) {
        log::debug!("{what}");
    } else {
        log::warn!("{what}");
    }
}
