//! The encoder a share uses: the graphics card's where there is one that
//! takes the pictures and has proved itself, OpenH264 on the processor
//! otherwise, and from the moment the card's fails, lies or says nothing.
//!
//! A card's encoder is not trusted (`card.rs` says what stands between it
//! and the person watching): what it hands back is checked, frame by
//! frame, before any of it goes out, and what fails is not sent. The
//! picture it failed at begins a new stream from the processor, with a
//! whole picture, and the card is not asked again while the program
//! runs. Whoever watches sees a short pause at worst.
//!
//! Which of the two encodes, and why a card does not, is logged: "the
//! screen is encoded on the graphics card" or "on the processor: (why)"
//! when an encoder is made, and "the graphics card's encoder is left for
//! the processor: (why)" at the moment a card is left.

use std::sync::Arc;

use crate::card::{self, Guarded, Limits, Maker, Trust};
use crate::{Content, Encoder, Picture};

/// Encodes pictures of one size, as [`Encoder`] does, on the graphics card
/// if it can.
pub struct ScreenEncoder {
    /// OpenH264: there from the start where no card encodes, and made
    /// when the card's encoder is left.
    software: Option<Encoder>,
    /// The graphics card's encoder, until it is left.
    card: Option<Guarded>,
    trust: Arc<Trust>,
    width: u32,
    height: u32,
    fps: f32,
    bitrate: u32,
    content: Content,
}

/// The graphics card's encoders of this system, if it has a way to ask
/// for them and may be asked: Media Foundation's on Windows, unless
/// `SCHATTER_ENCODER=software` says otherwise.
fn cards() -> Option<Maker> {
    #[cfg(windows)]
    if std::env::var_os("SCHATTER_ENCODER").is_none_or(|v| v != "software") {
        return Some(Arc::new(|width, height, fps, bitrate| {
            crate::MfEncoder::new(width, height, fps, bitrate)
                .map(|encoder| Box::new(encoder) as Box<dyn card::Card>)
        }));
    }
    None
}

impl ScreenEncoder {
    /// As [`Encoder::with`], which says what sizes and rates are taken.
    pub fn with(
        width: u32,
        height: u32,
        fps: f32,
        bitrate_bps: u32,
        content: Content,
    ) -> Result<Self, String> {
        Self::with_cards(
            (width, height),
            fps,
            bitrate_bps,
            content,
            cards(),
            Trust::global(),
            Limits::USUAL,
        )
    }

    /// [`ScreenEncoder::with`], with the cards, what is known of them and
    /// how long they are waited for named: for the tests, which have no
    /// graphics card and hand in a stand-in.
    pub(crate) fn with_cards(
        (width, height): (u32, u32),
        fps: f32,
        bitrate_bps: u32,
        content: Content,
        cards: Option<Maker>,
        trust: Arc<Trust>,
        limits: Limits,
    ) -> Result<Self, String> {
        // A card encodes nothing the processor could not go on with.
        crate::encoder::takes(width, height, fps)?;
        let mut encoder = Self {
            software: None,
            card: None,
            trust,
            width,
            height,
            fps,
            bitrate: bitrate_bps,
            content,
        };
        if let Some(cards) = cards {
            let begun = card::begin(
                &cards,
                &encoder.trust,
                (width, height),
                fps,
                bitrate_bps,
                limits,
            );
            match begun {
                Ok(card) => {
                    log::info!("the screen is encoded on the graphics card ({width}x{height})");
                    encoder.card = Some(card);
                    return Ok(encoder);
                }
                Err(why) => log::info!("the screen is encoded on the processor: {why}"),
            }
        }
        encoder.software = Some(Encoder::with(width, height, fps, bitrate_bps, content)?);
        Ok(encoder)
    }

    /// The size of the pictures this encoder takes.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Whether the graphics card encodes (now: it may stop).
    pub fn hardware(&self) -> bool {
        self.card.is_some()
    }

    /// Whether a whole picture was asked for and the frame handed back
    /// was not one: it comes with one of the next pictures, so the next
    /// look at the screen is to be encoded whether it changed or not.
    /// Only a graphics card's encoder ever owes one.
    pub fn owes_whole(&self) -> bool {
        self.card.as_ref().is_some_and(Guarded::owes)
    }

    /// As [`Encoder::set_bitrate`].
    pub fn set_bitrate(&mut self, bitrate_bps: u32) {
        self.bitrate = bitrate_bps;
        if let Some(card) = &mut self.card {
            card.set_bitrate(bitrate_bps);
        }
        if let Some(software) = &mut self.software {
            software.set_bitrate(bitrate_bps);
        }
    }

    /// As [`Encoder::encode`]. A graphics card's encoder that fails, hands
    /// back what is not this client's stream, or nothing for too long, is
    /// let go and not asked again; the picture it failed at begins a new
    /// stream from the processor, with a keyframe: whoever watches sees a
    /// picture, not an end.
    pub fn encode(&mut self, picture: &Picture, keyframe: bool) -> Result<Vec<u8>, String> {
        let mut keyframe = keyframe;
        if let Some(card) = &mut self.card {
            if (picture.width, picture.height) != (self.width, self.height) {
                // The caller's mistake, not the card's.
                return Err(format!(
                    "picture is {}x{}, the encoder takes {}x{}",
                    picture.width, picture.height, self.width, self.height
                ));
            }
            match card.encode(picture, keyframe) {
                Ok(frame) => return Ok(frame),
                Err(why) => {
                    log::warn!("the graphics card's encoder is left for the processor: {why}");
                    self.trust.leave(&why);
                    // Nobody waits for it to go: `card.rs`.
                    self.card = None;
                    keyframe = true;
                }
            }
        }
        if self.software.is_none() {
            self.software = Some(Encoder::with(
                self.width,
                self.height,
                self.fps,
                self.bitrate,
                self.content,
            )?);
        }
        match &mut self.software {
            Some(software) => software.encode(picture, keyframe),
            None => Err("no encoder".into()),
        }
    }
}
