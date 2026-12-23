//! MP4 and QuickTime (ISO base media) files: the `moov` box and its sample
//! tables, and the fragments (`moof`) of a file written in them, as phones
//! and screen recorders often write, read from bytes that are anyone's.
//! Every box is held to the box around it and to the file; every count to
//! [`MAX_SAMPLES`] before anything is made by it; every time to the
//! longest film.

use super::index::{
    Audio, FilmCodec, Index, MAX_SAMPLE_BYTES, MAX_SAMPLES, MAX_SIDE, PCM_BYTES, Pcm, Read,
    Refused, Sample, Sound, Video, micros, pcm_samples, within,
};

/// The most boxes looked at in one file: a file of fragments of one
/// picture each has six for every picture.
const MAX_BOXES: usize = 1 << 20;
/// The most boxes inside each other.
const MAX_DEPTH: usize = 12;
/// The most tracks looked at.
const MAX_TRACKS: usize = 16;
/// The most entries of an edit list read.
const MAX_EDITS: usize = 64;
/// The most samples of a track's fragments looked at, those joined into
/// one (PCM) included.
const MAX_VISITED: usize = 1 << 24;

/// Whether `data` looks like an ISO base media file.
pub fn looks_like(data: &[u8]) -> bool {
    matches!(
        data.get(4..8),
        Some(b"ftyp" | b"moov" | b"mdat" | b"free" | b"wide" | b"skip" | b"styp")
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
    /// Where the box itself starts in the file.
    start: usize,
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
            start: self.base + self.pos,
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

/// A track as far as it was read, with what its fragments need.
struct Found {
    id: u32,
    track: Track,
    /// Its own time scale, the shift of its edit list (in that scale).
    scale: u64,
    shift: i128,
    /// PCM: the bytes of a frame.
    pcm: Option<usize>,
}

/// What `trex` says of a track's fragments where they say nothing.
#[derive(Clone, Copy, Default)]
struct Defaults {
    duration: u32,
    size: u32,
    flags: u32,
}

/// Reads the film in `data`.
pub fn read(data: &[u8]) -> Read<Index> {
    let mut budget = Budget(0);
    let mut moov = None;
    let mut moofs = Vec::new();
    for b in Boxes::new(data, 0) {
        budget.take()?;
        let b = b?;
        match &b.kind {
            b"moov" if moov.is_none() => moov = Some(b),
            b"moof" => moofs.push(b),
            _ => {}
        }
    }
    let moov = moov.ok_or_else(|| damaged("no moov box"))?;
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
    let (mut video, mut audio): (Option<Found>, Option<Found>) = (None, None);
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
        let Some(found) = track(&b, data.len(), movie_scale, &mut budget)? else {
            continue;
        };
        match found.track {
            Track::Video(_) if video.is_none() => video = Some(found),
            Track::Audio(..) if audio.is_none() => audio = Some(found),
            _ => {}
        }
    }
    if !moofs.is_empty() {
        let mut defaults = std::collections::HashMap::new();
        if let Some(mvex) = find(moov.body, moov.at, b"mvex", &mut budget)? {
            for b in Boxes::new(mvex.body, mvex.at) {
                budget.take()?;
                let b = b?;
                if &b.kind == b"trex" {
                    let mut c = Cursor::new(b.body);
                    c.skip(4)?;
                    let id = c.u32()?;
                    c.skip(4)?; // the sample description
                    let d = Defaults {
                        duration: c.u32()?,
                        size: c.u32()?,
                        flags: c.u32()?,
                    };
                    if defaults.len() < MAX_TRACKS {
                        defaults.insert(id, d);
                    }
                }
            }
        }
        for found in [&mut video, &mut audio].into_iter().flatten() {
            let d = defaults.get(&found.id).copied().unwrap_or_default();
            fragments(found, &moofs, d, data.len(), &mut budget)?;
        }
    }
    let mut duration = 0i64;
    let video = video.and_then(|f| match f.track {
        Track::Video(v) => {
            if let Ok(v) = &v {
                duration = duration.max(end_of(&v.samples));
            }
            Some(v)
        }
        Track::Audio(..) => None,
    });
    let audio = audio.and_then(|f| match f.track {
        Track::Audio(a, length) => {
            if let Ok(a) = &a {
                duration = duration.max(length.max(end_of(&a.samples)));
            }
            Some(a)
        }
        Track::Video(_) => None,
    });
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

impl Track {
    fn samples(&mut self) -> Option<&mut Vec<Sample>> {
        match self {
            Track::Video(Ok(v)) => Some(&mut v.samples),
            Track::Audio(Ok(a), _) => Some(&mut a.samples),
            _ => None,
        }
    }
}

/// What a sample entry says the track's codec is.
enum Entry {
    Video {
        codec: FilmCodec,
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
) -> Read<Option<Found>> {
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
    let id = match find(trak.body, trak.at, b"tkhd", budget)? {
        Some(tkhd) => {
            let mut c = Cursor::new(tkhd.body);
            let version = c.u8()?;
            c.skip(3)?;
            c.skip(if version == 1 { 16 } else { 8 })?;
            c.u32()?
        }
        None => 0,
    };
    let mut scale = 1;
    let mut shift = 0;
    let mut pcm = None;
    let read = |scale_out: &mut u64,
                shift_out: &mut i128,
                pcm_out: &mut Option<usize>|
     -> Read<(Entry, Vec<Sample>, u8, i64)> {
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
        *scale_out = scale;
        *shift_out = shift;
        let samples = match &entry {
            Entry::Audio {
                sound: Sound::Pcm(p),
                rate,
                ..
            } => {
                *pcm_out = Some(p.frame_bytes());
                pcm_chunks(&stbl, file, p, *rate, micros(shift, scale)?, &mut budget)?
            }
            _ => samples(&stbl, file, scale, shift, &mut budget)?,
        };
        let turn = if is_video {
            turn_of(trak, &mut budget)?
        } else {
            0
        };
        let length = micros(i128::from(length), scale).unwrap_or(0);
        Ok((entry, samples, turn, length))
    };
    let result = read(&mut scale, &mut shift, &mut pcm);
    budget.0 = budget.0.saturating_add(1);
    let track = match result {
        Ok((
            Entry::Video {
                codec,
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
                codec,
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
    };
    Ok(Some(Found {
        id,
        track,
        scale,
        shift,
        pcm,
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
        b"avc1" | b"avc3" | b"vp08" | b"vp09" | b"av01" => {
            let mut c = Cursor::new(first.body);
            c.skip(24)?; // reserved, reference index, pre-defined, reserved
            let width = u32::from(c.u16()?);
            let height = u32::from(c.u16()?);
            c.skip(50)?; // resolutions, frame count, compressor, depth, pre-defined
            if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
                return Err(Refused::TooLarge);
            }
            let codec = match &first.kind {
                b"vp08" => FilmCodec::Vp8,
                b"vp09" => FilmCodec::Vp9,
                b"av01" => {
                    let av1c = find(c.rest(), first.at + c.at, b"av1C", budget)?
                        .ok_or_else(|| damaged("no av1C"))?;
                    super::index::av1(av1c.body)?
                }
                _ => {
                    let avcc = find(c.rest(), first.at + c.at, b"avcC", budget)?
                        .ok_or_else(|| damaged("no avcC"))?;
                    FilmCodec::H264(avcc.body.to_vec())
                }
            };
            Ok(Entry::Video {
                codec,
                width,
                height,
            })
        }
        b"hvc1" | b"hev1" | b"dvh1" | b"dvhe" => name("HEVC"),
        b"mp4v" => name("MPEG-4 Visual"),
        b"jpeg" | b"mjpa" | b"mjpb" => name("Motion JPEG"),
        b"apcn" | b"apch" | b"apcs" | b"apco" | b"ap4h" => name("ProRes"),
        b"mp4a" | b"Opus" | b".mp3" | b"fLaC" | b"twos" | b"sowt" | b"lpcm" | b"in24" | b"in32"
        | b"fl32" | b"fl64" | b"raw " => audio_entry(&first, budget),
        b"ac-3" => name("AC-3"),
        b"ec-3" => name("E-AC-3"),
        b"alac" => name("ALAC"),
        b"samr" | b"sawb" => name("AMR"),
        other => name(String::from_utf8_lossy(other).trim()),
    }
}

/// The `wave` box of a QuickTime sound entry, or the entry's own boxes,
/// says whether 24 and 32 bits are little-endian (`enda`).
fn little_endian(children: &[u8], base: usize, budget: &mut Budget) -> Read<bool> {
    let enda = match find(children, base, b"enda", budget)? {
        Some(b) => Some(b),
        None => match find(children, base, b"wave", budget)? {
            Some(wave) => find(wave.body, wave.at, b"enda", budget)?,
            None => None,
        },
    };
    Ok(enda.is_some_and(|b| b.body.get(..2).is_some_and(|v| v != [0, 0])))
}

fn audio_entry(entry: &Box<'_>, budget: &mut Budget) -> Read<Entry> {
    let mut c = Cursor::new(entry.body);
    c.skip(8)?; // reserved, reference index
    let version = c.u16()?;
    c.skip(6)?; // revision, vendor
    let channels = c.u16()?;
    let bits = c.u16()?;
    c.skip(4)?; // compression, packet size
    let mut rate = c.u32()? >> 16;
    // Version 2 (lpcm): its own rate, channels, bits and flags.
    let mut v2 = None;
    match version {
        0 => {}
        1 => c.skip(16)?,
        2 => {
            c.skip(4)?;
            let r = f64::from_bits(c.u64()?);
            if r.is_finite() && (1.0..=384_000.0).contains(&r) {
                rate = r as u32;
            }
            let channels = c.u32()?;
            c.skip(4)?;
            let bits = c.u32()?;
            let flags = c.u32()?;
            c.skip(8)?;
            v2 = Some((channels, bits, flags));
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
        b"fLaC" => {
            let dfla = find(children, base, b"dfLa", budget)?.ok_or_else(|| damaged("no dfLa"))?;
            let mut d = Cursor::new(dfla.body);
            d.skip(4)?; // version, flags
            streaminfo(d.rest())?
        }
        b"twos" | b"sowt" | b"in24" | b"in32" | b"fl32" | b"fl64" | b"raw " => {
            let little = little_endian(children, base, budget)?;
            let (bits, float, big) = match &entry.kind {
                b"twos" => (u32::from(bits).clamp(8, 16), false, true),
                b"sowt" => (16, false, false),
                b"raw " => (8, false, false),
                b"in24" => (24, false, !little),
                b"in32" => (32, false, !little),
                b"fl32" => (32, true, !little),
                _ => (64, true, !little),
            };
            let mut p = Pcm::new(bits, float, big, u32::from(channels))?;
            // QuickTime's "twos" of eight bits has a sign, its "raw " none.
            p.unsigned = &entry.kind == b"raw ";
            Sound::Pcm(p)
        }
        b"lpcm" => {
            let (channels, bits, flags) = v2.ok_or_else(|| damaged("lpcm of an old version"))?;
            let float = flags & 1 != 0;
            let big = flags & 2 != 0;
            let mut p = Pcm::new(bits, float, big, channels)?;
            p.unsigned = !float && flags & 4 == 0 && bits == 8;
            Sound::Pcm(p)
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
    let channels = match &sound {
        Sound::Pcm(p) => p.channels,
        _ => channels,
    };
    Ok(Entry::Audio {
        sound,
        rate,
        channels,
    })
}

/// The STREAMINFO block at the start of FLAC's metadata (a block's head,
/// then its 34 bytes).
pub fn streaminfo(blocks: &[u8]) -> Read<Sound> {
    match blocks.get(..4) {
        Some([kind, 0, 0, 34]) if kind & 0x7f == 0 => {}
        _ => return Err(damaged("FLAC without its stream information")),
    }
    let info = blocks
        .get(4..38)
        .ok_or_else(|| damaged("FLAC without its stream information"))?;
    super::heads::flac_info(info)?;
    Ok(Sound::Flac(info.to_vec()))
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
        0xdd => Err(Refused::Format("Vorbis in MP4".into())),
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

/// Where the chunks are, from `stco` or `co64`.
fn chunk_offsets(stbl: &Box<'_>, budget: &mut Budget) -> Read<Vec<u64>> {
    if let Some(b) = find(stbl.body, stbl.at, b"stco", budget)? {
        let mut c = Cursor::new(b.body);
        c.skip(4)?;
        let k = c.count(4)?;
        (0..k).map(|_| c.u32().map(u64::from)).collect()
    } else if let Some(b) = find(stbl.body, stbl.at, b"co64", budget)? {
        let mut c = Cursor::new(b.body);
        c.skip(4)?;
        let k = c.count(8)?;
        (0..k).map(|_| c.u64()).collect()
    } else {
        Ok(Vec::new())
    }
}

/// The runs of `stsc`: from which chunk (from 0) how many samples each.
fn chunk_runs(stbl: &Box<'_>, budget: &mut Budget) -> Read<Vec<(usize, usize)>> {
    let Some(stsc) = find(stbl.body, stbl.at, b"stsc", budget)? else {
        return Ok(Vec::new());
    };
    let mut c = Cursor::new(stsc.body);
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
    for w in runs.windows(2) {
        if w[1].0 < w[0].0 {
            return Err(damaged("the sample-to-chunk table goes back"));
        }
    }
    Ok(runs)
}

/// The samples of a PCM track: QuickTime counts every frame a sample (and
/// often gives each the size 1), so its chunks are read as frames, as many
/// as `stsc` says each holds, cut into samples of [`PCM_BYTES`].
fn pcm_chunks(
    stbl: &Box<'_>,
    file: usize,
    pcm: &Pcm,
    rate: u32,
    start: i64,
    budget: &mut Budget,
) -> Read<Vec<Sample>> {
    let frames = match find(stbl.body, stbl.at, b"stsz", budget)? {
        Some(b) => {
            let mut c = Cursor::new(b.body);
            c.skip(8)?;
            u64::from(c.u32()?)
        }
        None => 0,
    };
    let offsets = chunk_offsets(stbl, budget)?;
    let runs = chunk_runs(stbl, budget)?;
    let frame_bytes = pcm.frame_bytes();
    let mut out = Vec::new();
    let mut done = 0u64;
    for (i, &(first, per)) in runs.iter().enumerate() {
        let next = runs.get(i + 1).map_or(offsets.len(), |r| r.0);
        for &at in offsets.iter().take(next).skip(first) {
            let n = (per as u64).min(frames.saturating_sub(done));
            if n == 0 {
                return Ok(out);
            }
            let bytes = n.saturating_mul(frame_bytes as u64);
            if !within(at, bytes, file) {
                return Err(damaged("a sample lies outside the file"));
            }
            let begins = start.saturating_add(micros(i128::from(done), u64::from(rate))?);
            pcm_samples(&mut out, at as usize, n, frame_bytes, rate, begins)?;
            done += n;
        }
    }
    Ok(out)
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
        // A file in fragments may have none here.
        (None, None) => Vec::new(),
    };
    let n = sizes.len();
    if n == 0 {
        return Ok(Vec::new());
    }
    if sizes.iter().any(|&s| s as usize > MAX_SAMPLE_BYTES) {
        return Err(damaged("a sample is too large"));
    }
    let offsets = chunk_offsets(stbl, budget)?;
    if offsets.is_empty() {
        return Err(damaged("no chunk offsets"));
    }
    let runs = chunk_runs(stbl, budget)?;
    if runs.is_empty() {
        return Err(damaged("no sample-to-chunk table"));
    }
    let mut placed = Vec::with_capacity(n);
    for (i, &(first, per)) in runs.iter().enumerate() {
        let next = runs.get(i + 1).map_or(offsets.len(), |r| r.0);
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

/// Adds the samples the fragments hold for the track `found`, in the order
/// they come: `moof` after `moof`, `trun` after `trun`. Every count is held
/// to what is left of [`MAX_SAMPLES`], every sample to the file.
fn fragments(
    found: &mut Found,
    moofs: &[Box<'_>],
    defaults: Defaults,
    file: usize,
    budget: &mut Budget,
) -> Read<()> {
    let (id, scale, shift, pcm) = (found.id, found.scale, found.shift, found.pcm);
    let Some(out) = found.track.samples() else {
        return Ok(());
    };
    // Where the next fragment's times go on from, without a `tfdt`.
    let mut time: i128 = 0;
    let mut visited = 0usize;
    if let Some(last) = out.last() {
        time = i128::from(last.at) * i128::from(scale) / 1_000_000 - shift;
    }
    for moof in moofs {
        for traf in Boxes::new(moof.body, moof.at) {
            budget.take()?;
            let traf = traf?;
            if &traf.kind != b"traf" {
                continue;
            }
            let Some(tfhd) = find(traf.body, traf.at, b"tfhd", budget)? else {
                continue;
            };
            let mut c = Cursor::new(tfhd.body);
            let flags = c.u32()? & 0x00ff_ffff;
            if c.u32()? != id {
                continue;
            }
            let base = if flags & 0x1 != 0 {
                c.u64()?
            } else {
                moof.start as u64
            };
            if flags & 0x2 != 0 {
                c.skip(4)?;
            }
            let mut d = defaults;
            if flags & 0x8 != 0 {
                d.duration = c.u32()?;
            }
            if flags & 0x10 != 0 {
                d.size = c.u32()?;
            }
            if flags & 0x20 != 0 {
                d.flags = c.u32()?;
            }
            if let Some(tfdt) = find(traf.body, traf.at, b"tfdt", budget)? {
                let mut c = Cursor::new(tfdt.body);
                let version = c.u8()?;
                c.skip(3)?;
                time = if version == 1 {
                    i128::from(c.u64()?)
                } else {
                    i128::from(c.u32()?)
                };
            }
            let mut data_at = base;
            for trun in Boxes::new(traf.body, traf.at) {
                budget.take()?;
                let trun = trun?;
                if &trun.kind != b"trun" {
                    continue;
                }
                let mut c = Cursor::new(trun.body);
                let head = c.u32()?;
                let (version, flags) = (head >> 24, head & 0x00ff_ffff);
                let count = c.u32()? as usize;
                // Each sample takes four bytes of the box for every field
                // it has; one with none is held to what is left.
                let each = 4 * [0x100, 0x200, 0x400, 0x800]
                    .iter()
                    .filter(|&&f| flags & f != 0)
                    .count();
                visited = visited.saturating_add(count);
                if count > MAX_SAMPLES - out.len().min(MAX_SAMPLES)
                    || count.saturating_mul(each) > trun.body.len()
                    || visited > MAX_VISITED
                {
                    return Err(Refused::TooLong);
                }
                if flags & 0x1 != 0 {
                    let offset = i64::from(c.u32()? as i32);
                    data_at = base
                        .checked_add_signed(offset)
                        .ok_or_else(|| damaged("a fragment's data lies outside the file"))?;
                }
                let first_flags = if flags & 0x4 != 0 {
                    Some(c.u32()?)
                } else {
                    None
                };
                for i in 0..count {
                    let duration = if flags & 0x100 != 0 {
                        c.u32()?
                    } else {
                        d.duration
                    };
                    let size = if flags & 0x200 != 0 { c.u32()? } else { d.size };
                    let sample_flags = if flags & 0x400 != 0 {
                        c.u32()?
                    } else if i == 0 {
                        first_flags.unwrap_or(d.flags)
                    } else {
                        d.flags
                    };
                    let shown = if flags & 0x800 != 0 {
                        let raw = c.u32()?;
                        if version == 0 {
                            i128::from(raw)
                        } else {
                            i128::from(raw as i32)
                        }
                    } else {
                        0
                    };
                    if size as usize > MAX_SAMPLE_BYTES {
                        return Err(damaged("a sample is too large"));
                    }
                    if !within(data_at, u64::from(size), file) {
                        return Err(damaged("a sample lies outside the file"));
                    }
                    let at = micros(time + shown + shift, scale)?.max(0);
                    let joined = pcm.is_some()
                        && out.last_mut().is_some_and(|last| {
                            let follows = last.offset as u64 + u64::from(last.size) == data_at;
                            let room = last.size as usize + size as usize <= PCM_BYTES;
                            if follows && room {
                                last.size += size;
                            }
                            follows && room
                        });
                    if !joined {
                        if out.len() >= MAX_SAMPLES {
                            return Err(Refused::TooLong);
                        }
                        out.push(Sample {
                            offset: data_at as usize,
                            size,
                            at,
                            // Not a "non-sync sample".
                            key: sample_flags & 0x0001_0000 == 0,
                        });
                    }
                    data_at += u64::from(size);
                    time += i128::from(duration);
                }
            }
        }
    }
    Ok(())
}
