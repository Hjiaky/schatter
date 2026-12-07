//! MP4 and QuickTime (ISO base media) files: the `moov` box and its sample
//! tables, read from bytes that are anyone's. Every box is held to the box
//! around it and to the file; every count to [`MAX_SAMPLES`] before
//! anything is made by it; every time to the longest film. A file in
//! fragments (`moof`) is not read: it says so.

use super::index::{
    Audio, Index, MAX_SAMPLE_BYTES, MAX_SAMPLES, MAX_SIDE, Read, Refused, Sample, Sound, Video,
    micros, within,
};

/// The most boxes looked at in one file.
const MAX_BOXES: usize = 1 << 16;
/// The most boxes inside each other.
const MAX_DEPTH: usize = 12;
/// The most tracks looked at.
const MAX_TRACKS: usize = 16;
/// The most entries of an edit list read.
const MAX_EDITS: usize = 64;

/// Whether `data` looks like an ISO base media file.
pub fn looks_like(data: &[u8]) -> bool {
    matches!(
        data.get(4..8),
        Some(b"ftyp" | b"moov" | b"mdat" | b"free" | b"wide" | b"skip")
    )
}

fn damaged(why: &str) -> Refused {
    Refused::damaged(why)
}

/// A box: its type and what it holds.
struct Box<'a> {
    kind: [u8; 4],
    body: &'a [u8],
    /// Where the body starts in the file.
    at: usize,
}

/// The boxes in `bytes` (which start at `base` in the file).
struct Boxes<'a> {
    bytes: &'a [u8],
    base: usize,
    pos: usize,
}

impl<'a> Boxes<'a> {
    fn new(bytes: &'a [u8], base: usize) -> Self {
        Self {
            bytes,
            base,
            pos: 0,
        }
    }
}

impl<'a> Iterator for Boxes<'a> {
    type Item = Read<Box<'a>>;

    fn next(&mut self) -> Option<Self::Item> {
        let rest = self.bytes.get(self.pos..)?;
        if rest.is_empty() {
            return None;
        }
        // A few bytes of padding at the end of a box are not a box.
        if rest.len() < 8 {
            self.pos = self.bytes.len();
            return None;
        }
        let size32 = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]) as u64;
        let kind = [rest[4], rest[5], rest[6], rest[7]];
        let (head, size) = match size32 {
            0 => (8u64, rest.len() as u64),
            1 => {
                let Some(large) = rest.get(8..16) else {
                    self.pos = self.bytes.len();
                    return Some(Err(damaged("a box ends early")));
                };
                (16, u64::from_be_bytes(large.try_into().unwrap_or([0; 8])))
            }
            n => (8, n),
        };
        if size < head || size > rest.len() as u64 {
            self.pos = self.bytes.len();
            return Some(Err(damaged("a box is larger than what holds it")));
        }
        let (head, size) = (head as usize, size as usize);
        let item = Box {
            kind,
            body: &rest[head..size],
            at: self.base + self.pos + head,
        };
        self.pos += size;
        Some(Ok(item))
    }
}

/// Counts the boxes looked at, against [`MAX_BOXES`].
struct Budget(usize);

impl Budget {
    fn take(&mut self) -> Read<()> {
        self.0 += 1;
        if self.0 > MAX_BOXES {
            return Err(damaged("too many boxes"));
        }
        Ok(())
    }
}

/// The first box of `kind` in `bytes`.
fn find<'a>(
    bytes: &'a [u8],
    base: usize,
    kind: &[u8; 4],
    budget: &mut Budget,
) -> Read<Option<Box<'a>>> {
    for b in Boxes::new(bytes, base) {
        budget.take()?;
        let b = b?;
        if &b.kind == kind {
            return Ok(Some(b));
        }
    }
    Ok(None)
}

/// The box at the end of `path`, inside `bytes`.
fn path<'a>(
    bytes: &'a [u8],
    base: usize,
    path: &[&[u8; 4]],
    budget: &mut Budget,
) -> Read<Option<Box<'a>>> {
    if path.len() > MAX_DEPTH {
        return Err(damaged("boxes too deep"));
    }
    let (mut bytes, mut base) = (bytes, base);
    let mut found = None;
    for kind in path {
        match find(bytes, base, kind, budget)? {
            Some(b) => {
                (bytes, base) = (b.body, b.at);
                found = Some(b);
            }
            None => return Ok(None),
        }
    }
    Ok(found)
}

/// Big-endian numbers out of a box's body.
struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }
    fn take(&mut self, n: usize) -> Read<&'a [u8]> {
        let end = self
            .at
            .checked_add(n)
            .ok_or_else(|| damaged("a box ends early"))?;
        let part = self
            .bytes
            .get(self.at..end)
            .ok_or_else(|| damaged("a box ends early"))?;
        self.at = end;
        Ok(part)
    }
    fn skip(&mut self, n: usize) -> Read<()> {
        self.take(n).map(|_| ())
    }
    fn u8(&mut self) -> Read<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Read<u16> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Read<u32> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Read<u64> {
        let b = self.take(8)?;
        Ok(u64::from_be_bytes(b.try_into().unwrap_or([0; 8])))
    }
    /// A count of entries of `each` bytes, held to what the box holds and
    /// to [`MAX_SAMPLES`].
    fn count(&mut self, each: usize) -> Read<usize> {
        let n = self.u32()? as usize;
        if n > MAX_SAMPLES {
            return Err(Refused::TooLong);
        }
        if n.saturating_mul(each) > self.bytes.len().saturating_sub(self.at) {
            return Err(damaged("a table is longer than its box"));
        }
        Ok(n)
    }
    fn rest(&self) -> &'a [u8] {
        self.bytes.get(self.at..).unwrap_or_default()
    }
}

/// Reads the film in `data`.
pub fn read(data: &[u8]) -> Read<Index> {
    let mut budget = Budget(0);
    let mut moov = None;
    let mut fragments = false;
    for b in Boxes::new(data, 0) {
        budget.take()?;
        let b = b?;
        match &b.kind {
            b"moov" if moov.is_none() => moov = Some(b),
            b"moof" => fragments = true,
            _ => {}
        }
    }
    let moov = moov.ok_or_else(|| damaged("no moov box"))?;
    if fragments || find(moov.body, moov.at, b"mvex", &mut budget)?.is_some() {
        return Err(Refused::Format("MP4 in fragments".into()));
    }
    let movie_scale = match find(moov.body, moov.at, b"mvhd", &mut budget)? {
        Some(mvhd) => {
            let mut c = Cursor::new(mvhd.body);
            let version = c.u8()?;
            c.skip(3)?;
            c.skip(if version == 1 { 16 } else { 8 })?;
            u64::from(c.u32()?)
        }
        None => 1000,
    };
    let (mut video, mut audio) = (None, None);
    let mut duration = 0i64;
    let mut tracks = 0;
    for b in Boxes::new(moov.body, moov.at) {
        budget.take()?;
        let b = b?;
        if &b.kind != b"trak" {
            continue;
        }
        tracks += 1;
        if tracks > MAX_TRACKS {
            break;
        }
        let Some(track) = track(&b, data.len(), movie_scale, &mut budget)? else {
            continue;
        };
        match track {
            Track::Video(v) if video.is_none() => {
                if let Ok(v) = &v {
                    duration = duration.max(end_of(&v.samples));
                }
                video = Some(v);
            }
            Track::Audio(a, length) if audio.is_none() => {
                if a.is_ok() {
                    duration = duration.max(length);
                }
                audio = Some(a);
            }
            _ => {}
        }
    }
    Index::of(video, audio, duration)
}

fn end_of(samples: &[Sample]) -> i64 {
    samples.iter().map(|s| s.at).max().unwrap_or(0)
}

enum Track {
    Video(Read<Video>),
    /// The track, and how long it is.
    Audio(Read<Audio>, i64),
}

/// What a sample entry says the track's codec is.
enum Entry {
    Video {
        avcc: Vec<u8>,
        width: u32,
        height: u32,
    },
    Audio {
        sound: Sound,
        rate: u32,
        channels: u8,
    },
}

fn track(
    trak: &Box<'_>,
    file: usize,
    movie_scale: u64,
    budget: &mut Budget,
) -> Read<Option<Track>> {
    let Some(mdia) = find(trak.body, trak.at, b"mdia", budget)? else {
        return Ok(None);
    };
    let Some(hdlr) = find(mdia.body, mdia.at, b"hdlr", budget)? else {
        return Ok(None);
    };
    let handler = hdlr.body.get(8..12).unwrap_or_default();
    let is_video = handler == b"vide";
    if !is_video && handler != b"soun" {
        return Ok(None);
    }
    let read = || -> Read<(Entry, Vec<Sample>, u8, i64)> {
        let mut budget = Budget(0);
        let mdhd =
            find(mdia.body, mdia.at, b"mdhd", &mut budget)?.ok_or_else(|| damaged("no mdhd"))?;
        let mut c = Cursor::new(mdhd.body);
        let version = c.u8()?;
        c.skip(3)?;
        c.skip(if version == 1 { 16 } else { 8 })?;
        let scale = u64::from(c.u32()?);
        let length = if version == 1 {
            c.u64()?
        } else {
            u64::from(c.u32()?)
        };
        if scale == 0 {
            return Err(damaged("a time scale of zero"));
        }
        let stbl = path(mdia.body, mdia.at, &[b"minf", b"stbl"], &mut budget)?
            .ok_or_else(|| damaged("no sample table"))?;
        let stsd = find(stbl.body, stbl.at, b"stsd", &mut budget)?
            .ok_or_else(|| damaged("no sample description"))?;
        let entry = entry(stsd.body, stsd.at, &mut budget)?;
        let shift = edits(trak, movie_scale, scale, &mut budget)?;
        let samples = samples(&stbl, file, scale, shift, &mut budget)?;
        let turn = if is_video {
            turn_of(trak, &mut budget)?
        } else {
            0
        };
        let length = micros(i128::from(length), scale).unwrap_or(0);
        Ok((entry, samples, turn, length))
    };
    let result = read();
    budget.0 = budget.0.saturating_add(1);
    Ok(Some(match result {
        Ok((
            Entry::Video {
                avcc,
                width,
                height,
            },
            samples,
            turn,
            _,
        )) if is_video => {
            let (width, height) = if turn % 2 == 1 {
                (height, width)
            } else {
                (width, height)
            };
            Track::Video(Ok(Video {
                avcc,
                width,
                height,
                turn,
                samples,
            }))
        }
        Ok((
            Entry::Audio {
                sound,
                rate,
                channels,
            },
            samples,
            _,
            length,
        )) if !is_video => {
            let length = length.max(end_of(&samples));
            Track::Audio(
                Ok(Audio {
                    sound,
                    rate,
                    channels,
                    samples,
                }),
                length,
            )
        }
        Ok(_) => return Ok(None),
        Err(e) if is_video => Track::Video(Err(e)),
        Err(e) => Track::Audio(Err(e), 0),
    }))
}

/// The track's codec, from its first sample entry.
fn entry(stsd: &[u8], base: usize, budget: &mut Budget) -> Read<Entry> {
    let mut c = Cursor::new(stsd);
    c.skip(4)?; // version, flags
    if c.u32()? == 0 {
        return Err(damaged("no sample entry"));
    }
    let skipped = c.at;
    let first = Boxes::new(c.rest(), base + skipped)
        .next()
        .ok_or_else(|| damaged("no sample entry"))??;
    budget.take()?;
    let name = |n: &str| Err(Refused::Format(n.into()));
    match &first.kind {
        b"avc1" | b"avc3" => {
            let mut c = Cursor::new(first.body);
            c.skip(24)?; // reserved, reference index, pre-defined, reserved
            let width = u32::from(c.u16()?);
            let height = u32::from(c.u16()?);
            c.skip(50)?; // resolutions, frame count, compressor, depth, pre-defined
            if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
                return Err(Refused::TooLarge);
            }
            let avcc = find(c.rest(), first.at + c.at, b"avcC", budget)?
                .ok_or_else(|| damaged("no avcC"))?;
            Ok(Entry::Video {
                avcc: avcc.body.to_vec(),
                width,
                height,
            })
        }
        b"hvc1" | b"hev1" => name("HEVC"),
        b"vp08" => name("VP8"),
        b"vp09" => name("VP9"),
        b"av01" => name("AV1"),
        b"mp4v" => name("MPEG-4 Visual"),
        b"jpeg" | b"mjpa" | b"mjpb" => name("Motion JPEG"),
        b"apcn" | b"apch" | b"apcs" | b"apco" | b"ap4h" => name("ProRes"),
        b"mp4a" | b"Opus" | b".mp3" => audio_entry(&first, budget),
        b"ac-3" => name("AC-3"),
        b"ec-3" => name("E-AC-3"),
        b"alac" => name("ALAC"),
        b"fLaC" => name("FLAC"),
        b"samr" | b"sawb" => name("AMR"),
        b"twos" | b"sowt" | b"lpcm" | b"in24" | b"in32" | b"fl32" | b"fl64" => name("PCM"),
        other => name(String::from_utf8_lossy(other).trim()),
    }
}

fn audio_entry(entry: &Box<'_>, budget: &mut Budget) -> Read<Entry> {
    let mut c = Cursor::new(entry.body);
    c.skip(8)?; // reserved, reference index
    let version = c.u16()?;
    c.skip(6)?; // revision, vendor
    let channels = c.u16()?;
    c.skip(6)?; // sample size, compression, packet size
    let mut rate = c.u32()? >> 16;
    match version {
        0 => {}
        1 => c.skip(16)?,
        2 => {
            c.skip(4)?;
            let r = f64::from_bits(c.u64()?);
            if r.is_finite() && (1.0..=384_000.0).contains(&r) {
                rate = r as u32;
            }
            c.skip(24)?;
        }
        _ => return Err(damaged("a sound entry of an unknown version")),
    }
    let channels = channels.clamp(1, 8) as u8;
    let rate = rate.clamp(8_000, 192_000);
    let (children, base) = (c.rest(), entry.at + c.at);
    let sound = match &entry.kind {
        b".mp3" => Sound::Mp3,
        b"Opus" => {
            let dops = find(children, base, b"dOps", budget)?.ok_or_else(|| damaged("no dOps"))?;
            let mut d = Cursor::new(dops.body);
            d.u8()?; // version
            let channels = d.u8()?;
            let skip = u32::from(d.u16()?);
            opus(channels, skip)?
        }
        _ => {
            // The esds is the entry's, or (QuickTime) inside its `wave`.
            let esds = match find(children, base, b"esds", budget)? {
                Some(b) => Some(b),
                None => match find(children, base, b"wave", budget)? {
                    Some(wave) => find(wave.body, wave.at, b"esds", budget)?,
                    None => None,
                },
            };
            let esds = esds.ok_or_else(|| damaged("no esds"))?;
            esds_sound(esds.body)?
        }
    };
    Ok(Entry::Audio {
        sound,
        rate,
        channels,
    })
}

/// Opus as this program plays it: one or two channels.
pub fn opus(channels: u8, skip: u32) -> Read<Sound> {
    if !(1..=2).contains(&channels) {
        return Err(Refused::Format("Opus of more than two channels".into()));
    }
    // More than a second of nothing at its start is no film's.
    Ok(Sound::Opus {
        channels,
        skip: skip.min(48_000),
    })
}

/// The sound an MPEG-4 elementary stream descriptor names.
fn esds_sound(body: &[u8]) -> Read<Sound> {
    let mut c = Cursor::new(body);
    c.skip(4)?; // version, flags
    // A descriptor: its tag, then its length in up to four bytes of seven
    // bits each.
    fn head(c: &mut Cursor<'_>) -> Read<(u8, usize)> {
        let tag = c.u8()?;
        let mut len = 0usize;
        for _ in 0..4 {
            let b = c.u8()?;
            len = (len << 7) | (b & 0x7f) as usize;
            if b & 0x80 == 0 {
                break;
            }
        }
        Ok((tag, len))
    }
    let (tag, _) = head(&mut c)?;
    if tag != 3 {
        return Err(damaged("an esds without its descriptor"));
    }
    c.skip(2)?; // ES_ID
    let flags = c.u8()?;
    if flags & 0x80 != 0 {
        c.skip(2)?;
    }
    if flags & 0x40 != 0 {
        let n = c.u8()? as usize;
        c.skip(n)?;
    }
    if flags & 0x20 != 0 {
        c.skip(2)?;
    }
    let (tag, _) = head(&mut c)?;
    if tag != 4 {
        return Err(damaged("an esds without its decoder's descriptor"));
    }
    let object = c.u8()?;
    c.skip(12)?; // stream type, buffer, bit rates
    match object {
        0x40 | 0x66..=0x68 => {
            let (tag, len) = head(&mut c)?;
            if tag != 5 || len == 0 || len > 64 {
                return Err(damaged("AAC without its configuration"));
            }
            Ok(Sound::Aac(c.take(len)?.to_vec()))
        }
        0x69 | 0x6b => Ok(Sound::Mp3),
        0xa5 => Err(Refused::Format("AC-3".into())),
        0xa6 => Err(Refused::Format("E-AC-3".into())),
        0xdd => Err(Refused::Format("Vorbis".into())),
        _ => Err(Refused::Format(format!("MPEG-4 sound of type {object:#x}"))),
    }
}

/// How far the track's times are moved by its edit list, in the track's
/// own units (positive: later). Only what a film has in practice is read:
/// an empty edit at the start (a delay), then where the media starts.
fn edits(trak: &Box<'_>, movie_scale: u64, scale: u64, budget: &mut Budget) -> Read<i128> {
    let Some(elst) = path(trak.body, trak.at, &[b"edts", b"elst"], budget)? else {
        return Ok(0);
    };
    let mut c = Cursor::new(elst.body);
    let version = c.u8()?;
    c.skip(3)?;
    let count = (c.u32()? as usize).min(MAX_EDITS);
    let mut delay = 0i128;
    for _ in 0..count {
        let (length, start) = if version == 1 {
            (c.u64()? as i128, c.u64()? as i64 as i128)
        } else {
            (i128::from(c.u32()?), i128::from(c.u32()? as i32))
        };
        c.skip(4)?; // rate
        if start == -1 {
            // An empty edit, in the movie's units.
            if movie_scale == 0 {
                return Err(damaged("a time scale of zero"));
            }
            delay = delay
                .saturating_add(length.saturating_mul(i128::from(scale)) / i128::from(movie_scale));
            continue;
        }
        return Ok(delay - start);
    }
    Ok(delay)
}

/// Quarter turns clockwise the track's matrix asks for.
fn turn_of(trak: &Box<'_>, budget: &mut Budget) -> Read<u8> {
    let Some(tkhd) = find(trak.body, trak.at, b"tkhd", budget)? else {
        return Ok(0);
    };
    let mut c = Cursor::new(tkhd.body);
    let version = c.u8()?;
    c.skip(3)?;
    c.skip(if version == 1 { 32 } else { 20 })?; // times, id, duration
    c.skip(16)?; // reserved, layer, group, volume, reserved
    let a = c.u32()? as i32;
    let b = c.u32()? as i32;
    c.skip(4)?;
    let cc = c.u32()? as i32;
    let d = c.u32()? as i32;
    Ok(match (a.signum(), b.signum(), cc.signum(), d.signum()) {
        (0, 1, -1, 0) => 1,
        (-1, 0, 0, -1) => 2,
        (0, -1, 1, 0) => 3,
        _ => 0,
    })
}

/// The samples of a track, from its tables, in the order they are decoded.
fn samples(
    stbl: &Box<'_>,
    file: usize,
    scale: u64,
    shift: i128,
    budget: &mut Budget,
) -> Read<Vec<Sample>> {
    let table = |kind: &[u8; 4], budget: &mut Budget| -> Read<Option<&[u8]>> {
        Ok(find(stbl.body, stbl.at, kind, budget)?.map(|b| b.body))
    };
    // Sizes.
    let stsz = table(b"stsz", budget)?;
    let stz2 = table(b"stz2", budget)?;
    let sizes: Vec<u32> = match (stsz, stz2) {
        (Some(body), _) => {
            let mut c = Cursor::new(body);
            c.skip(4)?;
            let uniform = c.u32()?;
            if uniform != 0 {
                let n = c.u32()? as usize;
                if n > MAX_SAMPLES {
                    return Err(Refused::TooLong);
                }
                vec![uniform; n]
            } else {
                let n = c.count(4)?;
                (0..n).map(|_| c.u32()).collect::<Read<_>>()?
            }
        }
        (None, Some(_)) => return Err(Refused::Format("compact sample sizes".into())),
        (None, None) => return Err(damaged("no sample sizes")),
    };
    let n = sizes.len();
    if sizes.iter().any(|&s| s as usize > MAX_SAMPLE_BYTES) {
        return Err(damaged("a sample is too large"));
    }
    // Where the chunks are.
    let offsets: Vec<u64> = if let Some(body) = table(b"stco", budget)? {
        let mut c = Cursor::new(body);
        c.skip(4)?;
        let k = c.count(4)?;
        (0..k)
            .map(|_| c.u32().map(u64::from))
            .collect::<Read<_>>()?
    } else if let Some(body) = table(b"co64", budget)? {
        let mut c = Cursor::new(body);
        c.skip(4)?;
        let k = c.count(8)?;
        (0..k).map(|_| c.u64()).collect::<Read<_>>()?
    } else {
        return Err(damaged("no chunk offsets"));
    };
    // How many samples each chunk holds.
    let stsc = table(b"stsc", budget)?.ok_or_else(|| damaged("no sample-to-chunk table"))?;
    let mut c = Cursor::new(stsc);
    c.skip(4)?;
    let k = c.count(12)?;
    let mut runs = Vec::with_capacity(k);
    for _ in 0..k {
        let first = c.u32()? as usize;
        let per = c.u32()? as usize;
        c.skip(4)?;
        if first == 0 || per == 0 || per > MAX_SAMPLES {
            return Err(damaged("a sample-to-chunk entry does not read"));
        }
        runs.push((first - 1, per));
    }
    let mut placed = Vec::with_capacity(n);
    for (i, &(first, per)) in runs.iter().enumerate() {
        let next = runs.get(i + 1).map_or(offsets.len(), |r| r.0);
        if next < first {
            return Err(damaged("the sample-to-chunk table goes back"));
        }
        for &chunk_at in offsets.iter().take(next).skip(first) {
            let mut at = chunk_at;
            for _ in 0..per {
                let Some(&size) = sizes.get(placed.len()) else {
                    break;
                };
                if !within(at, u64::from(size), file) {
                    return Err(damaged("a sample lies outside the file"));
                }
                placed.push((at as usize, size));
                at += u64::from(size);
            }
            if placed.len() >= n {
                break;
            }
        }
        if placed.len() >= n {
            break;
        }
    }
    if placed.len() < n {
        return Err(damaged("the chunks hold fewer samples than the sizes name"));
    }
    // When each is decoded.
    let stts = table(b"stts", budget)?.ok_or_else(|| damaged("no time-to-sample table"))?;
    let mut c = Cursor::new(stts);
    c.skip(4)?;
    let k = c.count(8)?;
    let mut decode_times = Vec::with_capacity(n);
    let mut t = 0i128;
    'runs: for _ in 0..k {
        let count = c.u32()?;
        let delta = i128::from(c.u32()?);
        for _ in 0..count {
            if decode_times.len() >= n {
                break 'runs;
            }
            decode_times.push(t);
            t += delta;
        }
    }
    while decode_times.len() < n {
        decode_times.push(t);
    }
    // When each is shown.
    let mut offsets_shown = vec![0i128; n];
    if let Some(ctts) = table(b"ctts", budget)? {
        let mut c = Cursor::new(ctts);
        let version = c.u8()?;
        c.skip(3)?;
        let k = c.count(8)?;
        let mut i = 0usize;
        'ctts: for _ in 0..k {
            let count = c.u32()?;
            let raw = c.u32()?;
            let offset = if version == 1 {
                i128::from(raw as i32)
            } else {
                i128::from(raw)
            };
            for _ in 0..count {
                let Some(slot) = offsets_shown.get_mut(i) else {
                    break 'ctts;
                };
                *slot = offset;
                i += 1;
            }
        }
    }
    // Which are places to start from; without the table, all are.
    let mut keys = vec![true; n];
    if let Some(stss) = table(b"stss", budget)? {
        keys.fill(false);
        let mut c = Cursor::new(stss);
        c.skip(4)?;
        let k = c.count(4)?;
        for _ in 0..k {
            let i = c.u32()? as usize;
            if let Some(slot) = i.checked_sub(1).and_then(|i| keys.get_mut(i)) {
                *slot = true;
            }
        }
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let (offset, size) = placed[i];
        let at = micros(decode_times[i] + offsets_shown[i] + shift, scale)?;
        out.push(Sample {
            offset,
            size,
            at: at.max(0),
            key: keys[i],
        });
    }
    Ok(out)
}
