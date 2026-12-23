//! Films and sounds as people attach them (made by ffmpeg, `tests/films`),
//! and the same cut short, lying about their sizes, larger than taken,
//! empty and damaged at random: each plays, or is refused with a reason,
//! and nothing panics, hangs or grows.

use super::index::{FilmCodec, Index, MAX_SAMPLES, Refused, Sound};
use super::*;

fn film(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/films")
        .join(name);
    std::fs::read(path).unwrap()
}

/// Reads a film as the player does; the bytes as they are then (an Ogg's
/// pages taken out).
fn read_with(data: &[u8]) -> Result<(Index, Vec<u8>), Refused> {
    let mut data = data.to_vec();
    let index = Index::film(&mut data)?;
    Ok((index, data))
}

fn read(data: &[u8]) -> Result<Index, Refused> {
    read_with(data).map(|(i, _)| i)
}

/// What playing a film through gives, without a window or a sound card.
#[derive(Debug, Default)]
struct Played {
    pictures: Vec<i64>,
    size: (u32, u32),
    first_luma: Vec<u8>,
    sound_frames: usize,
    /// The sound, left channel, at 48 kHz.
    left: Vec<f32>,
}

fn play_index(index: &Index, data: &[u8]) -> Result<Played, Refused> {
    let mut out = Played::default();
    if let Some(v) = &index.video {
        let mut d = FilmDecoder::new(&v.codec, FIT).map_err(Refused::Damaged)?;
        let take = |p: FilmPicture, out: &mut Played| {
            let p = turned(p, v.turn);
            out.size = (p.width, p.height);
            out.pictures.push(p.at);
            out.first_luma.push(p.rgba[0]);
        };
        for s in &v.samples {
            let bytes = &data[s.offset..s.offset + s.size as usize];
            if let Ok(Some(p)) = d.decode(bytes, s.at, s.key) {
                take(p, &mut out);
            }
        }
        for p in d.flush() {
            take(p, &mut out);
        }
    }
    if let Some(a) = &index.audio {
        let mut d = audio::SoundDecoder::new(a)?;
        let mut pcm = Vec::new();
        for s in &a.samples {
            d.decode(&data[s.offset..s.offset + s.size as usize], &mut pcm);
        }
        out.sound_frames = pcm.len() / 2;
        out.left = pcm.iter().step_by(2).copied().collect();
    }
    Ok(out)
}

fn play_through(data: &[u8]) -> Result<Played, Refused> {
    let (index, data) = read_with(data)?;
    play_index(&index, &data)
}

/// A sound played through as the player reads it.
fn hear(data: &[u8]) -> Result<(Index, Played), Refused> {
    let mut data = data.to_vec();
    let index = Index::sound(&mut data)?;
    let played = play_index(&index, &data)?;
    Ok((index, played))
}

/// How often a sound goes from below nothing to above, a second, in the
/// middle of it (an encoder's delay at the start is near silence, not the
/// tone).
fn pitch(left: &[f32]) -> f32 {
    let middle = &left[left.len() / 10..left.len() * 9 / 10];
    let ups = middle
        .windows(2)
        .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
        .count();
    ups as f32 * 48_000.0 / middle.len().max(1) as f32
}

#[test]
fn films_as_people_attach_them_play() {
    for (name, sound) in [
        ("h264-aac.mp4", "aac"),
        ("h264-opus.mkv", "opus"),
        ("h264-mp3.mov", "mp3"),
        ("turned.mp4", "aac"),
    ] {
        let data = film(name);
        let index = read(&data).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let a = index.audio.as_ref().unwrap();
        match (sound, &a.sound) {
            ("aac", Sound::Aac(_)) | ("mp3", Sound::Mp3) | ("opus", Sound::Opus { .. }) => {}
            other => panic!("{name}: {other:?}"),
        }
        assert!(
            (1_900_000..=2_200_000).contains(&index.duration),
            "{name}: {}",
            index.duration
        );
        let played = play_through(&data).unwrap();
        // Two seconds at 25 a second, in the order they are shown, each a
        // little brighter than the one before.
        assert_eq!(played.pictures.len(), 50, "{name}");
        assert!(
            played.pictures.windows(2).all(|w| w[0] < w[1]),
            "{name}: {:?}",
            played.pictures
        );
        assert!(
            played.pictures[0] < 50_000,
            "{name}: starts at {}",
            played.pictures[0]
        );
        let luma = &played.first_luma;
        assert!(
            luma.windows(2).filter(|w| w[0] <= w[1]).count() >= 45,
            "{name}: {luma:?}"
        );
        // About two seconds of sound at 48 kHz.
        assert!(
            (88_000..=100_000).contains(&played.sound_frames),
            "{name}: {} frames of sound",
            played.sound_frames
        );
    }
}

#[test]
fn a_film_turned_on_its_side_is_shown_upright() {
    let index = read(&film("turned.mp4")).unwrap();
    let v = index.video.unwrap();
    assert_eq!(v.turn % 2, 1);
    assert_eq!((v.width, v.height), (64, 96));
    let played = play_through(&film("turned.mp4")).unwrap();
    assert_eq!(played.size, (64, 96));
    let plain = read(&film("h264-aac.mp4")).unwrap().video.unwrap();
    assert_eq!((plain.width, plain.height, plain.turn), (96, 64, 0));
}

#[test]
fn what_is_not_played_says_what_it_is() {
    let cases = [
        ("hevc.mp4", "HEVC"),
        ("av1-12bit.mkv", "AV1 of the professional profile"),
    ];
    for (name, format) in cases {
        match read(&film(name)) {
            Err(Refused::Format(f)) => assert_eq!(f, format, "{name}"),
            other => panic!("{name}: {other:?}"),
        }
    }
    // A sound that is not played leaves the pictures without it.
    let index = read(&film("h264-ac3.mp4")).unwrap();
    assert!(index.video.is_some() && index.audio.is_none());
    assert_eq!(index.mute_because.as_deref(), Some("AC-3"));
    // A film of sound alone is played as a sound.
    let index = read(&film("sound-only.mp4")).unwrap();
    assert!(index.video.is_none() && index.audio.is_some());
    // A sound whose file has pictures not played is played as a sound.
    let mut data = film("h264-ac3.mp4");
    assert!(matches!(Index::sound(&mut data), Err(Refused::Format(f)) if f == "AC-3"));
}

#[test]
fn films_of_the_other_formats_play() {
    // Name, pictures, seconds of sound, the sound's kind.
    for (name, pictures, seconds, sound) in [
        ("vp8-vorbis.webm", 50, 2.0, "vorbis"),
        ("vp9-opus.webm", 50, 2.0, "opus"),
        ("vp9-opus.mp4", 50, 2.0, "opus"),
        ("av1-opus.webm", 50, 2.0, "opus"),
        ("av1-opus.mp4", 50, 2.0, "opus"),
        ("av1-fragmented.mp4", 50, 2.0, "opus"),
        ("av1.mp4", 50, 0.0, ""),
        ("av1-10bit.mkv", 50, 0.0, ""),
        ("av1-444.mkv", 50, 0.0, ""),
        ("fragmented-aac.mp4", 50, 2.0, "aac"),
        ("fragments.mp4", 0, 0.0, ""),
        ("h264-flac.mkv", 50, 2.0, "flac"),
        ("h264-pcm.mov", 25, 1.0, "pcm"),
    ] {
        let data = film(name);
        let index = read(&data).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        match (sound, index.audio.as_ref().map(|a| &a.sound)) {
            ("vorbis", Some(Sound::Vorbis(_)))
            | ("opus", Some(Sound::Opus { .. }))
            | ("aac", Some(Sound::Aac(_)))
            | ("flac", Some(Sound::Flac(_)))
            | ("pcm", Some(Sound::Pcm(_)))
            | ("", None) => {}
            other => panic!("{name}: {other:?}"),
        }
        let played = play_through(&data).unwrap();
        if pictures > 0 {
            assert_eq!(played.pictures.len(), pictures, "{name}");
            assert_eq!(played.size, (96, 64), "{name}");
            // In the order they are shown, each a little brighter.
            assert!(
                played.pictures.windows(2).all(|w| w[0] < w[1]),
                "{name}: {:?}",
                played.pictures
            );
            let luma = &played.first_luma;
            assert!(
                luma.windows(2).filter(|w| w[0] <= w[1]).count() >= pictures * 9 / 10,
                "{name}: {luma:?}"
            );
        } else {
            assert!(!played.pictures.is_empty(), "{name}");
        }
        let want = (seconds * 48_000.0) as usize;
        assert!(
            played.sound_frames.abs_diff(want) <= 6_000,
            "{name}: {} frames of sound, not {want}",
            played.sound_frames
        );
        if seconds > 0.0 {
            let hz = pitch(&played.left);
            assert!((400.0..=480.0).contains(&hz), "{name}: {hz} Hz");
        }
    }
}

#[test]
fn sounds_of_every_kind_play_as_they_are() {
    for (name, seconds) in [
        ("tone.ogg", 2.0),
        ("tone.opus", 2.0),
        ("tone.flac", 2.0),
        ("tone-flac.oga", 2.0),
        ("tone.wav", 1.0),
        ("tone24.wav", 0.5),
        ("tonef32.wav", 0.5),
        ("tone.mp3", 2.0),
        ("tone.aac", 2.0),
        ("tone.m4a", 2.0),
        ("sound-only.mp4", 2.0),
        ("h264-opus.mkv", 2.0),
    ] {
        let (index, played) = hear(&film(name)).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert!(index.video.is_none(), "{name}");
        let us = (seconds * 1e6) as i64;
        assert!(
            index.duration.abs_diff(us) <= 150_000,
            "{name}: lasts {} µs",
            index.duration
        );
        let want = (seconds * 48_000.0) as usize;
        assert!(
            // An encoder's delay and padding: two frames of AAC at most.
            played.sound_frames.abs_diff(want) <= 6_000,
            "{name}: {} frames, not {want}",
            played.sound_frames
        );
        let hz = pitch(&played.left);
        assert!((420.0..=460.0).contains(&hz), "{name}: {hz} Hz");
        let peak = played.left.iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!((0.05..=1.0).contains(&peak), "{name}: peak {peak}");
    }
}

#[test]
fn an_ogg_is_made_smaller_in_place_and_points_into_itself() {
    let data = film("tone.ogg");
    let (index, kept) = {
        let mut d = data.clone();
        let index = Index::sound(&mut d).unwrap();
        (index, d)
    };
    assert!(kept.len() < data.len());
    let a = index.audio.unwrap();
    assert!(
        a.samples
            .iter()
            .all(|s| s.offset + s.size as usize <= kept.len())
    );
    // In the order they are played, the first at the start.
    assert!(a.samples.windows(2).all(|w| w[0].at <= w[1].at));
    assert_eq!(a.samples[0].at, 0);
}

#[test]
fn an_empty_file_and_one_cut_anywhere_are_refused_or_play_what_is_there() {
    assert!(read(&[]).is_err());
    assert!(mp4::read(&[]).is_err());
    assert!(mkv::read(&[]).is_err());
    assert!(ogg::read(&mut Vec::new()).is_err());
    assert!(wav::read(&[]).is_err());
    assert!(flac::read(&[]).is_err());
    assert!(mpa::read(&[]).is_err());
    assert!(Index::sound(&mut Vec::new()).is_err());
    for name in [
        "h264-aac.mp4",
        "h264-opus.mkv",
        "h264-mp3.mov",
        "vp8-vorbis.webm",
        "vp9-opus.mp4",
        "av1-opus.webm",
        "av1-fragmented.mp4",
        "fragmented-aac.mp4",
        "h264-flac.mkv",
        "h264-pcm.mov",
    ] {
        let data = film(name);
        for cut in (0..data.len()).step_by(97) {
            let _ = play_through(&data[..cut]);
        }
    }
    for name in SOUNDS {
        let data = film(name);
        for cut in (0..data.len()).step_by(61) {
            let _ = hear(&data[..cut]);
        }
        // A sound cut short plays what is there (a small Ogg's headers
        // take most of its first half); an MP4 whose index stands at its
        // end has none left.
        if name.ends_with(".m4a") {
            continue;
        }
        let (_, part) =
            hear(&data[..data.len() * 7 / 8]).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert!(part.sound_frames > 0, "{name}");
    }
}

/// A small generator of numbers, the same every run.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

const SOUNDS: [&str; 9] = [
    "tone.ogg",
    "tone.opus",
    "tone.flac",
    "tone-flac.oga",
    "tone.wav",
    "tone24.wav",
    "tone.mp3",
    "tone.aac",
    "tone.m4a",
];

#[test]
fn films_damaged_at_random_never_panic() {
    let mut dice = Dice(0x5eed_f11e);
    for name in [
        "h264-aac.mp4",
        "h264-opus.mkv",
        "h264-mp3.mov",
        "vp9-opus.webm",
        "vp8-vorbis.webm",
        "vp9-opus.mp4",
        "av1-opus.webm",
        "av1-opus.mp4",
        "av1-10bit.mkv",
        "av1-444.mkv",
        "fragmented-aac.mp4",
        "h264-flac.mkv",
        "h264-pcm.mov",
    ]
    .into_iter()
    .chain(SOUNDS)
    {
        let data = film(name);
        // More rounds by hand: FILM_FUZZ_ROUNDS=5000 cargo test --release …
        let rounds = std::env::var("FILM_FUZZ_ROUNDS")
            .ok()
            .and_then(|r| r.parse().ok())
            .unwrap_or(100);
        for _ in 0..rounds {
            let mut bad = data.clone();
            let hits = 1 + dice.next() % 12;
            for _ in 0..hits {
                let at = (dice.next() % bad.len() as u64) as usize;
                bad[at] = match dice.next() % 4 {
                    0 => 0,
                    1 => 0xff,
                    _ => dice.next() as u8,
                };
            }
            let started = std::time::Instant::now();
            let _ = play_through(&bad);
            let _ = hear(&bad);
            assert!(started.elapsed() < std::time::Duration::from_secs(10));
        }
    }
}

/// Finds a box by its type in an MP4 and gives where its size stands.
fn box_at(data: &[u8], kind: &[u8; 4]) -> usize {
    // Not a brand of the `ftyp` that bears the same name.
    let from = data.windows(4).position(|w| w == b"moov").unwrap();
    from + data[from..].windows(4).position(|w| w == kind).unwrap() - 4
}

#[test]
fn an_mp4_that_lies_about_its_sizes_is_refused() {
    let data = film("h264-aac.mp4");
    // A box larger than the file.
    let mut bad = data.clone();
    let moov = box_at(&bad, b"moov");
    bad[moov..moov + 4].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(read(&bad).is_err());
    // A count of samples beyond what any table holds.
    let mut bad = data.clone();
    let stsz = box_at(&bad, b"stsz");
    bad[stsz + 16..stsz + 20].copy_from_slice(&(MAX_SAMPLES as u32 + 1).to_be_bytes());
    assert!(matches!(
        read(&bad),
        Err(Refused::TooLong | Refused::Damaged(_))
    ));
    // A chunk that lies outside the file.
    let mut bad = data.clone();
    let stco = box_at(&bad, b"stco");
    bad[stco + 16..stco + 20].copy_from_slice(&0x7fff_0000u32.to_be_bytes());
    assert!(read(&bad).is_err());
    // A picture far larger than is taken.
    let mut bad = data.clone();
    let avc1 = box_at(&bad, b"avc1");
    bad[avc1 + 32..avc1 + 34].copy_from_slice(&60_000u16.to_be_bytes());
    assert!(matches!(read(&bad), Err(Refused::TooLarge)));
    // Times that would last longer than any film.
    let mut bad = data.clone();
    let stts = box_at(&bad, b"stts");
    bad[stts + 20..stts + 24].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(read(&bad).is_err());
    // A time scale of nothing.
    let mut bad = data;
    let mdhd = box_at(&bad, b"mdhd");
    bad[mdhd + 20..mdhd + 24].copy_from_slice(&0u32.to_be_bytes());
    assert!(read(&bad).is_err());
}

/// EBML: an element of `id` (its bytes as written) holding `body`.
fn ebml(id: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.push(0x01);
    out.extend_from_slice(&(body.len() as u64).to_be_bytes()[1..]);
    out.extend_from_slice(body);
    out
}

#[test]
fn a_matroska_that_lies_is_refused() {
    let header = ebml(&[0x1a, 0x45, 0xdf, 0xa3], &ebml(&[0x42, 0x82], b"webm"));
    // A segment that says it is larger than the file.
    let mut bad = header.clone();
    bad.extend_from_slice(&[0x18, 0x53, 0x80, 0x67, 0x01, 0, 0, 0, 0, 0, 0xff, 0xff]);
    assert!(read(&bad).is_err());
    // A track of 70 000 pixels a side.
    let video = ebml(
        &[0xe0],
        &[ebml(&[0xb0], &[0x01, 0x11, 0x70]), ebml(&[0xba], &[0x10])].concat(),
    );
    let entry = [
        ebml(&[0xd7], &[1]),
        ebml(&[0x83], &[1]),
        ebml(&[0x86], b"V_MPEG4/ISO/AVC"),
        ebml(&[0x63, 0xa2], &[1, 66, 0, 30, 0xff, 0xe0, 0]),
        video,
    ]
    .concat();
    let tracks = ebml(&[0x16, 0x54, 0xae, 0x6b], &ebml(&[0xae], &entry));
    // A block, laced, whose sizes reach beyond it.
    let block = [0x81, 0, 0, 0x82 | 0x80, 3, 200, 200, 200, 1, 2, 3];
    let cluster = ebml(
        &[0x1f, 0x43, 0xb6, 0x75],
        &[ebml(&[0xe7], &[0]), ebml(&[0xa3], &block)].concat(),
    );
    let mut file = header.clone();
    file.extend(ebml(
        &[0x18, 0x53, 0x80, 0x67],
        &[tracks.clone(), cluster].concat(),
    ));
    assert!(read(&file).is_err());
    // The same track with a block that reads: its size is refused.
    let block = [0x81, 0, 0, 0x80, 0, 0, 0, 1, 0x65];
    let cluster = ebml(
        &[0x1f, 0x43, 0xb6, 0x75],
        &[ebml(&[0xe7], &[0]), ebml(&[0xa3], &block)].concat(),
    );
    let mut file = header;
    file.extend(ebml(&[0x18, 0x53, 0x80, 0x67], &[tracks, cluster].concat()));
    assert!(matches!(read(&file), Err(Refused::TooLarge)));
}

#[test]
fn a_matroska_without_an_end_is_read_as_far_as_it_goes() {
    // Segment and clusters of unknown size, as a recording that was never
    // finished leaves them.
    let data = film("h264-opus.mkv");
    let full = read(&data).unwrap();
    let segment = data
        .windows(4)
        .position(|w| w == [0x18, 0x53, 0x80, 0x67])
        .unwrap()
        + 4;
    let mut open = data.clone();
    let len = 1 + open[segment].leading_zeros() as usize;
    open[segment] = 0xff >> (len - 1) | (0x80 >> (len - 1));
    for b in &mut open[segment + 1..segment + len] {
        *b = 0xff;
    }
    let again = read(&open).unwrap();
    assert_eq!(
        again.video.unwrap().samples.len(),
        full.video.unwrap().samples.len()
    );
}

#[test]
fn a_picture_turns_each_way() {
    // Two pixels side by side: red, then green.
    let p = FilmPicture {
        at: 0,
        width: 2,
        height: 1,
        rgba: vec![255, 0, 0, 255, 0, 255, 0, 255],
    };
    let once = turned(p.clone(), 1);
    assert_eq!((once.width, once.height), (1, 2));
    assert_eq!(&once.rgba[..4], &[255, 0, 0, 255]);
    let twice = turned(p.clone(), 2);
    assert_eq!(&twice.rgba[..4], &[0, 255, 0, 255]);
    let thrice = turned(p.clone(), 3);
    assert_eq!(&thrice.rgba[..4], &[0, 255, 0, 255]);
    assert_eq!(turned(p.clone(), 4), p);
}

#[test]
fn times_are_written_as_a_browser_writes_them() {
    assert_eq!(clock(0), "0:00");
    assert_eq!(clock(7_400_000), "0:07");
    assert_eq!(clock(754_000_000), "12:34");
    assert_eq!(clock(3_723_000_000), "1:02:03");
    assert_eq!(clock(-5), "0:00");
}

/// The player itself, on its thread, with a mixer nobody drains: the
/// pictures follow the wall clock, and pause, seek and the end are said.
#[test]
fn the_player_plays_pauses_seeks_and_ends() {
    let player = Player::default();
    let mixer = Mixer::new();
    let look = |p: &Player| p.look().map(|l| l.phase);
    let until = |p: &Player, what: &str, ok: &dyn Fn(&Player) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !ok(p) {
            assert!(Instant::now() < deadline, "never: {what} ({:?})", p.look());
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    player
        .start(
            "m:h".into(),
            Media::Film(film("h264-aac.mp4")),
            mixer.clone(),
            false,
        )
        .unwrap();
    until(&player, "playing", &|p| look(p) == Some(Phase::Playing));
    let l = player.look().unwrap();
    assert_eq!(l.size, Some((96, 64)));
    until(&player, "pictures", &|p| p.shown() >= 5);
    player.toggle();
    until(&player, "paused", &|p| look(p) == Some(Phase::Paused));
    let shown = player.shown();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(player.shown(), shown, "pictures move while paused");
    // A seek while paused shows the picture of that place.
    player.seek_to(0.5);
    until(&player, "the picture sought", &|p| p.shown() > shown);
    assert_eq!(look(&player), Some(Phase::Paused));
    player.toggle();
    until(&player, "the end", &|p| look(p) == Some(Phase::Ended));
    // Played again from the start.
    player.toggle();
    until(&player, "again", &|p| look(p) == Some(Phase::Playing));
    // Another file replaces it; a damaged one says so and ends.
    player.stop();
    until(&player, "stopped", &|p| !p.busy());
    assert!(player.look().is_none());
    player
        .start(
            "m:x".into(),
            Media::Film(b"not a film at all".to_vec()),
            mixer.clone(),
            false,
        )
        .unwrap();
    until(&player, "failed", &|p| {
        matches!(look(p), Some(Phase::Failed(_)))
    });
    until(&player, "its thread gone", &|p| !p.busy());
    // A sound of the chat, with its clock.
    player
        .start(
            "m:s".into(),
            Media::Sound(film("tone.wav")),
            mixer.clone(),
            false,
        )
        .unwrap();
    until(&player, "sounding", &|p| look(p) == Some(Phase::Playing));
    assert_eq!(player.look().unwrap().duration_us, 1_000_000);
    // Nobody drains the mixer here: the time follows the wall.
    until(&player, "the sound over", &|p| {
        look(p) == Some(Phase::Ended)
    });
    player.stop();
    until(&player, "stopped", &|p| !p.busy());
}

/// Where `kind` first stands in `data`, from `from`.
fn find_in(data: &[u8], from: usize, kind: &[u8]) -> usize {
    from + data[from..]
        .windows(kind.len())
        .position(|w| w == kind)
        .unwrap()
}

#[test]
fn mp4_fragments_that_lie_are_refused() {
    let data = film("fragmented-aac.mp4");
    assert!(read(&data).is_ok());
    let trun = find_in(&data, 0, b"trun");
    // A count of samples far beyond what the box holds.
    let mut bad = data.clone();
    bad[trun + 8..trun + 12].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(matches!(read(&bad), Err(Refused::TooLong)));
    // Data said to lie outside the file.
    let mut bad = data.clone();
    bad[trun + 12..trun + 16].copy_from_slice(&0x7fff_fff0u32.to_be_bytes());
    assert!(read(&bad).is_err());
    // A time that would last longer than any film.
    let mut bad = data.clone();
    let tfdt = find_in(&data, 0, b"tfdt");
    bad[tfdt + 5] = 1;
    bad[tfdt + 8..tfdt + 16].copy_from_slice(&u64::MAX.to_be_bytes()[..8]);
    let _ = play_through(&bad);
    // The fragments of another track than any read are not this one's.
    let mut bad = data;
    let tfhd = find_in(&bad, 0, b"tfhd");
    bad[tfhd + 8..tfhd + 12].copy_from_slice(&77u32.to_be_bytes());
    let _ = play_through(&bad);
}

/// Sets the checksum of the Ogg page at `at` to what its bytes make.
fn reseal(data: &mut [u8], at: usize) {
    let segments = usize::from(data[at + 26]);
    let body: usize = data[at + 27..at + 27 + segments]
        .iter()
        .map(|&b| usize::from(b))
        .sum();
    let end = at + 27 + segments + body;
    data[at + 22..at + 26].copy_from_slice(&[0; 4]);
    let c = ogg::crc(data[at..end].iter().copied());
    data[at + 22..at + 26].copy_from_slice(&c.to_le_bytes());
}

#[test]
fn an_ogg_that_lies_is_refused_or_plays_what_is_true() {
    let data = film("tone.ogg");
    let pages: Vec<usize> = (0..data.len() - 4)
        .filter(|&i| &data[i..i + 4] == b"OggS")
        .collect();
    assert!(pages.len() >= 3);
    // A granule position past four hours, its checksum made right.
    let mut bad = data.clone();
    let last = *pages.last().unwrap();
    bad[last + 6..last + 14].copy_from_slice(&(i64::MAX / 2).to_le_bytes());
    reseal(&mut bad, last);
    assert!(matches!(
        Index::sound(&mut bad.clone()),
        Err(Refused::TooLong)
    ));
    // The same without its checksum made right: the page is left out.
    let mut bad = data.clone();
    bad[last + 6] ^= 0x55;
    let (_, played) = hear(&bad).unwrap();
    assert!(played.sound_frames > 0);
    // Vorbis of no channels, and of nine.
    for channels in [0u8, 9] {
        let mut bad = data.clone();
        let ident = find_in(&data, 0, b"\x01vorbis");
        bad[ident + 11] = channels;
        reseal(&mut bad, pages[0]);
        assert!(hear(&bad).is_err(), "{channels} channels");
    }
    // A page whose lacing says more than the file holds: what is before it
    // plays.
    let mut bad = data.clone();
    bad[last + 26] = 255;
    let _ = hear(&bad);
    // A file of nothing but pages of no stream.
    assert!(hear(b"OggS\0\x02").is_err());
}

#[test]
fn a_wav_or_a_flac_that_lies_is_refused_or_plays_what_is_true() {
    let data = film("tone.wav");
    let fmt = find_in(&data, 0, b"fmt ");
    let datachunk = find_in(&data, 0, b"data");
    // A data chunk that says it is larger than the file: as far as it is.
    let mut bad = data.clone();
    bad[datachunk + 4..datachunk + 8].copy_from_slice(&u32::MAX.to_le_bytes());
    let (index, _) = hear(&bad).unwrap();
    assert!(index.duration.abs_diff(1_000_000) < 10_000);
    // No channels; frames not the size they say; a rate of one.
    let mut bad = data.clone();
    bad[fmt + 10..fmt + 12].copy_from_slice(&0u16.to_le_bytes());
    assert!(hear(&bad).is_err());
    let mut bad = data.clone();
    bad[fmt + 20..fmt + 22].copy_from_slice(&7u16.to_le_bytes());
    assert!(hear(&bad).is_err());
    let mut bad = data.clone();
    bad[fmt + 12..fmt + 16].copy_from_slice(&1u32.to_le_bytes());
    assert!(matches!(hear(&bad), Err(Refused::Format(_))));
    // A chunk that says it is larger than the file before the format.
    let mut bad = data;
    bad[fmt + 4..fmt + 8].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(hear(&bad).is_err());

    let data = film("tone.flac");
    let info = find_in(&data, 0, b"fLaC") + 8;
    // A largest block of nothing, a rate of nothing.
    let mut bad = data.clone();
    bad[info + 2..info + 4].copy_from_slice(&[0, 0]);
    assert!(hear(&bad).is_err());
    let mut bad = data.clone();
    bad[info + 10] = 0;
    bad[info + 11] = 0;
    bad[info + 12] &= 0x0f;
    assert!(hear(&bad).is_err());
    // Metadata that says it reaches beyond the file.
    let mut bad = data;
    bad[info - 3..info].copy_from_slice(&[0xff, 0xff, 0xff]);
    assert!(hear(&bad).is_err());
    // Bytes that are no frames after a header that is.
    assert!(mpa::read(&[0xff, 0xfb, 0x90, 0x00, 1, 2, 3]).is_err());
}

#[test]
fn a_vp8_keyframe_that_names_a_huge_picture_is_refused_before_it_is_made() {
    let data = film("vp8-vorbis.webm");
    let start = find_in(&data, 0, &[0x9d, 0x01, 0x2a]);
    let mut bad = data.clone();
    bad[start + 3..start + 7].copy_from_slice(&[0xff, 0x3f, 0xff, 0x3f]);
    let started = Instant::now();
    let played = play_through(&bad).unwrap();
    // Nothing of the first keyframe and what is built on it; from the
    // next keyframe (here 280 ms on), the rest.
    assert!(played.pictures.len() < 50);
    assert!(played.pictures.iter().all(|&at| at >= 200_000));
    assert!(started.elapsed() < Duration::from_secs(10));
}

/// A WAV of silence, mono, 16 bits.
fn silence(seconds: u32, rate: u32) -> Vec<u8> {
    let bytes = seconds * rate * 2;
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(36 + bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&bytes.to_le_bytes());
    out.resize(out.len() + bytes as usize, 0);
    out
}

/// A sound as large as the chat takes is played as it is read, not
/// decoded whole first: forty minutes start at once, and no more than two
/// seconds of it wait in the mixer.
#[test]
fn a_long_sound_plays_at_once_and_is_never_held_decoded() {
    let data = silence(40 * 60, 8_000);
    assert!(data.len() <= SOUND_BYTES);
    let player = Player::default();
    let mixer = Mixer::new();
    let started = Instant::now();
    player
        .start("m:long".into(), Media::Sound(data), mixer.clone(), false)
        .unwrap();
    while player.look().map(|l| l.phase) != Some(Phase::Playing) {
        assert!(started.elapsed() < Duration::from_secs(5), "never played");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(player.look().unwrap().duration_us, 40 * 60 * 1_000_000);
    std::thread::sleep(Duration::from_millis(300));
    let (queued, _) = mixer.track_state(0);
    assert!(queued <= 2 * 48_000 * 2, "{queued} waiting");
    // Far into it, at once.
    player.seek_to(0.9);
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        player.time().get().starts_with("36:"),
        "{}",
        player.time().get()
    );
    player.stop();
    while player.busy() {
        assert!(started.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Found by `fuzz-native` (`film_mp4`): a sound of raw samples whose edit
/// list begins the track before the film did put its first samples at a
/// time before zero, which the index promises none is at.
#[test]
fn an_edit_that_starts_a_sound_before_the_film_shows_no_sample_before_zero() {
    let data = include_bytes!("../../tests/findings/mp4-edit-before-start.mp4");
    let index = read(data).unwrap();
    let samples = index
        .video
        .iter()
        .flat_map(|v| &v.samples)
        .chain(index.audio.iter().flat_map(|a| &a.samples))
        .count();
    assert!(samples > 50);
    for s in index
        .video
        .iter()
        .flat_map(|v| &v.samples)
        .chain(index.audio.iter().flat_map(|a| &a.samples))
    {
        assert!((0..=super::index::MAX_DURATION_US).contains(&s.at), "{s:?}");
    }
}

/// A sound card that takes what the mixer plays, as fast as it plays it.
fn drain(
    mixer: Mixer,
    stop: Arc<std::sync::atomic::AtomicBool>,
) -> std::thread::JoinHandle<Vec<f32>> {
    std::thread::spawn(move || {
        let mut heard = Vec::new();
        let mut chunk = vec![0.0f32; 480 * 2];
        let start = Instant::now();
        let mut fed = Duration::ZERO;
        while !stop.load(Ordering::Relaxed) {
            mixer.mix(&mut chunk);
            heard.extend(chunk.iter().step_by(2).copied());
            fed += Duration::from_millis(10);
            if let Some(wait) = fed.checked_sub(start.elapsed()) {
                std::thread::sleep(wait);
            }
        }
        heard
    })
}

#[test]
fn a_sound_plays_faster_and_slower_with_its_pitch_kept() {
    let until = |p: &Player, what: &str, ok: &dyn Fn(&Player) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !ok(p) {
            assert!(Instant::now() < deadline, "never: {what} ({:?})", p.look());
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    for rate in [2.0f32, 0.5] {
        let player = Player::default();
        let mixer = Mixer::new();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let card = drain(mixer.clone(), stop.clone());
        player
            .start(
                format!("m:{rate}"),
                Media::Sound(film("tone.wav")),
                mixer.clone(),
                false,
            )
            .unwrap();
        player.set_rate(rate + 0.01);
        assert_eq!(player.rate(), rate, "the nearest of the speeds");
        let began = Instant::now();
        until(&player, "playing", &|p| {
            p.look().is_some_and(|l| l.phase == Phase::Playing)
        });
        assert_eq!(player.look().unwrap().rate, rate);
        until(&player, "its end", &|p| {
            p.look().is_some_and(|l| l.phase == Phase::Ended)
        });
        let took = began.elapsed().as_secs_f32();
        stop.store(true, Ordering::Relaxed);
        let heard = card.join().unwrap();
        // A second of sound, in half a second or in two.
        let expected = 1.0 / rate;
        assert!(
            (took - expected).abs() < 0.35 + expected * 0.15,
            "{rate}: {took} s for {expected}"
        );
        // What was heard is the tone, at its own pitch, as long as that.
        let loud: Vec<f32> = heard
            .iter()
            .copied()
            .skip_while(|v| v.abs() < 1e-4)
            .collect();
        let sounding = loud.iter().rposition(|v| v.abs() > 1e-4).unwrap_or(0);
        let length = sounding as f32 / 48_000.0;
        assert!(
            (length - expected).abs() < 0.1 + expected * 0.1,
            "{rate}: {length} s heard for {expected}"
        );
        let p = pitch(&loud[..sounding]);
        assert!((p - 440.0).abs() < 15.0, "{rate}: {p} Hz");
        player.stop();
        until(&player, "stopped", &|p| !p.busy());
    }
}

#[test]
fn a_film_at_another_speed_keeps_its_pictures_with_its_sound() {
    let player = Player::default();
    let mixer = Mixer::new();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let card = drain(mixer.clone(), stop.clone());
    player
        .start(
            "m:f".into(),
            Media::Film(film("h264-aac.mp4")),
            mixer.clone(),
            false,
        )
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while player.look().is_none_or(|l| l.phase != Phase::Playing) {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    let duration = player.look().unwrap().duration_us;
    player.set_rate(2.0);
    let began = Instant::now();
    while player.look().is_some_and(|l| l.phase != Phase::Ended) {
        assert!(Instant::now() < deadline, "{:?}", player.look());
        std::thread::sleep(Duration::from_millis(5));
    }
    let took = began.elapsed().as_secs_f64();
    stop.store(true, Ordering::Relaxed);
    card.join().unwrap();
    // Played at twice the speed: about half its length, pictures and all.
    let half = duration as f64 / 2e6;
    assert!(took < half + 0.6, "{took} s for {half}");
    assert!(player.shown() > 0);
    // Seeking, pausing and playing on keep the speed.
    player.toggle();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(player.look().unwrap().rate, 2.0);
    player.stop();
}

#[test]
fn the_controls_of_a_film_go_while_it_plays_and_nothing_points_at_it() {
    let player = Player::default();
    let mixer = Mixer::new();
    player
        .start(
            "m:c".into(),
            Media::Film(film("look.mp4")),
            mixer.clone(),
            false,
        )
        .unwrap();
    let wait_for = |what: &str, ok: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !ok() {
            assert!(Instant::now() < deadline, "never: {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    wait_for("playing", &|| {
        player.look().is_some_and(|l| l.phase == Phase::Playing)
    });
    // Slow, so that six seconds of film last through what follows.
    player.set_rate(0.25);
    // They show as it starts; nothing pointed at it: they go.
    wait_for("gone", &|| player.controls().get() == 0.0);
    // The pointer moves over it: they come, and go again after a while.
    player.pointer_moved();
    assert_eq!(player.controls().get(), 1.0);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(player.controls().get(), 1.0);
    wait_for("gone after a while", &|| player.controls().get() == 0.0);
    // A menu of them open: they stay.
    player.pointer_moved();
    player.hold_controls(true);
    player.pointer_left();
    std::thread::sleep(CONTROLS_STAY + Duration::from_millis(300));
    assert_eq!(player.controls().get(), 1.0);
    player.hold_controls(false);
    wait_for("gone with the menu", &|| player.controls().get() == 0.0);
    // Held, they show.
    player.toggle();
    wait_for("shown while held", &|| player.controls().get() == 1.0);
    player.stop();
}

#[test]
fn a_speed_is_one_a_browser_offers() {
    assert_eq!(nearest_rate(1.0), 1.0);
    assert_eq!(nearest_rate(0.3), 0.25);
    assert_eq!(nearest_rate(100.0), 2.0);
    assert_eq!(nearest_rate(-3.0), 0.25);
    assert_eq!(nearest_rate(f32::NAN), 1.0);
    assert_eq!(nearest_rate(f32::INFINITY), 1.0);
    // Without a file nothing is asked.
    let player = Player::default();
    player.set_rate(2.0);
    assert_eq!(player.rate(), 1.0);
}

#[test]
fn files_play_at_once_each_on_its_own_track_and_the_oldest_makes_way() {
    let players = Players::default();
    let mixer = Mixer::new();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let card = drain(mixer.clone(), stop.clone());
    let until = |what: &str, ok: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !ok() {
            assert!(Instant::now() < deadline, "never: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let names = ["tone.wav", "tone.flac", "tone.ogg"];
    for (i, name) in names.iter().enumerate() {
        let id = format!("m:{i}");
        let p = players.pick(&id);
        p.start(id, Media::Sound(film(name)), mixer.clone(), false)
            .unwrap();
    }
    // All three at once: each its own player, its thread, its track.
    until("all three playing", &|| {
        players
            .iter()
            .all(|p| p.look().is_some_and(|l| l.phase == Phase::Playing))
    });
    let ids: Vec<String> = players.iter().map(|p| p.look().unwrap().id).collect();
    assert_eq!(ids, ["m:0", "m:1", "m:2"]);
    until("each heard", &|| {
        (0..schatter_audio::FILES).all(|slot| mixer.track_state(slot).1 > 4800)
    });
    assert!(players.iter().filter(|p| p.busy()).count() <= schatter_audio::FILES);
    // The same file again is on the player that has it; a fourth goes on
    // the one that started longest ago.
    assert_eq!(players.pick("m:1").look().unwrap().id, "m:1");
    let fourth = players.pick("m:3");
    assert_eq!(fourth.look().unwrap().id, "m:0");
    fourth
        .start(
            "m:3".into(),
            Media::Sound(film("tone.mp3")),
            mixer.clone(),
            false,
        )
        .unwrap();
    until("the fourth in the first's place", &|| {
        players.of("m:0").is_none()
    });
    assert!(players.of("m:3").is_some());
    assert!(players.of("m:1").is_some() && players.of("m:2").is_some());
    // Once one has ended and let go, its player is the next one free.
    for p in players.iter() {
        p.stop();
    }
    until("all let go", &|| !players.busy());
    stop.store(true, Ordering::Relaxed);
    card.join().unwrap();
    assert_eq!(players.shown(), 0);
    let free = players.pick("m:9");
    assert!(free.look().is_none());
}

/// The pictures' samples of a film, as the container gives them.
fn samples_of(name: &str) -> (FilmCodec, Vec<(Vec<u8>, i64, bool)>) {
    let (index, data) = read_with(&film(name)).unwrap();
    let v = index.video.unwrap();
    let samples = v
        .samples
        .iter()
        .map(|s| {
            (
                data[s.offset..s.offset + s.size as usize].to_vec(),
                s.at,
                s.key,
            )
        })
        .collect();
    (v.codec, samples)
}

/// A sequence header OBU of the main profile, 8 bits, 4:2:0, allowing
/// frames of `width` × `height` (level 31, which has no limit of its own).
fn av1_sequence(width: u32, height: u32) -> Vec<u8> {
    let mut bits = Vec::new();
    let mut put = |v: u32, n: u32| bits.extend((0..n).rev().map(|i| ((v >> i) & 1) as u8));
    put(0, 3); // profile
    put(0, 2); // not a still picture, not reduced
    put(0, 2); // no timing info, no initial delay
    put(0, 5); // one operating point
    put(0, 12);
    put(31, 5); // level
    put(1, 1); // tier
    put(15, 4);
    put(15, 4);
    put(width - 1, 16);
    put(height - 1, 16);
    put(0, 1); // no frame ids
    put(0, 7); // superblocks of 64, filters, compounds, warped, dual
    put(0, 1); // no order hint
    put(3, 2); // screen content tools and integer motion: chosen per frame
    put(0, 3); // superres, cdef, restoration
    put(0, 3); // 8 bits, colour, no description
    put(0, 3); // limited range, chroma position
    put(0, 2); // separate delta q, film grain
    put(1, 1); // trailing bit
    bits.resize(bits.len().div_ceil(8) * 8, 0);
    let payload: Vec<u8> = bits
        .chunks(8)
        .map(|b| b.iter().fold(0u8, |v, &bit| (v << 1) | bit))
        .collect();
    let mut obu = vec![0x0a, payload.len() as u8];
    obu.extend_from_slice(&payload);
    obu
}

/// Plays samples through one decoder: the sizes of the pictures shown, and
/// how many did not decode.
fn decode_all(d: &mut FilmDecoder, samples: &[(Vec<u8>, i64, bool)]) -> (Vec<(u32, u32)>, usize) {
    let (mut shown, mut bad) = (Vec::new(), 0);
    for (bytes, at, key) in samples {
        let started = std::time::Instant::now();
        match d.decode(bytes, *at, *key) {
            Ok(Some(p)) => {
                assert_eq!(p.rgba.len(), p.width as usize * p.height as usize * 4);
                shown.push((p.width, p.height));
            }
            Ok(None) => {}
            Err(_) => bad += 1,
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }
    (shown, bad)
}

#[test]
fn av1_of_every_depth_and_chroma_shows_the_same_pictures() {
    let eight = play_through(&film("av1-opus.webm")).unwrap();
    // The red of the first pixel of every fifth picture, as ffmpeg (dav1d
    // and swscale) shows the same film.
    let ffmpeg = [0u8, 4, 27, 51, 74, 97, 121, 144, 167, 190];
    for (i, want) in ffmpeg.iter().enumerate() {
        let got = eight.first_luma[i * 5];
        assert!(
            got.abs_diff(*want) <= 3,
            "picture {}: {got}, not {want}",
            i * 5
        );
    }
    for name in ["av1-10bit.mkv", "av1-444.mkv"] {
        let other = play_through(&film(name)).unwrap();
        assert_eq!(other.size, (96, 64), "{name}");
        assert_eq!(other.first_luma.len(), 50, "{name}");
        for (a, b) in eight.first_luma.iter().zip(&other.first_luma) {
            assert!(a.abs_diff(*b) <= 6, "{name}: {a} and {b}");
        }
    }
}

#[test]
fn an_av1_stream_cut_short_damaged_or_lying_ends_at_worst_that_film() {
    let (codec, samples) = samples_of("av1-opus.webm");
    let FilmCodec::Av1(record) = &codec else {
        panic!("{codec:?}")
    };
    // Each unit cut short, anywhere: an error or nothing, and the film goes
    // on from the next keyframe.
    let mut d = FilmDecoder::new(&codec, FIT).unwrap();
    let cut: Vec<_> = samples
        .iter()
        .map(|(b, at, key)| (b[..b.len() * 2 / 3].to_vec(), *at, *key))
        .collect();
    let _ = decode_all(&mut d, &cut);
    for (n, (b, _, _)) in samples.iter().enumerate().take(3) {
        for end in 0..b.len() {
            let mut d = FilmDecoder::new(&codec, FIT).unwrap();
            let _ = d.decode(&b[..end], 0, true);
            let (shown, _) = decode_all(&mut d, &samples[25..]);
            assert!(!shown.is_empty(), "unit {n} cut at {end}");
        }
    }
    // Garbage after a good header, and garbage alone.
    let mut dice = Dice(0xa71);
    let mut d = FilmDecoder::new(&codec, FIT).unwrap();
    for _ in 0..200 {
        let mut unit = av1_sequence(96, 64);
        let n = (dice.next() % 600) as usize;
        unit.extend((0..n).map(|_| dice.next() as u8));
        let _ = d.decode(&unit, 0, true);
        let garbage: Vec<u8> = (0..n).map(|_| dice.next() as u8).collect();
        let _ = d.decode(&garbage, 0, true);
    }
    let (shown, _) = decode_all(&mut d, &samples);
    assert_eq!(shown.len(), 50);
    // A sequence header that allows a huge picture: in the record the film
    // is refused; in a unit that unit is, before the decoder sees it, and
    // the film goes on.
    for (w, h) in [(4096, 4096), (8192, 64), (65_535, 65_535)] {
        let mut huge = record[..4].to_vec();
        huge.extend(av1_sequence(w, h));
        assert!(FilmDecoder::new(&FilmCodec::Av1(huge), FIT).is_err());
        let mut d = FilmDecoder::new(&codec, FIT).unwrap();
        let mut unit = av1_sequence(w, h);
        unit.extend_from_slice(&samples[0].0);
        assert!(d.decode(&unit, 0, true).is_err());
        let (shown, bad) = decode_all(&mut d, &samples[1..]);
        assert_eq!((shown.len(), bad), (25, 0), "{w}x{h}");
    }
    // One that allows the largest film taken is believed (and then held to
    // what its frames say).
    let mut d = FilmDecoder::new(&codec, FIT).unwrap();
    let mut unit = av1_sequence(4096, 2304);
    unit.extend_from_slice(&samples[0].0);
    let _ = d.decode(&unit, 0, true);
    // A record that is there but does not read is refused; one that is
    // empty (ffmpeg writes it so in fragments) leaves the sequence header
    // to the units.
    assert!(FilmDecoder::new(&FilmCodec::Av1(vec![0x81, 0]), FIT).is_err());
    let mut d = FilmDecoder::new(&FilmCodec::Av1(Vec::new()), FIT).unwrap();
    let (shown, bad) = decode_all(&mut d, &samples);
    assert_eq!((shown.len(), bad), (50, 0));
}

#[test]
fn an_av1_film_that_changes_its_size_shows_each_size() {
    let (codec, mut samples) = samples_of("av1-opus.webm");
    let (_, small) = samples_of("av1-small.webm");
    assert!(small[0].2);
    samples.truncate(30);
    samples.extend(small.iter().cloned());
    samples.extend(samples_of("av1-opus.webm").1);
    let mut d = FilmDecoder::new(&codec, FIT).unwrap();
    let (shown, bad) = decode_all(&mut d, &samples);
    assert_eq!(bad, 0);
    assert_eq!(shown.len(), 30 + small.len() + 50);
    assert_eq!(shown[29], (96, 64));
    assert_eq!(shown[30], (48, 32));
    assert_eq!(shown.last(), Some(&(96, 64)));
    // A unit of the small film without its keyframe before it, after the
    // large one: it does not decode, and the film goes on from the next
    // keyframe.
    let mut d = FilmDecoder::new(&codec, FIT).unwrap();
    let mut mixed = samples_of("av1-opus.webm").1;
    mixed.insert(5, small[3].clone());
    let (shown, _) = decode_all(&mut d, &mixed);
    assert!(shown.len() >= 25, "{}", shown.len());
}

#[test]
fn an_av1_film_seeks_and_catches_up_from_a_keyframe() {
    let (codec, samples) = samples_of("av1-opus.mp4");
    let key = samples.iter().skip(1).position(|s| s.2).unwrap() + 1;
    let mut d = FilmDecoder::new(&codec, FIT).unwrap();
    let _ = decode_all(&mut d, &samples[..10]);
    d.reset().unwrap();
    // What comes before the keyframe is skipped, not failed.
    let (shown, bad) = decode_all(&mut d, &samples[key - 3..]);
    assert_eq!(bad, 0);
    assert_eq!(shown.len(), samples.len() - key);
}
