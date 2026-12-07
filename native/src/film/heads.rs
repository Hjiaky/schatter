//! What a decoder would allocate by when it is made, read from a sound's
//! headers and bounded before it sees them (an allocation that fails ends
//! the process where no panic is caught): FLAC's stream information and
//! Vorbis' codebooks. Apart from [`super::audio`], which has the decoders,
//! so that the readers of containers are whole without them.

use super::index::{Read, Refused};

/// The most entries of all of a Vorbis stream's codebooks together, and
/// the most values of their lookup tables: far more than an encoder
/// writes (libvorbis' largest books have some thousands).
const MAX_VORBIS_ENTRIES: u64 = 1 << 20;
const MAX_VORBIS_VALUES: u64 = 1 << 22;

/// The rate and channels of FLAC's STREAMINFO, held to what is played: a
/// block of at most 65 535 frames, one to eight channels, 4 to 32 bits.
pub fn flac_info(info: &[u8]) -> Read<(u32, u8)> {
    let bad = || Refused::damaged("FLAC's stream information does not read");
    let info: &[u8; 34] = info.try_into().map_err(|_| bad())?;
    let min_block = u16::from_be_bytes([info[0], info[1]]);
    let max_block = u16::from_be_bytes([info[2], info[3]]);
    let rate = (u32::from(info[10]) << 12) | (u32::from(info[11]) << 4) | u32::from(info[12] >> 4);
    let channels = ((info[12] >> 1) & 7) + 1;
    let bits = (((info[12] & 1) << 4) | (info[13] >> 4)) + 1;
    if min_block < 16 || max_block < min_block || bits < 4 {
        return Err(bad());
    }
    if !(8_000..=192_000).contains(&rate) {
        return Err(Refused::Format(format!("FLAC at {rate} Hz")));
    }
    Ok((rate, channels))
}

/// Reads LSB first, as Vorbis packs its bits.
struct Lsb<'a> {
    data: &'a [u8],
    at: u64,
}

impl Lsb<'_> {
    fn take(&mut self, n: u32) -> Read<u64> {
        let mut v = 0u64;
        for i in 0..n {
            let byte = self
                .data
                .get((self.at / 8) as usize)
                .ok_or_else(|| Refused::damaged("Vorbis' setup ends early"))?;
            v |= u64::from((byte >> (self.at % 8)) & 1) << i;
            self.at += 1;
        }
        Ok(v)
    }

    fn skip(&mut self, bits: u64) -> Read<()> {
        self.at = self.at.saturating_add(bits);
        if self.at > self.data.len() as u64 * 8 {
            return Err(Refused::damaged("Vorbis' setup ends early"));
        }
        Ok(())
    }
}

/// The largest `v` with `v^dims <= entries`, as Vorbis counts the values
/// of a lookup table of type 1.
fn lookup1(entries: u64, dims: u64) -> u64 {
    let fits = |v: u64| {
        u32::try_from(dims)
            .ok()
            .and_then(|d| v.checked_pow(d))
            .is_some_and(|p| p <= entries)
    };
    let mut v = (entries as f64).powf(1.0 / dims as f64).floor() as u64;
    while v > 0 && !fits(v) {
        v -= 1;
    }
    while fits(v + 1) {
        v += 1;
    }
    v
}

/// Checks the codebooks of a Vorbis setup header before the decoder makes
/// them: it allocates a table of entries times dimensions for each, and a
/// list of its entries, by what the header says, before it reads them, so
/// a header of a few bytes could ask for terabytes. The rest of the setup
/// (floors, residues, mappings) the decoder bounds by the block size.
pub fn vorbis_setup(setup: &[u8], _channels: u8) -> Read<()> {
    let bad = |why: &str| Refused::damaged(format!("Vorbis' setup: {why}"));
    let mut b = Lsb {
        data: setup,
        at: 7 * 8,
    };
    let books = b.take(8)? + 1;
    let (mut entries_all, mut values_all) = (0u64, 0u64);
    for _ in 0..books {
        if b.take(24)? != 0x56_4342 {
            return Err(bad("a codebook lacks its mark"));
        }
        let dims = b.take(16)?;
        let entries = b.take(24)?;
        entries_all += entries;
        if entries_all > MAX_VORBIS_ENTRIES {
            return Err(bad("too many entries"));
        }
        if b.take(1)? == 0 {
            let sparse = b.take(1)? == 1;
            for _ in 0..entries {
                if !sparse || b.take(1)? == 1 {
                    b.take(5)?;
                }
            }
        } else {
            b.take(5)?;
            let mut done = 0u64;
            while done < entries {
                let bits = 64 - (entries - done).leading_zeros();
                done += b.take(bits)?;
            }
            if done > entries {
                return Err(bad("lengths beyond the entries"));
            }
        }
        match b.take(4)? {
            0 => {}
            kind @ (1 | 2) => {
                if dims == 0 {
                    return Err(bad("a lookup table without dimensions"));
                }
                b.take(32)?;
                b.take(32)?;
                let value_bits = b.take(4)? + 1;
                b.take(1)?;
                values_all = values_all.saturating_add(entries.saturating_mul(dims));
                if values_all > MAX_VORBIS_VALUES {
                    return Err(bad("lookup tables too large"));
                }
                let values = if kind == 1 {
                    lookup1(entries, dims)
                } else {
                    entries * dims
                };
                b.skip(values.saturating_mul(value_bits))?;
            }
            _ => return Err(bad("a lookup of an unknown type")),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A setup header of one codebook, as `bits` (value, count) pack it.
    fn setup(fields: &[(u64, u32)]) -> Vec<u8> {
        let mut out = b"\x05vorbis".to_vec();
        let (mut byte, mut used) = (0u8, 0u32);
        for &(v, n) in fields {
            for i in 0..n {
                byte |= (((v >> i) & 1) as u8) << used;
                used += 1;
                if used == 8 {
                    out.push(byte);
                    (byte, used) = (0, 0);
                }
            }
        }
        out.push(byte);
        out.extend_from_slice(&[0; 16]);
        out
    }

    #[test]
    fn a_vorbis_setup_that_asks_for_terabytes_is_refused_before_the_decoder_sees_it() {
        // One book of 2^24 - 1 entries of 65 535 dimensions, its lengths
        // in a few bits ("ordered"), a lookup table of type 1: the decoder
        // would make 2^40 values of it at once.
        let huge = setup(&[
            (0, 8),
            (0x56_4342, 24),
            (65_535, 16),
            ((1 << 24) - 1, 24),
            (1, 1),
            (0, 5),
            ((1 << 24) - 1, 24),
            (1, 4),
        ]);
        assert!(vorbis_setup(&huge, 2).is_err());
        // A small book is taken: 16 entries of 2 dimensions, type 1.
        let mut fields = vec![(0, 8), (0x56_4342, 24), (2, 16), (16, 24), (0, 1), (0, 1)];
        fields.extend(std::iter::repeat_n((3, 5), 16));
        fields.extend([(1, 4), (0, 32), (0, 32), (3, 4), (0, 1)]);
        fields.extend(std::iter::repeat_n((1, 4), 4));
        assert!(vorbis_setup(&setup(&fields), 2).is_ok());
        assert_eq!(lookup1(16, 2), 4);
        assert_eq!(lookup1(17, 2), 4);
        assert_eq!(lookup1(15, 2), 3);
        assert_eq!(lookup1((1 << 24) - 1, 65_535), 1);
        // Cut anywhere, it is refused, never a panic.
        let small = setup(&fields);
        for cut in 0..small.len() {
            let _ = vorbis_setup(&small[..cut], 2);
        }
    }
}
