//! The targets: each reads what anyone can send or leave, damaged at
//! random, and words what it made of it. See [`super`].

use std::path::Path;
use std::sync::atomic::AtomicBool;

use schatter_video::{Encode, FilmDecoder, Vp8Decoder, Vp8Encoder, Yuv};

use super::*;
use crate::film::index::{Index, MAX_DURATION_US, MAX_SAMPLES, MAX_SIDE, Read};
use crate::film::{FIT, audio, turned};

fn fixture(path: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap()
}

fn films() -> Vec<Vec<u8>> {
    [
        "h264-aac.mp4",
        "h264-opus.mkv",
        "h264-mp3.mov",
        "turned.mp4",
        "sound-only.mp4",
        "vp9-opus.webm",
        "av1-opus.webm",
        "av1-fragmented.mp4",
        "av1-10bit.mkv",
        "av1-444.mkv",
        "h264-ac3.mp4",
        "hevc.mp4",
        "fragments.mp4",
    ]
    .iter()
    .map(|n| fixture(&format!("tests/films/{n}")))
    .collect()
}

/// The first word of a refusal, without what it names: outcomes that
/// differ only in a codec's name are one outcome.
fn word<T, E: std::fmt::Debug>(r: &Result<T, E>) -> String {
    match r {
        Ok(_) => "ok".into(),
        Err(e) => format!("{e:?}").chars().take(48).collect(),
    }
}

/// Reads a film, a sound or neither, as the player does: in whichever
/// container it is in (an Ogg's pages are taken out in place, so the
/// samples point into `data` as it is after).
fn read_any(data: &mut Vec<u8>) -> Read<Index> {
    crate::film::index::read(data)
}

/// What the readers promise of an index they give.
fn holds(index: &Index, file: usize) {
    assert!((0..=MAX_DURATION_US).contains(&index.duration));
    let samples = index
        .video
        .iter()
        .flat_map(|v| &v.samples)
        .chain(index.audio.iter().flat_map(|a| &a.samples));
    for s in samples {
        assert!((0..=MAX_DURATION_US).contains(&s.at), "{s:?}");
        assert!(
            s.offset
                .checked_add(s.size as usize)
                .is_some_and(|e| e <= file),
            "{s:?} of {file}"
        );
    }
    if let Some(v) = &index.video {
        assert!(v.samples.len() <= MAX_SAMPLES);
        assert!(v.width <= MAX_SIDE && v.height <= MAX_SIDE);
    }
    if let Some(a) = &index.audio {
        assert!(a.samples.len() <= MAX_SAMPLES);
    }
}

/// Reads a film and decodes all of it, with a seek half way, as the
/// player does.
fn play(data: &[u8]) -> String {
    let mut data = data.to_vec();
    let index = match read_any(&mut data) {
        Ok(index) => index,
        Err(e) => return word::<(), _>(&Err(e)),
    };
    holds(&index, data.len());
    let mut said = String::from("read");
    if let Some(v) = &index.video {
        match FilmDecoder::new(&v.codec, FIT) {
            Err(_) => said.push_str(" no-decoder"),
            Ok(mut d) => {
                let (mut shown, mut bad) = (0, 0);
                let half = v.samples.len() / 2;
                for (i, s) in v.samples.iter().enumerate() {
                    if i == half {
                        let _ = d.reset();
                    }
                    let bytes = &data[s.offset..s.offset + s.size as usize];
                    match d.decode(bytes, s.at, s.key) {
                        Ok(Some(p)) => {
                            assert!(p.width <= FIT.0 && p.height <= FIT.1);
                            assert_eq!(p.rgba.len(), p.width as usize * p.height as usize * 4);
                            let _ = turned(p, v.turn);
                            shown += 1;
                        }
                        Ok(None) => {}
                        Err(_) => bad += 1,
                    }
                }
                let flushed = d.flush().len();
                said.push_str(&format!(
                    " pictures {} bad {} flushed {}",
                    shown.min(3),
                    bad.min(3),
                    flushed.min(3)
                ));
            }
        }
    }
    if let Some(a) = &index.audio {
        match audio::SoundDecoder::new(a) {
            Err(e) => said.push_str(&format!(" sound {}", word::<(), _>(&Err(e)))),
            Ok(mut d) => {
                let mut pcm = Vec::new();
                let mut good = 0;
                for (i, s) in a.samples.iter().enumerate() {
                    if i == a.samples.len() / 2 {
                        d.reset();
                    }
                    if d.decode(&data[s.offset..s.offset + s.size as usize], &mut pcm) {
                        good += 1;
                    }
                    // As the player hands it on: what was made is taken.
                    assert!(pcm.len() < 1 << 22, "a packet made {} samples", pcm.len());
                    pcm.clear();
                }
                d.rewind();
                said.push_str(&format!(" sound {} alive {}", good.min(3), d.alive()));
            }
        }
    }
    said
}

#[test]
fn films_attacked() {
    let samples = films();
    attack("films", &samples, Bounds::default(), play);
}

/// The sounds of messages and of the soundboard, as `sounds.rs` decodes
/// them.
#[test]
fn sounds_attacked() {
    let mut samples = films();
    for n in [
        "lpcm-v2-fpp-1.mp4",
        "lpcm-v2-fpp-max.mp4",
        "lpcm-v2-u8-26ch.mp4",
    ] {
        samples.push(fixture(&format!("tests/sounds/{n}")));
    }
    for n in [
        "tone.ogg",
        "tone.opus",
        "tone.flac",
        "tone-flac.oga",
        "tone.mp3",
        "tone.aac",
        "tone.m4a",
        "tone.wav",
        "vp8-vorbis.webm",
    ] {
        samples.push(fixture(&format!("tests/films/{n}")));
    }
    samples.push(wav(8_000, 1, 4_000));
    samples.push(wav(44_100, 2, 2_000));
    attack(
        "sounds",
        &samples,
        Bounds {
            memory: 512 << 20,
            ..Bounds::default()
        },
        |data| {
            // A sound of the chat is read and decoded as a film's sound.
            let mut sound = data.to_vec();
            let chat = Index::sound(&mut sound).map(|index| sound_of(&index, &sound));
            let board = crate::sounds::decode(data);
            if let Ok(pcm) = &board {
                assert!(pcm.len() <= 48_000 * crate::sounds::MAX_SECONDS);
            }
            format!("{} {}", word(&chat), word(&board))
        },
    );
}

/// Decodes all of a sound, as the player hands it on: what a packet made
/// is taken before the next. How many packets decoded.
fn sound_of(index: &Index, data: &[u8]) -> usize {
    let Some(a) = &index.audio else { return 0 };
    let Ok(mut d) = audio::SoundDecoder::new(a) else {
        return 0;
    };
    let (mut pcm, mut good) = (Vec::new(), 0);
    for s in &a.samples {
        if d.decode(&data[s.offset..s.offset + s.size as usize], &mut pcm) {
            good += 1;
        }
        assert!(pcm.len() < 1 << 22, "a packet made {} samples", pcm.len());
        pcm.clear();
    }
    good
}

fn wav(rate: u32, channels: u16, frames: usize) -> Vec<u8> {
    let data_len = (frames * channels as usize * 2) as u32;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
    out.extend_from_slice(&(channels * 2).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames * channels as usize {
        out.extend_from_slice(&(((i * 37) % 2000) as i16 - 1000).to_le_bytes());
    }
    out
}

// ------------------------------------------------------------- screens

/// A picture of `w` × `h` that changes with `n`.
fn pattern(w: u32, h: u32, n: u32) -> schatter_video::Picture {
    let mut bgra = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let v = ((x + n * 3) ^ (y * 2)) as u8;
            bgra.extend_from_slice(&[v, v.wrapping_mul(3), (x * 255 / w.max(1)) as u8, 255]);
        }
    }
    schatter_video::Picture {
        width: w,
        height: h,
        bgra,
    }
}

/// Frames, each behind its length (four bytes, big-endian).
fn framed(frames: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for f in frames {
        out.extend_from_slice(&(f.len() as u32).to_be_bytes());
        out.extend_from_slice(f);
    }
    out
}

/// The frames of `framed`, as far as they read; a length past the end
/// takes what is left. The top bit of a length says a frame before it
/// was lost.
fn unframed(data: &[u8]) -> Vec<(bool, &[u8])> {
    let mut out = Vec::new();
    let mut rest = data;
    while rest.len() >= 4 && out.len() < 64 {
        let raw = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]);
        let n = ((raw & 0x7fff_ffff) as usize).min(rest.len() - 4);
        out.push((raw & 0x8000_0000 != 0, &rest[4..4 + n]));
        rest = &rest[4 + n..];
    }
    out
}

/// A size to make the picture at, from a byte of the frame: none, one,
/// smaller, the same, larger, huge.
fn wanted_from(byte: u8, (w, h): (u32, u32)) -> (u32, u32) {
    match byte % 7 {
        0 => (0, 0),
        1 => (1, 1),
        2 => (w / 3, h / 5),
        3 => (w, h),
        4 => (w * 2 + 1, h * 3),
        5 => (u32::MAX, 7),
        _ => ((w / 2).max(1), h),
    }
}

/// Shows a decoded picture as the decode thread does: on a stage, made
/// as large as it wants.
fn show_on(stage: &crate::stage::Stage, live: &AtomicBool, byte: u8, yuv: Yuv<'_>) -> String {
    let size = (yuv.width, yuv.height);
    let (w, h) = wanted_from(byte, size);
    let mut buffer = Vec::new();
    let made = yuv.to_rgba(w, h, &mut buffer);
    if let Ok((mw, mh)) = made {
        assert!(mw >= 1 && mh >= 1 && mw <= size.0 && mh <= size.1);
        assert_eq!(buffer.len(), mw as usize * mh as usize * 4);
        stage.put("x", size, (mw, mh), buffer, live);
        if let Some(wanted) = stage.wants("x", size.0, size.1, live) {
            assert!(wanted.width <= size.0.max(1) && wanted.height <= size.1.max(1));
        }
    }
    word(&made)
}

fn vp8_stream(w: u32, h: u32) -> Vec<u8> {
    let mut enc = Vp8Encoder::new(w, h, 30.0, 400_000).unwrap();
    let frames: Vec<Vec<u8>> = (0..8)
        .map(|n| {
            let p = pattern(w, h, n);
            let i420 = schatter_video::I420 {
                width: w,
                height: h,
                data: schatter_video::bgra_to_i420(&p.bgra, w, h).unwrap(),
            };
            enc.encode_i420(&i420, n % 5 == 0).unwrap()
        })
        .collect();
    framed(&frames)
}

#[test]
fn vp8_screens_attacked() {
    let samples = vec![vp8_stream(64, 48), vp8_stream(34, 18), vp8_stream(2, 2)];
    attack("vp8", &samples, Bounds::default(), |data| {
        let stage = crate::stage::Stage::default();
        let live = AtomicBool::new(true);
        let mut d = Vp8Decoder::new();
        let mut said = Vec::new();
        for (lost, frame) in unframed(data) {
            if lost {
                d.lost();
            }
            let byte = frame.last().copied().unwrap_or(0);
            let r = d.decode_with(frame, |yuv| show_on(&stage, &live, byte, yuv));
            said.push(match r {
                Ok(Some(s)) => s,
                other => word(&other),
            });
            // As `decode` makes it: one picture of the whole.
            if let Ok(Some(p)) = Vp8Decoder::new().decode(frame) {
                assert_eq!(p.bgra.len(), p.width as usize * p.height as usize * 4);
            }
        }
        said.dedup();
        said.join(",")
    });
}

fn h264_stream(w: u32, h: u32) -> Vec<u8> {
    let mut enc = schatter_video::Encoder::new(w, h, 30.0, 400_000).unwrap();
    let frames: Vec<Vec<u8>> = (0..8)
        .map(|n| enc.encode(&pattern(w, h, n), n % 5 == 0).unwrap())
        .collect();
    framed(&frames)
}

#[test]
fn h264_screens_attacked() {
    let samples = vec![
        h264_stream(64, 48),
        h264_stream(34, 18),
        h264_stream(16, 16),
    ];
    attack("h264", &samples, Bounds::default(), |data| {
        let stage = crate::stage::Stage::default();
        let live = AtomicBool::new(true);
        let mut d = schatter_video::Decoder::new().unwrap();
        let mut said = Vec::new();
        for (_, frame) in unframed(data) {
            let byte = frame.last().copied().unwrap_or(0);
            let r = d.decode_with(frame, |yuv| show_on(&stage, &live, byte, yuv));
            said.push(match r {
                Ok(Some(s)) => s,
                other => word(&other),
            });
        }
        said.dedup();
        said.join(",")
    });
}

/// `Yuv::to_rgba` with sizes, strides and planes of any kind.
#[test]
fn pictures_of_any_size_are_made_or_refused() {
    let samples: Vec<Vec<u8>> = vec![
        vec![0, 64, 0, 48, 0, 64, 0, 32, 0, 32, 0, 20, 0, 10, 1, 0],
        vec![0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 0],
        vec![0, 3, 0, 5, 0, 3, 0, 2, 0, 2, 0, 1, 0, 2, 0, 1],
        vec![16, 0, 0, 1, 16, 0, 8, 0, 8, 0, 0, 9, 0, 1, 1, 1],
    ];
    attack(
        "yuv",
        &samples,
        Bounds {
            max_len: 16,
            ..Bounds::default()
        },
        |data| {
            let mut b = [0u8; 16];
            b[..data.len()].copy_from_slice(data);
            let n = |i: usize| u32::from(u16::from_be_bytes([b[i], b[i + 1]]));
            let (w, h, sy, su) = (n(0), n(2), n(4) as usize, n(6) as usize);
            let (tw, th) = (n(8), n(10));
            // Planes as long as the sizes say, or a little shorter.
            let short = usize::from(b[12] % 3);
            let rows = h as usize;
            let y = vec![90u8; (sy * rows).saturating_sub(short).min(64 << 20)];
            let c = vec![128u8; (su * rows.div_ceil(2)).saturating_sub(short).min(16 << 20)];
            let yuv = Yuv {
                y: &y,
                u: &c,
                v: &c,
                strides: (sy, su, su),
                width: w,
                height: h,
                colour: schatter_video::Colour {
                    full_range: b[14] & 1 == 1,
                    bt709: b[15] & 1 == 1,
                },
            };
            let mut out = Vec::new();
            let made = yuv.to_rgba(tw, th, &mut out);
            if let Ok((mw, mh)) = made {
                assert!(mw >= 1 && mh >= 1 && mw <= w && mh <= h);
                assert_eq!(out.len(), mw as usize * mh as usize * 4);
            }
            word(&made)
        },
    );
}

// ------------------------------------------------------------ pictures

fn encoded(format: image::ImageFormat, w: u32, h: u32) -> Vec<u8> {
    let p = pattern(w, h, 1);
    let image = image::RgbaImage::from_raw(w, h, p.bgra).unwrap();
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image)
        .to_rgb8()
        .write_to(&mut out, format)
        .unwrap();
    out.into_inner()
}

fn moving_gif() -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut encoder = image::codecs::gif::GifEncoder::new(&mut out);
        for i in 0..4u32 {
            let frame = image::Frame::from_parts(
                image::RgbaImage::from_pixel(12, 9, image::Rgba([(i * 50) as u8, 90, 200, 255])),
                i,
                i,
                image::Delay::from_numer_denom_ms(30, 1),
            );
            encoder.encode_frame(frame).unwrap();
        }
    }
    out
}

/// Inline pictures, GIFs, cards' and servers' pictures: what a server
/// hands over, decoded as the fetcher decodes it.
#[test]
fn pictures_attacked() {
    let samples = vec![
        encoded(image::ImageFormat::Png, 40, 30),
        encoded(image::ImageFormat::Jpeg, 40, 30),
        encoded(image::ImageFormat::Gif, 17, 9),
        moving_gif(),
    ];
    attack("pictures", &samples, Bounds::default(), |data| {
        let side = 1 + u32::from(data.last().copied().unwrap_or(0)) * 8;
        let picture = crate::fetch::decode_for(data, (side, side), true);
        if let Some(p) = &picture {
            assert!(p.width >= 1 && p.height >= 1);
            assert!(p.width <= side.max(1) && p.height <= side.max(1));
            if let Some(f) = &p.frames {
                assert!(f.rgba.len() <= crate::fetch::ANIM_FRAMES);
                assert_eq!(f.rgba.len(), f.delays.len());
            }
        }
        let chosen = crate::fetch::decode_chosen(data).is_some();
        format!(
            "{:?} {chosen}",
            picture.map(|p| (p.frames.is_some(), p.width.min(2)))
        )
    });
}

// ------------------------------------------------- the desktop app's folder

/// Every file of `folder` (a fixture), damaged in a copy of it, then the
/// folder read by `read`.
fn folder_attacked(name: &str, folder: &str, read: impl Fn(&Path) -> String) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join(folder);
    let scratch = scratch_copy(&from, name);
    let mut files = Vec::new();
    let mut stack = vec![scratch.clone()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            if e.file_type().unwrap().is_dir() {
                stack.push(e.path());
            } else {
                files.push(e.path());
            }
        }
    }
    files.sort();
    // The input: which file (its first byte), then what it holds.
    let samples: Vec<Vec<u8>> = files
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let mut s = vec![i as u8];
            s.extend(std::fs::read(f).unwrap());
            s
        })
        .collect();
    let originals: Vec<Vec<u8>> = samples.iter().map(|s| s[1..].to_vec()).collect();
    attack(
        name,
        &samples,
        Bounds {
            max_len: 4 << 20,
            ..Bounds::default()
        },
        |data| {
            let Some((&which, body)) = data.split_first() else {
                return "empty".into();
            };
            let i = usize::from(which) % files.len();
            std::fs::write(&files[i], body).unwrap();
            let said = read(&scratch);
            std::fs::write(&files[i], &originals[i]).unwrap();
            said
        },
    );
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn local_storage_attacked() {
    for fixture in ["fresh", "compacted"] {
        folder_attacked(
            &format!("leveldb-{fixture}"),
            &format!("tests/electron/{fixture}"),
            |dir| match crate::migrate::find(dir) {
                Ok(found) => format!(
                    "found {} {} {}",
                    found.identity.is_some(),
                    found.servers.len().min(2),
                    found.settings.is_some()
                ),
                Err(e) => e.chars().take(40).collect(),
            },
        );
    }
}

#[test]
fn indexed_db_attacked() {
    folder_attacked("idb", "tests/electron/idb", |dir| {
        match crate::idb::read(dir) {
            Ok(found) => {
                assert!(found.sounds.len() <= 1024);
                format!(
                    "sounds {} unreadable {}",
                    found.sounds.len().min(4),
                    found.unreadable.min(4)
                )
            }
            Err(e) => e.chars().take(40).collect(),
        }
    });
}

#[test]
fn snappy_attacked() {
    let samples = vec![
        vec![12, 0x0c, b'a', b'b', b'c', b'd', 0x11, 4],
        vec![
            40, 0x0c, b'a', b'b', b'c', b'd', 0xfe, 4, 0, 0x0e, 4, 0, 0, 0,
        ],
        vec![0],
    ];
    attack("snappy", &samples, Bounds::default(), |data| {
        let max = 1 << 16;
        let r = crate::leveldb::snappy(data, max);
        if let Ok(out) = &r {
            assert!(out.len() <= max);
        }
        word(&r)
    });
}
