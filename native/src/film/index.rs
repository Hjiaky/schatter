//! What a film's container says, once it was read and believed: its
//! tracks, their codecs and where every sample is, with its time. Made by
//! [`super::mp4`] and [`super::mkv`] from anyone's file; nothing here is
//! taken from the file without having been held to the bounds below.

/// The most samples a track may have: two and a half hours of pictures
/// at 60 a second, more than a file the player takes holds honestly.
pub const MAX_SAMPLES: usize = 1 << 19;
/// The longest film: four hours. A time beyond it in a table is refused.
pub const MAX_DURATION_US: i64 = 4 * 3600 * 1_000_000;
/// The largest sample. (A picture is held to the video crate's 4 MiB.)
pub const MAX_SAMPLE_BYTES: usize = 4 << 20;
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
    /// The `avcC` record: H.264 is the one picture format decoded.
    pub avcc: Vec<u8>,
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
    pub audio: Option<Audio>,
    /// The sound's format, where it has one that is not played: the film
    /// is shown without it, and says so.
    pub mute_because: Option<String>,
    /// From the first sample to the end of the last, in microseconds.
    pub duration: i64,
}

impl Index {
    /// What the readers found, held together: a picture this program does
    /// not decode refuses the film, a sound it does not decode leaves it
    /// silent; nothing playable at all refuses it.
    pub fn of(
        video: Option<Read<Video>>,
        audio: Option<Read<Audio>>,
        duration_hint: i64,
    ) -> Read<Index> {
        let video = video.transpose()?;
        let (audio, mute_because) = match audio {
            Some(Ok(a)) if !a.samples.is_empty() => (Some(a), None),
            Some(Err(Refused::Format(name))) => (None, Some(name)),
            Some(Err(e)) if video.is_none() => return Err(e),
            _ => (None, None),
        };
        let video = video.filter(|v| !v.samples.is_empty());
        if video.is_none() && audio.is_none() {
            return Err(match mute_because {
                Some(name) => Refused::Format(name),
                None => Refused::damaged("nothing in it plays"),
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
            audio,
            mute_because,
            duration,
        })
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

/// Whether `len` bytes from `offset` lie within a file of `file` bytes.
pub fn within(offset: u64, len: u64, file: usize) -> bool {
    offset
        .checked_add(len)
        .is_some_and(|end| end <= file as u64)
}
