//! A stand-in for a graphics card's encoder, which no test machine has,
//! and what a share's encoder ([`encoder_on`], [`encode_or_fall_back`]) does
//! when it misbehaves. The stand-in is
//! OpenH264 behind [`Card`], told per picture what to do with it: fail,
//! say nothing, hand back something else. In every test someone watches
//! with this client's [`Decoder`] and asks for a whole picture when a
//! frame does not decode, as a real watcher does; every picture they are
//! shown has to be one that went in, and the right one has to be there
//! again within a bounded number of pictures of whatever the card did.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::card::{self, Card, Cards, Limits, MAX_SILENT, MAX_THREADS, Trust, WHOLE_WITHIN};
use crate::encode::encoder_on;
use crate::headers::Stream;
use crate::nal::{self, NAL_IDR, NAL_PPS, NAL_SPS};
use crate::{
    Content, Decoder, Encode, Encoder, I420, MAX_FRAME_BYTES, Picture, bgra_to_i420,
    encode_or_fall_back,
};

/// Not a multiple of 16 either way: the stream is cropped.
const SIZE: (u32, u32) = (328, 184);
const FPS: f32 = 30.0;
const BITRATE: u32 = 1_500_000;

/// What the stand-in is asked: which of the encoders made it is (the
/// first is the trial's, the second the stream's), which of its pictures,
/// and whether a whole one was asked for.
#[derive(Clone, Copy)]
struct Asked {
    encoder: usize,
    picture: u32,
    /// Whether a whole one was asked for.
    #[allow(dead_code)]
    whole: bool,
}

/// What the stand-in does with a picture.
enum Do {
    /// Encodes it, as a card that works.
    Right,
    /// `Err`.
    Fail,
    /// No frame and no error; the picture is not encoded.
    Nothing,
    /// The frame comes `n` pictures later, in its order.
    Late(usize),
    /// These bytes.
    Bytes(Vec<u8>),
    /// The frame, cut off after this share of it (of 256).
    Cut(usize),
    /// The frame with other bytes where the sequence parameter set says
    /// its profile, constraint flags and level.
    Says([u8; 3]),
    /// The frame without its parameter sets.
    NoSets,
    /// The frame of a picture of another size.
    OtherSize,
    /// The frame of another picture than the one handed over.
    OtherPicture,
    /// Encodes it, but never as a whole picture.
    NotWhole,
    /// Does not come back until the test is over.
    Hang,
    /// Panics.
    Panic,
}

type Plan = Arc<dyn Fn(Asked) -> Do + Send + Sync>;

fn i420(picture: &Picture) -> I420 {
    I420 {
        width: picture.width,
        height: picture.height,
        data: bgra_to_i420(&picture.bgra, picture.width, picture.height).unwrap(),
    }
}

/// The picture upside down: every bit as good a stream.
fn upside_down(picture: &I420) -> I420 {
    let (w, h) = (picture.width as usize, picture.height as usize);
    let (y, u, v) = picture.planes();
    let mut data = Vec::with_capacity(picture.data.len());
    for (plane, row) in [(y, w), (u, w / 2), (v, w / 2)] {
        for line in plane.chunks(row).rev() {
            data.extend_from_slice(line);
        }
    }
    assert_eq!(data.len(), w * h * 3 / 2);
    I420 {
        data,
        ..picture.clone()
    }
}

/// Lets go of the stand-ins that hang when the test is over.
#[derive(Default)]
struct Over(Mutex<bool>, Condvar);

impl Over {
    fn wait(&self) {
        let mut over = self.0.lock().unwrap();
        while !*over {
            over = self.1.wait(over).unwrap();
        }
    }
}

struct StandIn {
    inner: Encoder,
    other: Encoder,
    plan: Plan,
    encoder: usize,
    picture: u32,
    late: VecDeque<Vec<u8>>,
    over: Arc<Over>,
    gone: Arc<AtomicUsize>,
}

impl Drop for StandIn {
    fn drop(&mut self) {
        self.gone.fetch_add(1, Ordering::SeqCst);
    }
}

impl Card for StandIn {
    fn encode(
        &mut self,
        picture: &I420,
        keyframe: bool,
        _fps: f32,
        bitrate_bps: u32,
    ) -> Result<Vec<u8>, String> {
        self.inner.set_bitrate(bitrate_bps)?;
        let asked = Asked {
            encoder: self.encoder,
            picture: self.picture,
            whole: keyframe,
        };
        self.picture += 1;
        let mut right = |keyframe| self.inner.encode_i420(picture, keyframe);
        match (self.plan)(asked) {
            Do::Right => right(keyframe),
            Do::Fail => Err("the stand-in fails".into()),
            Do::Nothing => Ok(Vec::new()),
            Do::Late(by) => {
                let frame = right(keyframe)?;
                self.late.push_back(frame);
                Ok(if self.late.len() > by {
                    self.late.pop_front().unwrap_or_default()
                } else {
                    Vec::new()
                })
            }
            Do::Bytes(bytes) => Ok(bytes),
            Do::Cut(share) => {
                let mut frame = right(keyframe)?;
                frame.truncate(frame.len() * share / 256);
                Ok(frame)
            }
            Do::Says(says) => {
                let mut frame = right(keyframe)?;
                if let Some(at) = frame
                    .windows(4)
                    .position(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == NAL_SPS)
                {
                    frame[at + 4..at + 7].copy_from_slice(&says);
                }
                Ok(frame)
            }
            Do::NoSets => {
                let frame = right(keyframe)?;
                let mut out = Vec::new();
                for unit in nal::units(&frame) {
                    if !matches!(nal::unit_type(unit), NAL_SPS | NAL_PPS) {
                        out.extend_from_slice(&[0, 0, 0, 1]);
                        out.extend_from_slice(unit);
                    }
                }
                Ok(out)
            }
            Do::OtherSize => {
                let (w, h) = self.other.size();
                self.other
                    .encode(&card::pattern(w, h, asked.picture), keyframe)
            }
            Do::OtherPicture => self.inner.encode_i420(&upside_down(picture), keyframe),
            Do::NotWhole => right(keyframe && asked.picture == 0),
            Do::Hang => {
                self.over.wait();
                Err("the test is over".into())
            }
            Do::Panic => panic!("the stand-in panics"),
        }
    }
}

/// A share on a stand-in card, and someone who watches it.
struct Bench {
    encoder: Box<dyn Encode + Send>,
    trust: Arc<Trust>,
    cards: Cards,
    /// Encoders the stand-in was asked for, and those let go again.
    made: Arc<AtomicUsize>,
    gone: Arc<AtomicUsize>,
    over: Arc<Over>,
    watcher: Decoder,
    /// The watcher lost a frame and waits for a whole picture.
    lost: bool,
    step: u32,
    /// The pictures that went in last.
    went_in: VecDeque<Picture>,
    /// Pictures in a row at which the watcher was shown nothing new, now
    /// and at most.
    dark: u32,
    darkest: u32,
    shown: u32,
    began: Instant,
}

impl Drop for Bench {
    fn drop(&mut self) {
        *self.over.0.lock().unwrap() = true;
        self.over.1.notify_all();
    }
}

/// Waits that are short enough for a test and long enough for a debug
/// build on a busy machine.
const QUICK: Limits = Limits {
    made_within: Duration::from_secs(3),
    answer_within: Duration::from_millis(1500),
    silent_for: Duration::from_secs(2),
    tried_within: Duration::from_secs(20),
};

fn maker(
    plan: Plan,
    make_fails: bool,
    made: Arc<AtomicUsize>,
    gone: Arc<AtomicUsize>,
    over: Arc<Over>,
) -> Cards {
    Cards::new("a stand-in", move |stream, fps, bitrate| {
        let Stream { width, height } = stream;
        let encoder = made.fetch_add(1, Ordering::SeqCst);
        if make_fails {
            return Err("the stand-in is not made".into());
        }
        Ok(Box::new(StandIn {
            inner: Encoder::steady(width, height, fps, bitrate, Content::Motion)?,
            other: Encoder::with(width + 64, height + 32, fps, bitrate, Content::Sharp)?,
            plan: plan.clone(),
            encoder,
            picture: 0,
            late: VecDeque::new(),
            over: over.clone(),
            gone: gone.clone(),
        }) as Box<dyn Card>)
    })
}

/// One picture of the screen, encoded as a share does.
fn encode(encoder: &mut Box<dyn Encode + Send>, picture: &Picture, whole: bool) -> Vec<u8> {
    encode_or_fall_back(encoder, &i420(picture), whole, Content::Sharp).unwrap()
}

/// An encoder for a share on `cards`, as [`crate::encoder`] makes one.
fn sharing(
    cards: &Cards,
    trust: &Arc<Trust>,
    size: (u32, u32),
    limits: Limits,
) -> Box<dyn Encode + Send> {
    let sharp = Content::Sharp;
    encoder_on(Some(cards), trust, size, FPS, BITRATE, sharp, limits).unwrap()
}

impl Bench {
    fn new(plan: impl Fn(Asked) -> Do + Send + Sync + 'static) -> Self {
        Self::with(plan, false, QUICK)
    }

    fn with(
        plan: impl Fn(Asked) -> Do + Send + Sync + 'static,
        make_fails: bool,
        limits: Limits,
    ) -> Self {
        let (made, gone) = (Arc::default(), Arc::default());
        let over = Arc::new(Over::default());
        let trust = Arc::new(Trust::new());
        let began = Instant::now();
        let cards = maker(
            Arc::new(plan),
            make_fails,
            Arc::clone(&made),
            Arc::clone(&gone),
            over.clone(),
        );
        let encoder = sharing(&cards, &trust, SIZE, limits);
        Self {
            encoder,
            trust,
            cards,
            made,
            gone,
            over,
            watcher: Decoder::new().unwrap(),
            lost: false,
            step: 0,
            went_in: VecDeque::new(),
            dark: 0,
            darkest: 0,
            shown: 0,
            began,
        }
    }

    /// One more picture of the screen: encoded, and watched. A picture
    /// the watcher is shown has to be one of the last that went in.
    fn picture(&mut self) {
        // Not the trial's pictures: a screen of its own, which moves.
        let picture = card::pattern(SIZE.0, SIZE.1, 1000 + self.step * 3);
        let whole = self.step == 0 || self.lost;
        self.step += 1;
        let frame = encode(&mut self.encoder, &picture, whole);
        self.went_in.push_back(picture);
        if self.went_in.len() > WHOLE_WITHIN as usize {
            self.went_in.pop_front();
        }
        assert!(frame.len() <= MAX_FRAME_BYTES);
        let mut dark = true;
        if !frame.is_empty() {
            if nal::is_keyframe(&frame) {
                let kinds: Vec<u8> = nal::units(&frame).map(nal::unit_type).collect();
                assert_eq!(kinds[..2], [NAL_SPS, NAL_PPS], "{kinds:?}");
                assert!(kinds[2..].iter().all(|&k| k == NAL_IDR), "{kinds:?}");
            }
            match self.watcher.decode(&frame) {
                Ok(Some(shown)) => {
                    assert_eq!((shown.width, shown.height), SIZE);
                    let right =
                        self.went_in.iter().rev().any(|was| {
                            card::apart(was, &shown).is_some_and(|(block, _)| block <= 20)
                        });
                    assert!(
                        right,
                        "picture {}: the watcher is shown something that never went in",
                        self.step
                    );
                    (self.lost, dark) = (false, false);
                    self.shown += 1;
                }
                Ok(None) => {}
                Err(_) => self.lost = true,
            }
        }
        self.dark = if dark { self.dark + 1 } else { 0 };
        self.darkest = self.darkest.max(self.dark);
    }

    fn pictures(&mut self, count: u32) {
        for _ in 0..count {
            self.picture();
        }
    }

    /// The card was left, for a reason that says `why`; the processor
    /// encodes, and the watcher was never without a new picture for more
    /// than `dark` pictures in a row.
    fn left(&mut self, why: &str, dark: u32) {
        assert!(!self.encoder.hardware(), "the card still encodes");
        let said = self.trust.left().expect("the card was not left");
        assert!(said.contains(why), "left because: {said}");
        assert!(
            self.darkest <= dark,
            "{} pictures in a row without a new one",
            self.darkest
        );
        // And it goes on: a picture for every picture from here.
        let before = self.shown;
        self.pictures(8);
        assert!(self.shown >= before + 7, "{} of 8", self.shown - before);
        // Not asked again: the next encoder of this share is the
        // processor's without the card being made once more.
        let made = self.made.load(Ordering::SeqCst);
        let next = sharing(&self.cards, &self.trust, SIZE, QUICK);
        assert!(!next.hardware());
        assert_eq!(self.made.load(Ordering::SeqCst), made);
        assert!(made <= 2, "{made} encoders were made of the card");
        assert!(
            self.began.elapsed() < Duration::from_secs(60),
            "it took {:?}",
            self.began.elapsed()
        );
    }

    /// Every encoder made of the card has been let go again, or will be
    /// within a moment (its thread ends by itself).
    fn all_let_go(&self) {
        let until = Instant::now() + Duration::from_secs(10);
        while self.gone.load(Ordering::SeqCst) < self.made.load(Ordering::SeqCst) {
            assert!(Instant::now() < until, "a card's encoder was kept");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// The stream's encoder, from its picture `from` on.
fn stream_from(from: u32, what: impl Fn(Asked) -> Do) -> impl Fn(Asked) -> Do {
    move |asked| {
        if asked.encoder >= 1 && asked.picture >= from {
            what(asked)
        } else {
            Do::Right
        }
    }
}

#[test]
fn a_card_that_works_is_used_and_not_left() {
    let mut bench = Bench::new(|_| Do::Right);
    assert!(bench.encoder.hardware());
    bench.pictures(40);
    assert!(bench.encoder.hardware());
    assert_eq!(bench.trust.left(), None);
    assert_eq!(bench.shown, 40);
    assert_eq!(bench.darkest, 0);
    // One encoder for the trial, one for the stream; the trial's is gone.
    assert_eq!(bench.made.load(Ordering::SeqCst), 2);
    // The size is proven: the next encoder of it is made without a trial.
    let next = sharing(&bench.cards, &bench.trust, SIZE, QUICK);
    assert!(next.hardware());
    assert_eq!(bench.made.load(Ordering::SeqCst), 3);
    // Another size is tried on its own.
    let other = sharing(&bench.cards, &bench.trust, (640, 360), QUICK);
    assert!(other.hardware());
    assert_eq!(bench.made.load(Ordering::SeqCst), 5);
    // Dropping an encoder lets its card's go, without waiting for it.
    drop((next, other));
    let (made, gone) = (bench.made.clone(), bench.gone.clone());
    drop(bench);
    let until = Instant::now() + Duration::from_secs(10);
    while gone.load(Ordering::SeqCst) < made.load(Ordering::SeqCst) {
        assert!(Instant::now() < until, "a card's encoder was kept");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn what_a_card_says_of_itself_is_not_what_goes_out() {
    // A card that calls its stream plain baseline of level 6.2: what it
    // made is constrained baseline all the same, and goes out saying so,
    // at the level of its size.
    let mut bench = Bench::new(|_| Do::Says([66, 0x00, 62]));
    let picture = card::pattern(SIZE.0, SIZE.1, 5);
    let frame = encode(&mut bench.encoder, &picture, true);
    let sps = nal::units(&frame).next().unwrap();
    assert_eq!(sps[..4], [0x67, 66, 0xc0, 31]);
    assert_eq!(nal::sps_size(sps), Ok((336, 192)));
    assert_eq!(nal::sps_colour(sps), crate::Colour::default());
    let shown = bench.watcher.decode(&frame).unwrap().unwrap();
    assert_eq!((shown.width, shown.height), SIZE);
    assert!(card::apart(&picture, &shown).unwrap().0 <= 20);
    bench.pictures(10);
    assert!(bench.encoder.hardware());
}

#[test]
fn a_card_that_is_late_or_leaves_pictures_out_is_used() {
    // Two pictures late, always.
    let mut bench = Bench::new(|_| Do::Late(2));
    bench.pictures(30);
    assert!(bench.encoder.hardware(), "{:?}", bench.trust.left());
    assert_eq!(bench.shown, 28);
    // Nothing for a while, less than the bound, and then on.
    let quiet = MAX_SILENT - 1;
    let mut bench = Bench::new(stream_from(10, move |asked| {
        if asked.picture < 10 + quiet {
            Do::Nothing
        } else {
            Do::Right
        }
    }));
    bench.pictures(30);
    assert!(bench.encoder.hardware(), "{:?}", bench.trust.left());
    assert_eq!(bench.shown, 30 - quiet);
    assert_eq!(bench.darkest, quiet);
}

#[test]
fn a_card_that_is_not_there_is_asked_again_and_never_left() {
    let mut bench = Bench::with(|_| Do::Right, true, QUICK);
    assert!(!bench.encoder.hardware());
    bench.pictures(10);
    assert_eq!(bench.shown, 10);
    // No encoder for such pictures is nothing a card did wrong.
    assert_eq!(bench.trust.left(), None);
    assert_eq!(bench.made.load(Ordering::SeqCst), 1);
}

#[test]
fn a_card_that_fails_is_left() {
    // At its first picture: the trial ends there.
    let mut bench = Bench::new(|_| Do::Fail);
    bench.pictures(5);
    bench.left("the stand-in fails", 1);
    assert_eq!(bench.made.load(Ordering::SeqCst), 1);
    // At the stream's first picture.
    let mut bench = Bench::new(stream_from(0, |_| Do::Fail));
    bench.pictures(5);
    bench.left("the stand-in fails", 1);
    // In the middle of a stream: the picture it failed at is a whole one
    // from the processor.
    let mut bench = Bench::new(stream_from(12, |_| Do::Fail));
    bench.pictures(12);
    assert!(bench.encoder.hardware());
    bench.pictures(8);
    bench.left("the stand-in fails", 1);
    assert_eq!(bench.shown, 28);
    bench.all_let_go();
}

#[test]
fn a_card_that_says_nothing_for_ever_is_left() {
    // From its first picture.
    let mut bench = Bench::new(|_| Do::Nothing);
    bench.pictures(5);
    bench.left("no frame", 1);
    // In the middle of a stream: no frame, no error.
    let mut bench = Bench::new(stream_from(12, |_| Do::Nothing));
    bench.pictures(40);
    bench.left("no frame", MAX_SILENT);
    // Frames, but only for every third picture, would be a stream; none
    // for a long time between is not waited for either.
    let slow = Limits {
        silent_for: Duration::from_millis(50),
        ..QUICK
    };
    let mut bench = Bench::with(stream_from(6, |_| Do::Nothing), false, slow);
    bench.pictures(6);
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(60));
        bench.picture();
    }
    bench.left("no frame", 2);
}

#[test]
fn a_card_that_does_not_come_back_is_left() {
    let quick = Limits {
        answer_within: Duration::from_millis(300),
        ..QUICK
    };
    // In its trial.
    let mut bench = Bench::with(|_| Do::Hang, false, quick);
    bench.pictures(3);
    bench.left("did not come back", 1);
    // In its trial, one that comes back just in time, every time: that is
    // not waited for picture by picture.
    let slow = Limits {
        tried_within: Duration::from_millis(400),
        ..QUICK
    };
    let mut bench = Bench::with(
        |_| {
            std::thread::sleep(Duration::from_millis(250));
            Do::Right
        },
        false,
        slow,
    );
    bench.left("frames in", 1);
    // In the middle of a stream: one picture waits for it, once.
    let mut bench = Bench::with(stream_from(9, |_| Do::Hang), false, quick);
    bench.pictures(9);
    let at = Instant::now();
    bench.picture();
    assert!(at.elapsed() < Duration::from_secs(3), "{:?}", at.elapsed());
    let at = Instant::now();
    bench.pictures(20);
    bench.left("did not come back", 1);
    assert!(at.elapsed() < Duration::from_secs(20), "{:?}", at.elapsed());
    // While it is being made.
    let over = Arc::new(Over::default());
    let waits = over.clone();
    let stuck = Cards::new("a stand-in", move |_, _, _| {
        waits.wait();
        Err("the test is over".into())
    });
    let trust = Arc::new(Trust::new());
    let quick = Limits {
        made_within: Duration::from_millis(200),
        ..QUICK
    };
    let at = Instant::now();
    let mut encoder = sharing(&stuck, &trust, SIZE, quick);
    assert!(at.elapsed() < Duration::from_secs(3));
    assert!(!encoder.hardware());
    assert!(trust.left().unwrap().contains("not made within"));
    let frame = encode(&mut encoder, &card::pattern(SIZE.0, SIZE.1, 0), true);
    assert!(nal::is_keyframe(&frame));
    *over.0.lock().unwrap() = true;
    over.1.notify_all();
}

#[test]
fn a_card_that_panics_is_left() {
    let mut bench = Bench::new(stream_from(7, |_| Do::Panic));
    bench.pictures(20);
    bench.left("it ended", 1);
}

#[test]
fn a_card_whose_frames_are_not_h264_is_left() {
    let noise = |seed: u32, len: usize| -> Vec<u8> {
        let mut s = seed | 1;
        (0..len)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                (s >> 11) as u8
            })
            .collect()
    };
    // Bytes of nothing; and the same behind a start code and the header
    // of a slice.
    let plain = noise(7, 3000);
    let behind = [&[0, 0, 0, 1, 0x41][..], &noise(9, 3000)].concat();
    // Frames with their lengths in front (AVCC), as some encoders make
    // them when not told otherwise.
    let lengths = [&[0, 0, 0x0b, 0xb8, 0x41][..], &noise(11, 2999)].concat();
    for bytes in [plain, behind, lengths] {
        let again = bytes.clone();
        let mut bench = Bench::new(stream_from(8, move |_| Do::Bytes(again.clone())));
        bench.pictures(20);
        bench.left("", MAX_SILENT);
        assert!(bench.shown >= 20 - MAX_SILENT);
        // From the start: the trial ends it.
        let mut bench = Bench::new(move |_| Do::Bytes(bytes.clone()));
        bench.pictures(3);
        bench.left("at its trial", 1);
    }
}

#[test]
fn a_card_whose_frames_are_cut_off_or_too_large_is_left() {
    // Cut off at every eighth of a frame, keyframes and others.
    for share in (0..256).step_by(32) {
        for at in [0, 9] {
            let mut bench = Bench::new(stream_from(at, move |asked| {
                if asked.picture == at {
                    Do::Cut(share)
                } else {
                    Do::Right
                }
            }));
            bench.pictures(24);
            // Either the cut was seen and the card left, or what was
            // left of the frame was a frame (cut at nothing: no frame,
            // once). Whatever it was, the watcher saw no wrong picture
            // (`Bench::picture`) and was not long without one.
            assert!(
                bench.darkest <= 2,
                "cut at {share}/256 of picture {at}: {} without",
                bench.darkest
            );
            if share > 0 {
                bench.left("", 2);
            }
        }
    }
    // More than a frame may be.
    let mut large = vec![0, 0, 0, 1, 0x41];
    large.resize(MAX_FRAME_BYTES + 1, 0x55);
    let mut bench = Bench::new(stream_from(5, move |_| Do::Bytes(large.clone())));
    bench.pictures(12);
    bench.left("too large", 1);
}

#[test]
fn a_card_whose_stream_is_another_is_left() {
    // Another size.
    let mut bench = Bench::new(stream_from(6, |_| Do::OtherSize));
    bench.pictures(12);
    bench.left("macroblocks", 1);
    let mut bench = Bench::new(|_| Do::OtherSize);
    bench.pictures(3);
    bench.left("macroblocks", 1);
    // Main and High profile, whatever the flags.
    for says in [[77, 0x40, 31], [100, 0, 40], [88, 0xc0, 31], [244, 0, 51]] {
        let mut bench = Bench::new(stream_from(6, move |_| Do::Says(says)));
        bench.pictures(6);
        // Someone asks for a whole picture, which says what it is.
        bench.lost = true;
        bench.pictures(6);
        bench.left("baseline profile", 1);
        let mut bench = Bench::new(move |_| Do::Says(says));
        bench.pictures(3);
        bench.left("baseline profile", 1);
    }
    // Whole pictures without parameter sets, from the first on.
    let mut bench = Bench::new(|_| Do::NoSets);
    bench.pictures(3);
    bench.left("without parameter sets", 1);
}

#[test]
fn parameter_sets_a_card_said_once_go_with_every_whole_picture() {
    // A card that writes its sets in front of its first picture only:
    // that is a stream, and what goes out has them every time
    // (`Bench::picture` looks).
    let mut bench = Bench::new(|asked| {
        if asked.picture == 0 {
            Do::Right
        } else {
            Do::NoSets
        }
    });
    bench.pictures(6);
    // The watcher loses a frame and asks.
    bench.lost = true;
    bench.pictures(6);
    assert!(bench.encoder.hardware(), "{:?}", bench.trust.left());
    assert_eq!(bench.shown, 12);
}

#[test]
fn a_card_that_makes_no_whole_picture_when_asked_is_left() {
    // The trial asks for one.
    let mut bench = Bench::new(|_| Do::NotWhole);
    bench.pictures(3);
    bench.left("no whole picture", 1);
    // A card that made them at its trial and makes none later: someone
    // begins to watch (or lost a frame) and asks.
    let mut bench = Bench::new(stream_from(0, |_| Do::NotWhole));
    bench.pictures(10);
    assert!(bench.encoder.hardware());
    let mut late = Decoder::new().unwrap();
    let mut asked = true;
    let mut seen = None;
    for n in 0..WHOLE_WITHIN + 2 {
        let picture = card::pattern(SIZE.0, SIZE.1, 5000 + n);
        let frame = encode(&mut bench.encoder, &picture, asked);
        // The share goes on asking while one is owed.
        assert_eq!(bench.encoder.owes_whole(), bench.encoder.hardware(), "{n}");
        asked = false;
        if let Ok(Some(shown)) = late.decode(&frame) {
            assert!(card::apart(&picture, &shown).unwrap().0 <= 20);
            seen.get_or_insert(n);
        }
    }
    assert_eq!(seen, Some(WHOLE_WITHIN), "pictures until the late one saw");
    assert!(bench.trust.left().unwrap().contains("no whole picture"));
    assert!(!bench.encoder.hardware());
}

#[test]
fn a_card_that_shows_another_picture_fails_its_trial() {
    let mut bench = Bench::new(|_| Do::OtherPicture);
    bench.pictures(3);
    bench.left("not what went in", 1);
    // One picture of the trial is enough.
    let mut bench = Bench::new(|asked| {
        if asked.encoder == 0 && asked.picture == 3 {
            Do::OtherPicture
        } else {
            Do::Right
        }
    });
    bench.pictures(3);
    bench.left("not what went in", 1);
}

/// Encoders come and go faster than a driver lets go of them: no more than
/// [`MAX_THREADS`] threads hold one at a time, the processor encodes until
/// one has ended, and that is not held against the card.
#[test]
fn threads_that_do_not_end_do_not_pile_up() {
    let over = Arc::new(Over::default());
    struct Slow(Encoder, Arc<Over>);
    impl Drop for Slow {
        fn drop(&mut self) {
            self.1.wait();
        }
    }
    impl Card for Slow {
        fn encode(
            &mut self,
            picture: &I420,
            keyframe: bool,
            _: f32,
            _: u32,
        ) -> Result<Vec<u8>, String> {
            self.0.encode_i420(picture, keyframe)
        }
    }
    let made: Arc<AtomicUsize> = Arc::default();
    let cards = {
        let (over, made) = (over.clone(), made.clone());
        Cards::new("a stand-in", move |stream, fps, bitrate| {
            made.fetch_add(1, Ordering::SeqCst);
            let encoder =
                Encoder::steady(stream.width, stream.height, fps, bitrate, Content::Motion)?;
            Ok(Box::new(Slow(encoder, over.clone())) as Box<dyn Card>)
        })
    };
    let trust = Arc::new(Trust::new());
    let mut on_the_card = 0;
    for _ in 0..12 {
        on_the_card += u32::from(sharing(&cards, &trust, SIZE, QUICK).hardware());
    }
    // One for the trial, the rest for streams.
    assert_eq!(made.load(Ordering::SeqCst), MAX_THREADS);
    assert_eq!(on_the_card as usize, MAX_THREADS - 1);
    assert_eq!(trust.left(), None);
    // Once they are let go of, the card is asked again.
    *over.0.lock().unwrap() = true;
    over.1.notify_all();
    let until = Instant::now() + Duration::from_secs(10);
    while !sharing(&cards, &trust, SIZE, QUICK).hardware() {
        assert!(Instant::now() < until, "the threads stay");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// What the trial costs and how close OpenH264 comes to its pictures, at
/// the sizes a share has. `cargo test --release -p schatter-video --lib
/// trial -- --nocapture` prints it.
#[test]
fn the_trial_passes_a_working_encoder_at_every_size() {
    let sizes = [
        (16, 16),
        (130, 98),
        (328, 184),
        (640, 360),
        (1280, 720),
        (1366, 768),
        (1920, 1080),
        (2560, 1440),
        (3840, 2160),
    ];
    for content in [Content::Sharp, Content::Motion] {
        for (width, height) in sizes {
            // How far OpenH264's pictures are from the trial's.
            let mut encoder = Encoder::with(width, height, 30.0, 20_000_000, content).unwrap();
            let mut decoder = Decoder::new().unwrap();
            let (mut worst, mut all) = (0, 0);
            for step in 0..4 {
                let picture = card::pattern(width, height, step);
                let frame = encoder.encode(&picture, step == 2).unwrap();
                if frame.is_empty() {
                    continue;
                }
                let shown = decoder.decode(&frame).unwrap().unwrap();
                let (block, whole) = card::apart(&picture, &shown).unwrap();
                (worst, all) = (worst.max(block), all.max(whole));
            }
            assert!(worst <= 8 && all <= 4, "{width}x{height}: {worst}, {all}");
            // And the trial itself, with the stream's first picture.
            let gone: Arc<AtomicUsize> = Arc::default();
            let over = Arc::new(Over::default());
            let cards = {
                let (gone, over) = (gone.clone(), over.clone());
                Cards::new("a stand-in", move |stream, fps, bitrate| {
                    let Stream { width, height } = stream;
                    Ok(Box::new(StandIn {
                        inner: Encoder::steady(width, height, fps, bitrate, content)?,
                        other: Encoder::with(16, 16, fps, bitrate, content)?,
                        plan: Arc::new(|_| Do::Right),
                        encoder: 0,
                        picture: 0,
                        late: VecDeque::new(),
                        over: over.clone(),
                        gone: gone.clone(),
                    }) as Box<dyn Card>)
                })
            };
            let trust = Arc::new(Trust::new());
            let at = Instant::now();
            let mut encoder = sharing(
                &cards,
                &trust,
                (width, height),
                Limits {
                    made_within: Duration::from_secs(20),
                    answer_within: Duration::from_secs(20),
                    silent_for: Duration::from_secs(20),
                    tried_within: Duration::from_secs(60),
                },
            );
            let took = at.elapsed();
            assert!(encoder.hardware(), "{width}x{height}: {:?}", trust.left());
            let picture = card::pattern(width, height, 77);
            let at = Instant::now();
            let frame = encode(&mut encoder, &picture, true);
            let first = at.elapsed();
            let at = Instant::now();
            for step in 0..10 {
                let _ = encode(
                    &mut encoder,
                    &card::pattern(width, height, 78 + step),
                    false,
                );
            }
            assert!(nal::is_keyframe(&frame));
            println!(
                "{content:?} {width}x{height}: worst block {worst}, picture {all} of 255 apart; \
                 trial {:.0} ms, first picture {:.1} ms, then {:.1} ms a picture with its pattern",
                took.as_secs_f64() * 1000.0,
                first.as_secs_f64() * 1000.0,
                at.elapsed().as_secs_f64() * 100.0,
            );
        }
    }
}

/// What stands around every frame of a card costs: the copy of the
/// picture for the card's thread, the check, and this client's decoder.
/// `cargo test --release -p schatter-video --lib costs -- --nocapture`
/// prints it.
#[test]
fn what_the_guard_costs_a_frame() {
    use crate::foreign::Foreign;
    for (width, height) in [(1280u32, 720u32), (1920, 1080), (2560, 1440)] {
        // All of the picture moves; a corner of it moves; nothing does.
        for (name, moves) in [("all moves", 2), ("a corner moves", 1), ("still", 0)] {
            let mut encoder =
                Encoder::with(width, height, 30.0, 6_000_000, Content::Motion).unwrap();
            let mut foreign = Foreign::new(Stream { width, height });
            let mut decoder = Decoder::new().unwrap();
            let ground = card::pattern(width, height, 0);
            let (mut copy, mut check, mut decode) =
                (Duration::ZERO, Duration::ZERO, Duration::ZERO);
            let mut spare = Vec::new();
            let (mut frames, mut bytes) = (0u32, 0usize);
            for step in 0..20u32 {
                let picture = match moves {
                    2 => card::pattern(width, height, step),
                    1 => {
                        let mut picture = ground.clone();
                        let corner = card::pattern(width / 4, height / 4, step);
                        for (y, row) in corner.bgra.chunks(width as usize).enumerate() {
                            let at = y * width as usize * 4;
                            picture.bgra[at..at + row.len()].copy_from_slice(row);
                        }
                        picture
                    }
                    _ => ground.clone(),
                };
                let picture = i420(&picture);
                let raw = encoder.encode_i420(&picture, false).unwrap();
                if raw.is_empty() {
                    continue;
                }
                let at = Instant::now();
                spare.clear();
                spare.extend_from_slice(&picture.data);
                copy += at.elapsed();
                let at = Instant::now();
                let frame = foreign.checked(&raw).unwrap();
                check += at.elapsed();
                let at = Instant::now();
                decoder.decode_with(&frame.bytes, |_| ()).unwrap();
                decode += at.elapsed();
                // The first is a whole picture; what follows is what a
                // share mostly sends.
                if step == 0 {
                    (copy, check, decode) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
                } else {
                    frames += 1;
                    bytes += raw.len();
                }
            }
            let ms = |d: Duration| d.as_secs_f64() * 1000.0 / f64::from(frames.max(1));
            println!(
                "{width}x{height}, {name}: copy {:.2} ms, check {:.3} ms, decode {:.2} ms a frame \
                 ({} bytes a frame)",
                ms(copy),
                ms(check),
                ms(decode),
                bytes / frames.max(1) as usize
            );
        }
    }
}
