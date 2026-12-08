//! What a film's or a sound's container says, once it was read and
//! believed: its tracks, their codecs and where every sample is, with its
//! time. Made by [`super::mp4`], [`super::mkv`], [`super::ogg`],
//! [`super::wav`], [`super::flac`] and [`super::mpa`] from anyone's file;
//! nothing here is taken from the file without having been held to the
//! bounds below.

pub use schatter_video::FilmCodec;

/// The most samples a track may have: two and a half hours of pictures
/// at 60 a second, more than a file the player takes holds honestly.
pub const MAX_SAMPLES: usize = 1 << 19;
/// The longest film: four hours. A time beyond it in a table is refused.
pub const MAX_DURATION_US: i64 = 4 * 3600 * 1_000_000;
/// The largest sample. (A picture is held to the video crate's 4 MiB.)
pub const MAX_SAMPLE_BYTES: usize = 4 << 20;
/// Sound without packets of its own (PCM) is cut into samples of at most
/// this many bytes, and a quarter of a second.
pub const PCM_BYTES: usize = 64 << 10;
/// The largest headers of a codec kept (Vorbis' setup, a codec's private
/// data in Matroska).
pub const MAX_PRIVATE: usize = 256 << 10;
/// The largest side a container may say a picture has.
pub const MAX_SIDE: u32 = 4096;

/// Why a file is not played.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Its picture or sound is in a format this program has no decoder for:
    /// its name, as people know it (VP9, HEVC, …).
    Format(String),
    /// Longer than [`MAX_DURATION_US`], or more samples than [`MAX_SAMPLES`].
    TooLong,
    /// Its pictures are larger than are decoded here.
    TooLarge,
    /// It does not read as what it says it is.
    Damaged(String),
}

impl Refused {
    pub fn damaged(why: impl Into<String>) -> Self {
        Refused::Damaged(why.into())
    }
}

/// Short for the readers' results.
pub type Read<T> = Result<T, Refused>;

/// One sample: where its bytes are in the file, and when it is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    pub offset: usize,
    pub size: u32,
    /// When it is shown (pictures) or begins (sound), in microseconds from
    /// the start of the film. Within 0..=[`MAX_DURATION_US`].
    pub at: i64,
    /// A picture to start from.
    pub key: bool,
}

/// The picture's track.
#[derive(Debug, Clone)]
pub struct Video {
    /// H.264 (with its `avcC` record), VP8, VP9 or AV1 (with its `av1C`).
    pub codec: FilmCodec,
    /// The picture's size as the container says it is shown, already
    /// turned by `turn`: for laying out, before a picture came.
    pub width: u32,
    pub height: u32,
    /// Quarter turns clockwise to show it upright (a phone held upright).
    pub turn: u8,
    /// In the order they are decoded.
    pub samples: Vec<Sample>,
}

/// The sound's codec.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sound {
    /// AAC, with its AudioSpecificConfig.
    Aac(Vec<u8>),
    Mp3,
    /// Opus, of one or two channels, with how many samples (at 48 kHz) at
    /// its start are not to be played.
    Opus {
        channels: u8,
        skip: u32,
    },
    /// Vorbis: its identification header, then its setup header.
    Vorbis(Vec<u8>),
    /// FLAC: its STREAMINFO block (34 bytes).
    Flac(Vec<u8>),
    /// Samples as they are, interleaved.
    Pcm(Pcm),
}

/// How PCM's samples are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pcm {
    /// 8, 16, 24 or 32 (whole numbers), 32 or 64 (floats).
    pub bits: u8,
    pub float: bool,
    pub big_endian: bool,
    /// Eight bits without a sign (WAV's), centred on 128.
    pub unsigned: bool,
    /// 1 to 8.
    pub channels: u8,
}

impl Pcm {
    /// PCM as this program plays it, or the reason it does not.
    pub fn new(bits: u32, float: bool, big_endian: bool, channels: u32) -> Read<Pcm> {
        let fits = if float {
            matches!(bits, 32 | 64)
        } else {
            matches!(bits, 8 | 16 | 24 | 32)
        };
        if !fits {
            return Err(Refused::Format(format!("PCM of {bits} bits")));
        }
        if !(1..=8).contains(&channels) {
            return Err(Refused::Format(format!("PCM of {channels} channels")));
        }
        Ok(Pcm {
            bits: bits as u8,
            float,
            big_endian,
            unsigned: bits == 8,
            channels: channels as u8,
        })
    }

    /// The bytes of one frame (a sample of every channel).
    pub fn frame_bytes(&self) -> usize {
        usize::from(self.bits / 8) * usize::from(self.channels)
    }
}

/// AV1 with its `av1C` record (MP4's box, Matroska's CodecPrivate), or why
/// it is not played: the professional profile (12 bits, 4:2:2), which the
/// decoder does not do, is named. Whether the sequence headers in it are
/// within the bounds is the decoder's to read (`schatter_video`). An empty
/// record (ffmpeg writes one in fragments) leaves the sequence header to
/// the samples.
pub fn av1(record: &[u8]) -> Read<FilmCodec> {
    if record.is_empty() {
        return Ok(FilmCodec::Av1(Vec::new()));
    }
    let [0x81, profile_level, depth, _, ..] = record else {
        return Err(Refused::damaged("AV1 without its av1C record"));
    };
    if profile_level >> 5 > 1 || depth & 0x20 != 0 {
        return Err(Refused::Format("AV1 of the professional profile".into()));
    }
    if record.len() > MAX_PRIVATE {
        return Err(Refused::damaged("an av1C record is too large"));
    }
    Ok(FilmCodec::Av1(record.to_vec()))
}

/// `frames` frames of PCM at `rate` from `offset` in the file, cut into
/// samples of at most [`PCM_BYTES`], the first beginning at `start` µs.
/// `Err` past [`MAX_SAMPLES`] or the longest film.
pub fn pcm_samples(
    out: &mut Vec<Sample>,
    offset: usize,
    frames: u64,
    frame_bytes: usize,
    rate: u32,
    start: i64,
) -> Read<()> {
    let per = (PCM_BYTES / frame_bytes.max(1))
        .min(rate as usize / 4)
        .max(1) as u64;
    let mut done = 0u64;
    while done < frames {
        if out.len() >= MAX_SAMPLES {
            return Err(Refused::TooLong);
        }
        let n = per.min(frames - done);
        // An edit may begin the track before the film does; no sample is
        // shown before it.
        let at = start
            .saturating_add(micros(i128::from(done), u64::from(rate))?)
            .max(0);
        if at > MAX_DURATION_US {
            return Err(Refused::TooLong);
        }
        out.push(Sample {
            offset: offset + (done as usize) * frame_bytes,
            size: (n as usize * frame_bytes) as u32,
            at,
            key: true,
        });
        done += n;
    }
    Ok(())
}

/// The sound's track.
#[derive(Debug, Clone)]
pub struct Audio {
    pub sound: Sound,
    /// What the container says; the decoder's own word wins.
    pub rate: u32,
    pub channels: u8,
    pub samples: Vec<Sample>,
}

/// A film, read.
#[derive(Debug, Clone)]
pub struct Index {
    pub video: Option<Video>,
    /// Why its pictures are not played, where it has some that are not: a
    /// film is refused for it, a sound plays without them.
    pub video_refused: Option<Refused>,
    pub audio: Option<Audio>,
    /// The sound's format, where it has one that is not played: the film
    /// is shown without it, and says so.
    pub mute_because: Option<String>,
    /// From the first sample to the end of the last, in microseconds.
    pub duration: i64,
}

impl Index {
    /// What the readers found, held together: a sound it does not decode
    /// leaves the film silent; nothing playable at all refuses it.
    pub fn of(
        video: Option<Read<Video>>,
        audio: Option<Read<Audio>>,
        duration_hint: i64,
    ) -> Read<Index> {
        let (video, video_refused) = match video {
            Some(Ok(v)) => (Some(v), None),
            Some(Err(e)) => (None, Some(e)),
            None => (None, None),
        };
        let (audio, mute_because) = match audio {
            Some(Ok(a)) if !a.samples.is_empty() => (Some(a), None),
            Some(Err(Refused::Format(name))) => (None, Some(name)),
            Some(Err(e)) if video.is_none() => return Err(video_refused.unwrap_or(e)),
            _ => (None, None),
        };
        let video = video.filter(|v| !v.samples.is_empty());
        if video.is_none() && audio.is_none() {
            return Err(match (video_refused, mute_because) {
                (Some(e), _) => e,
                (None, Some(name)) => Refused::Format(name),
                (None, None) => Refused::damaged("nothing in it plays"),
            });
        }
        let last = |samples: &[Sample]| samples.iter().map(|s| s.at).max().unwrap_or(0);
        let ends = video
            .as_ref()
            .map(|v| last(&v.samples))
            .into_iter()
            .chain(audio.as_ref().map(|a| last(&a.samples)))
            .max()
            .unwrap_or(0);
        // The container's word for how long it is counts only as far as
        // the samples reach (plus a little for the last one's length).
        let duration = duration_hint.clamp(ends, ends.saturating_add(1_000_000));
        if duration > MAX_DURATION_US {
            return Err(Refused::TooLong);
        }
        Ok(Index {
            video,
            video_refused,
            audio,
            mute_because,
            duration,
        })
    }

    /// As a film: refused where its pictures are of a format not played.
    pub fn film(data: &mut Vec<u8>) -> Read<Index> {
        let index = read(data)?;
        match index.video_refused {
            Some(e) => Err(e),
            None => Ok(index),
        }
    }

    /// As a sound: its pictures, if any, left out.
    pub fn sound(data: &mut Vec<u8>) -> Read<Index> {
        let mut index = read(data)?;
        index.video = None;
        index.video_refused = None;
        if index.audio.is_none() {
            return Err(match index.mute_because.take() {
                Some(name) => Refused::Format(name),
                None => Refused::damaged("no sound in it"),
            });
        }
        Ok(index)
    }
}

/// `value` units of `1 / scale` seconds in microseconds, if that is within
/// the longest film (either way).
pub fn micros(value: i128, scale: u64) -> Read<i64> {
    if scale == 0 {
        return Err(Refused::damaged("a time scale of zero"));
    }
    let us = value
        .checked_mul(1_000_000)
        .map(|v| v / i128::from(scale))
        .ok_or(Refused::TooLong)?;
    if us.abs() > i128::from(MAX_DURATION_US) {
        return Err(Refused::TooLong);
    }
    Ok(us as i64)
}

/// Reads the film or sound in `data`, whichever of the containers it is
/// in. An Ogg file is made smaller in place: its pages are taken out, and
/// its packets lie one after another where the samples say.
pub fn read(data: &mut Vec<u8>) -> Read<Index> {
    use super::{flac, mkv, mp4, mpa, ogg, wav};
    if mp4::looks_like(data) {
        mp4::read(data)
    } else if mkv::looks_like(data) {
        mkv::read(data)
    } else if ogg::looks_like(data) {
        ogg::read(data)
    } else if wav::looks_like(data) {
        wav::read(data)
    } else if flac::looks_like(data) {
        flac::read(data)
    } else if mpa::looks_like(data) {
        mpa::read(data)
    } else {
        Err(Refused::damaged(
            "neither a film nor a sound this program reads",
        ))
    }
}

/// Where the first byte after the ID3v2 tags at the start of `data` lies
/// (0 where there are none), as far as the file goes.
pub fn after_id3(data: &[u8]) -> usize {
    let mut at = 0usize;
    // A file may carry a few, one after another.
    for _ in 0..4 {
        let Some(head) = data.get(at..at + 10) else {
            break;
        };
        if &head[..3] != b"ID3" || head[6..10].iter().any(|b| b & 0x80 != 0) {
            break;
        }
        let size = head[6..10]
            .iter()
            .fold(0usize, |v, &b| (v << 7) | usize::from(b));
        let footer = if head[5] & 0x10 != 0 { 10 } else { 0 };
        at = (at + 10 + size + footer).min(data.len());
    }
    at
}

/// Whether `len` bytes from `offset` lie within a file of `file` bytes.
pub fn within(offset: u64, len: u64, file: usize) -> bool {
    offset
        .checked_add(len)
        .is_some_and(|end| end <= file as u64)
}
