//! What `native/src/sounds.rs` asks of the native client's film player: the
//! bound on Vorbis' codebooks (`film/heads.rs`, the same file), and a size it
//! only names. The player's containers and decoders are not here.

pub const SOUND_BYTES: usize = 64 << 20;

#[path = "../../../../native/src/film/heads.rs"]
mod heads;

/// The words of `film/index.rs` that `heads.rs` answers in.
mod index {
    #[derive(Debug)]
    pub enum Refused {
        Format(#[allow(dead_code)] String),
        Damaged(#[allow(dead_code)] String),
    }

    impl Refused {
        pub fn damaged(why: impl Into<String>) -> Self {
            Refused::Damaged(why.into())
        }
    }

    pub type Read<T> = Result<T, Refused>;
}

pub mod ogg {
    use super::index::{Read, Refused};

    /// Whether a Vorbis decoder may be made of these headers: `vorbis`
    /// of `film/ogg.rs`, with the same bounds.
    pub fn vorbis(ident: &[u8], setup: &[u8]) -> Read<()> {
        let damaged = || Refused::damaged("not Vorbis");
        if ident.len() < 30 || !ident.starts_with(b"\x01vorbis") || ident[7..11] != [0; 4] {
            return Err(damaged());
        }
        let channels = ident[11];
        let rate = u32::from_le_bytes([ident[12], ident[13], ident[14], ident[15]]);
        let (short, long) = (ident[28] & 0x0f, ident[28] >> 4);
        if !(6..=13).contains(&short)
            || !(6..=13).contains(&long)
            || short > long
            || !(1..=8).contains(&channels)
            || !(8_000..=192_000).contains(&rate)
            || !setup.starts_with(b"\x05vorbis")
            || setup.len() > 256 << 10
        {
            return Err(damaged());
        }
        super::heads::vorbis_setup(setup, channels)
    }
}
