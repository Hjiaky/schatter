//! Just enough about uploaded files to accept them: which of the allowed
//! formats a picture or a sound is, and how large a picture claims to be.
//!
//! Nothing is decoded here. Every member's browser decodes an avatar, so a
//! small file that unpacks into a huge picture must not get in.

/// Media type of a sound file a browser can play; `None` for anything else.
pub fn audio(data: &[u8]) -> Option<&'static str> {
    match data {
        [b'O', b'g', b'g', b'S', ..] => Some("audio/ogg"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'A',
            b'V',
            b'E',
            ..,
        ] => Some("audio/wav"),
        [b'f', b'L', b'a', b'C', ..] => Some("audio/flac"),
        [0x1a, 0x45, 0xdf, 0xa3, ..] => Some("audio/webm"),
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => Some("audio/mp4"),
        // MP3: an ID3 tag, or a frame straight away (eleven set bits).
        [b'I', b'D', b'3', ..] => Some("audio/mpeg"),
        [0xff, second, ..] if second & 0xe0 == 0xe0 => Some("audio/mpeg"),
        _ => None,
    }
}

/// Media type, width and height of a PNG, JPEG or GIF; `None` for anything else.
pub fn probe(data: &[u8]) -> Option<(&'static str, u32, u32)> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        // The IHDR chunk comes first: length, "IHDR", width, height.
        if data.get(12..16)? != b"IHDR" {
            return None;
        }
        return Some(("image/png", be32(data, 16)?, be32(data, 20)?));
    }
    if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        let w = u16::from_le_bytes(data.get(6..8)?.try_into().ok()?);
        let h = u16::from_le_bytes(data.get(8..10)?.try_into().ok()?);
        return Some(("image/gif", w.into(), h.into()));
    }
    if data.starts_with(&[0xff, 0xd8, 0xff]) {
        return jpeg_size(data).map(|(w, h)| ("image/jpeg", w, h));
    }
    None
}

/// Media type of an upload from its first bytes, and whether a browser may
/// show it from our address. Anything not on the list is an opaque download.
pub fn kind(head: &[u8]) -> (&'static str, bool) {
    if let Some((mime, _, _)) = probe(head) {
        return (mime, true);
    }
    let mime = match head {
        // The size comes later than the head reaches in most JPEGs, and
        // nothing here needs it.
        [0xff, 0xd8, 0xff, ..] => "image/jpeg",
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => "image/webp",
        [
            _,
            _,
            _,
            _,
            b'f',
            b't',
            b'y',
            b'p',
            b'a',
            b'v',
            b'i',
            b'f' | b's',
            ..,
        ] => "image/avif",
        // EBML: WebM, which a video element plays with or without pictures.
        [0x1a, 0x45, 0xdf, 0xa3, ..] => "video/webm",
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => match audio(head) {
            // An iTunes sound file ("M4A ") is sound, any other brand video.
            Some(sound) if head.get(8..11) == Some(b"M4A") => sound,
            _ => "video/mp4",
        },
        _ => match audio(head) {
            Some(sound) => sound,
            None => return ("application/octet-stream", false),
        },
    };
    (mime, true)
}

/// Whether a stored media type may be shown from our address (see `kind`).
pub fn inline(mime: &str) -> bool {
    mime != "application/octet-stream"
}

fn be32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// Walks the segments up to the first frame header, which carries the size.
fn jpeg_size(data: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        if *data.get(at)? != 0xff {
            return None;
        }
        let marker = *data.get(at + 1)?;
        match marker {
            // Padding, and markers that stand alone.
            0xff => at += 1,
            0x01 | 0xd0..=0xd8 => at += 2,
            // Start of frame (all kinds; C4, C8 and CC are other things).
            0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => {
                let h = u16::from_be_bytes(data.get(at + 5..at + 7)?.try_into().ok()?);
                let w = u16::from_be_bytes(data.get(at + 7..at + 9)?.try_into().ok()?);
                return Some((w.into(), h.into()));
            }
            // The picture data starts, or the file ends, without a frame header.
            0xda | 0xd9 => return None,
            _ => {
                let len = u16::from_be_bytes(data.get(at + 2..at + 4)?.try_into().ok()?);
                at += 2 + usize::from(len.max(2));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{audio, kind, probe};

    #[test]
    fn sounds_are_known_by_their_first_bytes() {
        assert_eq!(audio(b"OggS\0rest"), Some("audio/ogg"));
        assert_eq!(audio(b"RIFF\x10\0\0\0WAVEfmt "), Some("audio/wav"));
        assert_eq!(audio(b"ID3\x04rest"), Some("audio/mpeg"));
        assert_eq!(audio(&[0xff, 0xfb, 0x90, 0]), Some("audio/mpeg"));
        assert_eq!(audio(b"\0\0\0\x20ftypM4A "), Some("audio/mp4"));
        assert_eq!(audio(b"<script>"), None);
        assert_eq!(audio(b"RIFF\x10\0\0\0AVI "), None);
        assert_eq!(audio(b""), None);
    }

    #[test]
    fn png_gif_and_jpeg_are_told_apart_and_measured() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend([0, 0, 1, 0, 0, 0, 0, 0x80]);
        assert_eq!(probe(&png), Some(("image/png", 256, 128)));

        assert_eq!(
            probe(b"GIF89a\x40\x00\x20\x00rest"),
            Some(("image/gif", 64, 32))
        );

        // SOI, an APP0 segment to skip, then SOF2 (progressive) 300 wide, 200 high.
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2];
        jpeg.extend([0xff, 0xc2, 0, 17, 8, 0, 200, 1, 44]);
        assert_eq!(probe(&jpeg), Some(("image/jpeg", 300, 200)));
    }

    #[test]
    fn everything_else_is_refused() {
        assert_eq!(probe(b""), None);
        assert_eq!(probe(b"<svg xmlns='http://www.w3.org/2000/svg'/>"), None);
        assert_eq!(probe(b"\x89PNG\r\n\x1a\n"), None);
        assert_eq!(probe(b"GIF89a\x40"), None);
        // A JPEG that never says how large it is.
        assert_eq!(probe(&[0xff, 0xd8, 0xff, 0xda, 0, 2]), None);
        assert_eq!(probe(&[0xff, 0xd8, 0xff, 0xe0, 0xff, 0xff]), None);
    }

    #[test]
    fn kind_allows_only_the_listed_types_inline() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend([0, 0, 1, 0, 0, 0, 0, 0x80]);
        assert_eq!(kind(&png), ("image/png", true));
        assert_eq!(kind(b"RIFF\0\0\0\0WEBPVP8 "), ("image/webp", true));
        assert_eq!(kind(b"\0\0\0\x1cftypavif"), ("image/avif", true));
        assert_eq!(kind(b"\0\0\0\x20ftypisom"), ("video/mp4", true));
        assert_eq!(kind(b"\0\0\0\x20ftypM4A "), ("audio/mp4", true));
        assert_eq!(kind(&[0x1a, 0x45, 0xdf, 0xa3, 1]), ("video/webm", true));
        assert_eq!(kind(b"OggS\0rest"), ("audio/ogg", true));
        assert_eq!(kind(b"ID3\x04rest"), ("audio/mpeg", true));
        for head in [&b"<html>"[..], b"<svg xmlns=''/>", b"%PDF-1.7", b""] {
            assert_eq!(kind(head), ("application/octet-stream", false));
        }
    }

    #[test]
    fn a_jpeg_is_known_before_its_frame_header() {
        // What a canvas writes: SOI, APP0 (JFIF), two tables, then the frame
        // header, well past the 64 bytes the upload looks at.
        let mut jpeg = vec![0xff, 0xd8];
        jpeg.extend([0xff, 0xe0, 0, 16]);
        jpeg.extend(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
        for table in [0, 1] {
            jpeg.extend([0xff, 0xdb, 0, 67, table]);
            jpeg.extend([1; 64]);
        }
        let sof = jpeg.len();
        jpeg.extend([0xff, 0xc0, 0, 17, 8, 0, 30, 0, 40, 3]);
        assert!(sof > 64);
        assert_eq!(probe(&jpeg), Some(("image/jpeg", 40, 30)));
        assert_eq!(kind(&jpeg[..64]), ("image/jpeg", true));
    }
}
