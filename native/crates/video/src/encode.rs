//! One way to every encoder: the software one ([`Encoder`], OpenH264) and
//! those of a graphics card (VA-API under Linux, Media Foundation under
//! Windows; [`hardware_encoder`] is where a system's plugs in).

use std::sync::Arc;

use crate::card::{self, Cards, Guarded, Limits, Refused, Trust};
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

    /// Whether a keyframe was asked for and the frame handed back was not
    /// one: it comes with one of the next pictures, so the next look at
    /// the screen is to be encoded whether it changed or not. Only a
    /// graphics card's encoder ever owes one.
    fn owes_whole(&self) -> bool {
        false
    }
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
/// MFT (Windows), a size or a profile the card does not do, or a card that
/// was left, now or before.
///
/// What it hands back is not trusted, and neither is that it comes back at
/// all: it runs on a thread of its own, has proved itself at this size with
/// made-up pictures, and every frame of it is held to the stream and
/// decoded before it is handed on (`card.rs`). The first `Err` is its end,
/// and the card is not asked again until the program is started anew.
pub fn hardware_encoder(
    width: u32,
    height: u32,
    fps: f32,
    bitrate_bps: u32,
) -> Result<Box<dyn Encode + Send>, String> {
    crate::codec::checked_size(width, height, fps)?;
    let encoder = hardware(
        Cards::system().as_ref(),
        &Trust::global(),
        (width, height),
        fps,
        bitrate_bps,
        Limits::USUAL,
    )?;
    Ok(Box::new(encoder))
}

fn hardware(
    cards: Option<&Cards>,
    trust: &Arc<Trust>,
    size: (u32, u32),
    fps: f32,
    bitrate_bps: u32,
    limits: Limits,
) -> Result<Guarded, String> {
    let cards = cards.ok_or("no encoder for the graphics card on this system yet")?;
    card::begin(cards, trust, size, fps, bitrate_bps, limits)
}

/// [`hardware_encoder`] without its trial, and without a word to the rest
/// of the program of how it went: for the tests that count what a driver is
/// asked, and for a look at a card as it is (`examples/probe.rs`). What it
/// hands back is checked and decoded all the same.
#[doc(hidden)]
pub fn untried_hardware_encoder(
    width: u32,
    height: u32,
    fps: f32,
    bitrate_bps: u32,
) -> Result<Box<dyn Encode + Send>, String> {
    let cards = Cards::system().ok_or("no encoder for the graphics card on this system yet")?;
    let trust = Arc::new(Trust::new());
    let size = (width, height);
    match Guarded::start(&cards, &trust, size, fps, bitrate_bps, Limits::USUAL) {
        Ok(encoder) => Ok(Box::new(encoder)),
        Err(Refused::None(why) | Refused::Left(why)) => Err(why),
    }
}

/// Why the graphics card's encoder was left, if it was: from then on, until
/// the program is started anew, [`encoder`] gives the processor's whatever
/// it is asked for.
pub fn hardware_left() -> Option<String> {
    Trust::global().left()
}

/// An encoder for pictures of exactly this size: on the graphics card if
/// that is asked for, there is one and it does what it should, in software
/// otherwise. Which it is, and why the card does not encode, is said in the
/// log. `content` is for the software one; a card is not told.
pub fn encoder(
    width: u32,
    height: u32,
    fps: f32,
    bitrate_bps: u32,
    prefer_hardware: bool,
    content: Content,
) -> Result<Box<dyn Encode + Send>, String> {
    let cards = if prefer_hardware {
        Cards::system()
    } else {
        None
    };
    encoder_on(
        cards.as_ref(),
        &Trust::global(),
        (width, height),
        fps,
        bitrate_bps,
        content,
        Limits::USUAL,
    )
}

/// [`encoder`], with the cards, what is known of them and how long they are
/// waited for named: for the tests, which have no graphics card and hand in
/// a stand-in.
pub(crate) fn encoder_on(
    cards: Option<&Cards>,
    trust: &Arc<Trust>,
    size: (u32, u32),
    fps: f32,
    bitrate_bps: u32,
    content: Content,
    limits: Limits,
) -> Result<Box<dyn Encode + Send>, String> {
    let (width, height) = size;
    // A card encodes nothing the processor could not go on with.
    crate::codec::checked_size(width, height, fps)?;
    if cards.is_some() {
        match hardware(cards, trust, size, fps, bitrate_bps, limits) {
            Ok(encoder) => {
                log::info!("the screen is encoded on the graphics card ({width}x{height})");
                return Ok(Box::new(encoder));
            }
            Err(why) => log::info!("the screen is encoded on the processor: {why}"),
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

/// Encodes with `encoder`. One on the graphics card that fails, hands back
/// what is not this client's stream, or nothing for too long, is replaced
/// by one in software for `content`, of the same size and rates, which goes
/// on with this picture as a keyframe: a driver that stops is not the end
/// of a share, and whoever watches sees a picture. `Err` only when the
/// software encoder fails, or cannot be made.
///
/// Whoever calls sees by [`Encode::hardware`] that this happened. The card
/// is not used again while the program runs ([`hardware_left`]).
pub fn encode_or_fall_back(
    encoder: &mut Box<dyn Encode + Send>,
    frame: &I420,
    keyframe: bool,
    content: Content,
) -> Result<Vec<u8>, String> {
    if (frame.width, frame.height) != encoder.size() {
        // The caller's mistake, not the card's.
        return encoder.encode_i420(frame, keyframe);
    }
    let why = match encoder.encode_i420(frame, keyframe) {
        Err(why) if encoder.hardware() => why,
        result => return result,
    };
    log::warn!(
        "the graphics card's encoder ({}) is left for the processor: {why}",
        encoder.name()
    );
    let (width, height) = encoder.size();
    let software = Encoder::with(width, height, encoder.fps(), encoder.bitrate(), content)?;
    *encoder = Box::new(software);
    encoder.encode_i420(frame, true)
}
