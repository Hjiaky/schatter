//! What a Schatter bot that plays into a voice channel stands on, shared by
//! the music bot (`bots/music`) and the film bot (`bots/film`):
//!
//! - [`seat`]: joining a voice channel, deafened, sharing if it shows a
//!   picture, and joining again by itself when the call goes.
//! - [`clock`]: media time on a clock that does not drift; a pause is a
//!   pause in the stamps, so a browser does not stretch the sound after it.
//! - [`ahead`]: decoding ahead on a thread, into a queue with an end, with
//!   a bound on how many such threads run.
//! - [`files`]: which files a message names, and fetching one from the
//!   server, held to the size, type and hash its author signed.
//! - [`limits`]: staying under the server's caps by itself.
//! - [`opus`]: the encoder both bots send with.
//!
//! How it was measured that this works through a real server is
//! `docs/design/bots-media-spike.md`.

pub mod ahead;
pub mod clock;
pub mod files;
pub mod limits;
pub mod seat;
#[cfg(feature = "testing")]
pub mod testing;
pub mod text;

/// Opus as both bots send it.
pub mod opus {
    pub use ::opus::{Channels, Decoder, Encoder};

    /// Samples in a frame of 20 ms at 48 kHz.
    pub const FRAME: usize = 960;

    /// Stereo, full band, 20 ms frames, in-band error correction: music.
    pub fn music_encoder(kbit: u32) -> Result<Encoder, ::opus::Error> {
        let kbit = kbit.clamp(32, crate::limits::MOST_AUDIO_KBIT);
        let mut e = Encoder::new(
            crate::clock::RATE,
            ::opus::Channels::Stereo,
            ::opus::Application::Audio,
        )?;
        e.set_bitrate(::opus::Bitrate::Bits(
            i32::try_from(kbit * 1000).unwrap_or(128_000),
        ))?;
        e.set_inband_fec(true)?;
        e.set_packet_loss_perc(5)?;
        Ok(e)
    }
}
