//! The encoder a share uses: the graphics card's where there is one that
//! takes the pictures, OpenH264 on the processor otherwise, and from the
//! moment the card's fails.

use crate::{Content, Encoder, Picture};

/// Encodes pictures of one size, as [`Encoder`] does, on the graphics card
/// if it can.
pub struct ScreenEncoder {
    /// OpenH264: there from the start where no card encodes, and made
    /// when the card's encoder fails.
    software: Option<Encoder>,
    #[cfg(windows)]
    hardware: Option<crate::MfEncoder>,
    width: u32,
    height: u32,
    fps: f32,
    bitrate: u32,
    content: Content,
}

/// Whether the graphics card may be asked: not where
/// `SCHATTER_ENCODER=software` says so.
#[cfg(windows)]
fn card_allowed() -> bool {
    std::env::var_os("SCHATTER_ENCODER").is_none_or(|v| v != "software")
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
        let mut encoder = Self {
            software: None,
            #[cfg(windows)]
            hardware: None,
            width,
            height,
            fps,
            bitrate: bitrate_bps,
            content,
        };
        #[cfg(windows)]
        if card_allowed() {
            match crate::MfEncoder::new(width, height, fps, bitrate_bps) {
                Ok(hardware) => {
                    encoder.hardware = Some(hardware);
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
        #[cfg(windows)]
        return self.hardware.is_some();
        #[cfg(not(windows))]
        false
    }

    /// As [`Encoder::set_bitrate`].
    pub fn set_bitrate(&mut self, bitrate_bps: u32) {
        self.bitrate = bitrate_bps;
        #[cfg(windows)]
        if let Some(hardware) = &mut self.hardware {
            hardware.set_bitrate(bitrate_bps);
        }
        if let Some(software) = &mut self.software {
            software.set_bitrate(bitrate_bps);
        }
    }

    /// As [`Encoder::encode`]. A graphics card's encoder that fails is
    /// let go, and the picture it failed at begins a new stream from the
    /// processor, with a keyframe: whoever watches sees a picture, not an
    /// end.
    pub fn encode(&mut self, picture: &Picture, keyframe: bool) -> Result<Vec<u8>, String> {
        #[allow(unused_mut)]
        let mut keyframe = keyframe;
        #[cfg(windows)]
        if let Some(hardware) = &mut self.hardware {
            match hardware.encode(picture, keyframe) {
                Ok(frame) => return Ok(frame),
                Err(why) => {
                    log::warn!("the graphics card's encoder is left: {why}");
                    self.hardware = None;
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
