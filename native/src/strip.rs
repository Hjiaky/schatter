//! Photos without where they were taken, for this client and the one for
//! Android. The web client does the same in `client/src/lib/files.ts`.

use std::io::{self, BufRead, Read, Write};

/// A copy of a photo in memory without where it was taken; `None` for what
/// is no JPEG or PNG, or does not read as one.
pub fn stripped_bytes(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut to = Vec::with_capacity(bytes.len());
    let done = match bytes {
        b if b.starts_with(b"\xff\xd8") => strip_jpeg(&mut &*bytes, &mut to),
        b if b.starts_with(PNG) => strip_png(&mut &*bytes, &mut to),
        _ => return None,
    };
    matches!(done, Ok(true)).then_some(to)
}

fn byte(from: &mut impl Read) -> io::Result<u8> {
    let mut b = [0];
    from.read_exact(&mut b)?;
    Ok(b[0])
}

/// A JPEG without APP1 (EXIF, XMP) and APP13 (Photoshop), but for the
/// orientation: without it a phone's photo lies on its side. It ends where
/// the picture does: behind it a phone may put a film of the moment or
/// pictures of its own (the APP2 segment `MPF` lists them), which say where
/// they were taken again. False for what does not read as a JPEG.
pub fn strip_jpeg(from: &mut impl BufRead, to: &mut impl Write) -> io::Result<bool> {
    let mut shown = false;
    match jpeg_parts(from, to, &mut shown) {
        // Damaged behind the picture's first data: what came before is the
        // picture without its place, and better than the file with it.
        Ok(false) if shown => Ok(true),
        Err(e) if shown && e.kind() == io::ErrorKind::UnexpectedEof => Ok(true),
        done => done,
    }
}

/// `shown` is set once the picture's data is reached.
fn jpeg_parts(from: &mut impl BufRead, to: &mut impl Write, shown: &mut bool) -> io::Result<bool> {
    if (byte(from)?, byte(from)?) != (0xff, 0xd8) {
        return Ok(false);
    }
    to.write_all(&[0xff, 0xd8])?;
    let mut turned = false;
    // The marker the picture's data ended with, where it is read already.
    let mut next: Option<u8> = None;
    loop {
        let marker = match next.take() {
            Some(marker) => marker,
            None => {
                if byte(from)? != 0xff {
                    return Ok(false);
                }
                let mut marker = byte(from)?;
                while marker == 0xff {
                    marker = byte(from)?;
                }
                marker
            }
        };
        if marker == 0xd9 {
            to.write_all(&[0xff, 0xd9])?;
            return Ok(true);
        }
        *shown |= marker == 0xda;
        let len = [byte(from)?, byte(from)?];
        let Some(rest) = usize::from(u16::from_be_bytes(len)).checked_sub(2) else {
            return Ok(false);
        };
        let mut body = vec![0; rest];
        from.read_exact(&mut body)?;
        let drop = matches!(marker, 0xe1 | 0xed) || (marker == 0xe2 && body.starts_with(b"MPF\0"));
        if !drop {
            to.write_all(&[0xff, marker])?;
            to.write_all(&len)?;
            to.write_all(&body)?;
        } else if marker == 0xe1
            && !turned
            && let Some(o) = orientation(&body)
        {
            turned = true;
            to.write_all(&orientation_segment(o))?;
        }
        if marker == 0xda {
            next = scan(from, to)?;
            if next.is_none() {
                // It breaks off in the picture, which is shown as far as it goes.
                return Ok(true);
            }
        }
    }
}

/// Copies the data of a picture up to the marker after it, which it returns;
/// `None` where the file ends in it.
fn scan(from: &mut impl BufRead, to: &mut impl Write) -> io::Result<Option<u8>> {
    // Whether the byte before was 0xff, which the next one gives its meaning.
    let mut marked = false;
    loop {
        let buf = from.fill_buf()?;
        let Some(first) = buf.first().copied() else {
            return Ok(None);
        };
        if marked {
            from.consume(1);
            match first {
                0xff => {}
                0 | 0xd0..=0xd7 => {
                    to.write_all(&[0xff, first])?;
                    marked = false;
                }
                marker => return Ok(Some(marker)),
            }
            continue;
        }
        let at = buf.iter().position(|b| *b == 0xff);
        let plain = at.unwrap_or(buf.len());
        to.write_all(&buf[..plain])?;
        marked = at.is_some();
        from.consume(plain + usize::from(marked));
    }
}

/// How an EXIF segment says the picture is turned, unless it is upright.
fn orientation(app1: &[u8]) -> Option<u8> {
    let tiff = app1.strip_prefix(b"Exif\0\0")?;
    let big = match tiff.get(..2)? {
        b"MM" => true,
        b"II" => false,
        _ => return None,
    };
    let short = |at: usize| -> Option<u16> {
        let b = tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if big {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        })
    };
    let b = tiff.get(4..8)?.try_into().ok()?;
    let ifd = usize::try_from(if big {
        u32::from_be_bytes(b)
    } else {
        u32::from_le_bytes(b)
    })
    .ok()?;
    (0..usize::from(short(ifd)?))
        .map_while(|i| {
            let entry = ifd.checked_add(2 + i * 12)?;
            Some((short(entry)?, entry))
        })
        .find(|(tag, _)| *tag == 0x0112)
        .and_then(|(_, entry)| short(entry + 8))
        .and_then(|o| u8::try_from(o).ok())
        .filter(|o| (2..=8).contains(o))
}

/// An EXIF segment that says how the picture is turned and nothing else.
fn orientation_segment(orientation: u8) -> Vec<u8> {
    let mut out = vec![0xff, 0xe1, 0, 34];
    out.extend_from_slice(b"Exif\0\0II\x2a\0\x08\0\0\0");
    // One entry: Orientation, a SHORT, one of it; and no directory after.
    out.extend_from_slice(&[1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, orientation, 0, 0, 0]);
    out.extend_from_slice(&[0, 0, 0, 0]);
    out
}

pub const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

/// A PNG without its text and EXIF chunks, and nothing behind its end. False
/// for what does not read as a PNG.
pub fn strip_png(from: &mut impl BufRead, to: &mut impl Write) -> io::Result<bool> {
    let mut sig = [0; 8];
    from.read_exact(&mut sig)?;
    to.write_all(&sig)?;
    loop {
        if from.fill_buf()?.is_empty() {
            return Ok(true);
        }
        let mut head = [0; 8];
        from.read_exact(&mut head)?;
        let kind = &head[4..];
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
        // With the checksum after it.
        let rest = u64::from(len) + 4;
        let mut chunk = from.by_ref().take(rest);
        let copied = if matches!(kind, b"tEXt" | b"iTXt" | b"zTXt" | b"eXIf") {
            io::copy(&mut chunk, &mut io::sink())?
        } else {
            to.write_all(&head)?;
            io::copy(&mut chunk, to)?
        };
        if copied != rest {
            return Ok(false);
        }
        if kind == b"IEND" {
            return Ok(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufReader;

    fn jpeg(bytes: &[u8]) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        // Two bytes at a time, so that every marker is once cut in two.
        let mut from = BufReader::with_capacity(2, bytes);
        let ok = strip_jpeg(&mut from, &mut out).ok()?;
        ok.then_some(out)
    }

    fn segment(marker: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![0xff, marker];
        out.extend_from_slice(&u16::try_from(body.len() + 2).unwrap().to_be_bytes());
        out.extend_from_slice(body);
        out
    }

    /// EXIF as a camera writes it: big-endian, turned by `o`, with a place.
    fn exif(o: u8) -> Vec<u8> {
        let mut body = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x02".to_vec();
        body.extend_from_slice(&[0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, o, 0, 0]);
        body.extend_from_slice(b"\x88\x25\0\x04\0\0\0\x01\0\0\0\x26\0\0\0\0GPS 53N 10E");
        segment(0xe1, &body)
    }

    #[test]
    fn a_jpeg_keeps_how_it_is_turned_and_loses_the_rest() {
        let app0 = segment(0xe0, b"JFIF\0");
        let icc = segment(0xe2, b"ICC_PROFILE\0");
        let picture = [
            &segment(0xda, b"\x01")[..],
            b"data\xff\x00\xff\xd0data",
            // A second scan, as a progressive one has, after a table.
            &segment(0xc4, b"table"),
            &segment(0xda, b"\x02"),
            b"more\xff\xd9",
        ]
        .concat();
        let photo = [
            b"\xff\xd8",
            &app0[..],
            &exif(6),
            &segment(0xe1, b"http://ns.adobe.com/xap/1.0/\0 GPS"),
            &icc,
            &segment(0xe2, b"MPF\0 where the film is"),
            &segment(0xed, b"Photoshop GPS"),
            &picture,
            b"ftyp a film of the moment, GPS",
        ]
        .concat();
        let plain = jpeg(&photo).unwrap();
        let wanted = [
            b"\xff\xd8",
            &app0[..],
            &orientation_segment(6),
            &icc,
            &picture,
        ]
        .concat();
        assert_eq!(plain, wanted);
        // What was written says the same as what was read, and is not changed again.
        assert_eq!(orientation(&orientation_segment(6)[4..]), Some(6));
        assert_eq!(jpeg(&plain).unwrap(), plain);
        // Damaged behind the first of its data, it still loses the rest.
        for behind in [
            &b"\xff\xc4\xff\xffGPS"[..],
            b"\xff\xc4\0\x02GPS",
            b"\xff\xda\xff\xffGPS",
        ] {
            let first = [&segment(0xda, b"\x01")[..], b"data"].concat();
            let photo = [b"\xff\xd8", &exif(6)[..], &first, behind].concat();
            let plain = jpeg(&photo).unwrap();
            assert!(!plain.windows(3).any(|w| w == b"GPS"), "{plain:?}");
        }
        // Upright needs no word.
        let upright = [b"\xff\xd8", &exif(1)[..], &picture].concat();
        assert_eq!(
            jpeg(&upright).unwrap(),
            [b"\xff\xd8", &picture[..]].concat()
        );
    }

    #[test]
    fn what_is_no_jpeg_is_left_alone_and_breaks_nothing() {
        for bad in [
            &b"\xff\xd8"[..],
            b"\xff\xd8\xff\xe1\0\x01",
            b"\xff\xd8\xff\xe1\xff\xffshort",
            b"\xff\xd8GPS",
            b"GIF89a",
            b"",
        ] {
            assert_eq!(jpeg(bad), None, "{bad:?}");
        }
        // Every way to cut a photo short, and every byte of it wrong once.
        let photo = [
            b"\xff\xd8",
            &exif(6)[..],
            &segment(0xda, b"\x01"),
            b"data\xff\xd9",
        ]
        .concat();
        for at in 0..photo.len() {
            jpeg(&photo[..at]);
            for wrong in [0, 0x7f, 0xff] {
                let mut photo = photo.clone();
                photo[at] = wrong;
                jpeg(&photo);
            }
        }
    }

    #[test]
    fn a_png_loses_its_text() {
        let chunk = |kind: &[u8], data: &[u8]| {
            [
                &u32::try_from(data.len()).unwrap().to_be_bytes(),
                kind,
                data,
                b"sum!",
            ]
            .concat()
        };
        let png = |chunks: &[Vec<u8>]| [PNG, &chunks.concat()].concat();
        let strip = |bytes: &[u8]| {
            let mut out = Vec::new();
            let ok = strip_png(&mut BufReader::new(bytes), &mut out).ok()?;
            ok.then_some(out)
        };
        let (head, data, end) = (
            chunk(b"IHDR", b"size"),
            chunk(b"IDAT", b"pixels"),
            chunk(b"IEND", b""),
        );
        let full = png(&[
            head.clone(),
            chunk(b"eXIf", b"GPS"),
            chunk(b"iTXt", b"GPS"),
            data.clone(),
            chunk(b"tEXt", b""),
            end.clone(),
        ]);
        assert_eq!(strip(&full).unwrap(), png(&[head, data, end]));
        assert_eq!(strip(&full[..full.len() - 2]), None);
        assert_eq!(strip(&[PNG, b"\xff\xff\xff\xffIDATx"].concat()), None);
    }
}
