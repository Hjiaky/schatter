//! Films as people attach them (made by ffmpeg, `tests/films`), and the
//! same films cut short, lying about their sizes, larger than taken, empty
//! and damaged at random: each plays, or is refused with a reason, and
//! nothing panics, hangs or grows.

use super::index::{Index, MAX_SAMPLES, Refused, Sound};
use super::*;

fn film(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/films")
        .join(name);
    std::fs::read(path).unwrap()
}

fn read(data: &[u8]) -> Result<Index, Refused> {
    if mp4::looks_like(data) {
        mp4::read(data)
    } else if mkv::looks_like(data) {
        mkv::read(data)
    } else {
        Err(Refused::damaged("neither"))
    }
}

/// What playing a film through gives, without a window or a sound card.
#[derive(Debug, Default)]
struct Played {
    pictures: Vec<i64>,
    size: (u32, u32),
    first_luma: Vec<u8>,
    sound_frames: usize,
}

fn play_through(data: &[u8]) -> Result<Played, Refused> {
    let index = read(data)?;
    let mut out = Played::default();
    if let Some(v) = &index.video {
        let mut d = FilmDecoder::new(&v.avcc, FIT).map_err(Refused::Damaged)?;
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
    }
    Ok(out)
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
        ("vp9-opus.webm", "VP9"),
        ("hevc.mp4", "HEVC"),
        ("fragments.mp4", "MP4 in fragments"),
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
}

#[test]
fn an_empty_file_and_one_cut_anywhere_are_refused_or_play_what_is_there() {
    assert!(read(&[]).is_err());
    assert!(mp4::read(&[]).is_err());
    assert!(mkv::read(&[]).is_err());
    for name in ["h264-aac.mp4", "h264-opus.mkv", "h264-mp3.mov"] {
        let data = film(name);
        for cut in (0..data.len()).step_by(97) {
            let _ = play_through(&data[..cut]);
        }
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

#[test]
fn films_damaged_at_random_never_panic() {
    let mut dice = Dice(0x5eed_f11e);
    for name in [
        "h264-aac.mp4",
        "h264-opus.mkv",
        "h264-mp3.mov",
        "vp9-opus.webm",
    ] {
        let data = film(name);
        for _ in 0..150 {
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
    let mono = Arc::new(vec![0.1f32; 48_000]);
    player
        .start("m:s".into(), Media::Sound(mono), mixer.clone(), false)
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
