//! A graphics card's encoder, kept where it can do no harm: VA-API's under
//! Linux (`vaapi.rs`), Media Foundation's under Windows (`mf.rs`).
//!
//! A card's encoder is a driver nobody here has run. Whatever it does,
//! whoever watches is to see a correct picture, at worst one encoded on
//! the processor. Four things stand between a card and the person
//! watching, and [`crate::encode_or_fall_back`] leaves the card for
//! OpenH264 at the first that fails:
//!
//! - **A thread of its own** (`share-card`, [`Apart`]). The card's
//!   encoder is made, called and let go there, and the share waits for it
//!   only so long ([`Limits`]): a call into a driver that does not return
//!   holds up that thread and nothing else. It ends when its encoder is
//!   let go or, if it hangs, never; then the card is not asked again
//!   ([`Trust`]). At most [`MAX_THREADS`] such threads are there at once,
//!   those still letting go of their encoder counted.
//! - **A trial** ([`prove`]). Before a card encodes a size for the first
//!   time in this process, an encoder of it, made for the trial alone,
//!   is handed made-up pictures; what it makes of them is decoded by
//!   this client's own [`Decoder`] and compared with what went in.
//! - **A check of every frame** ([`Foreign`], `foreign.rs`) before it goes
//!   out: the stream this client sends, and nothing else.
//! - **This client's decoder** on every frame before it goes out: what
//!   it does not decode, nobody is sent.
//!
//! And an end to waiting: a card that hands back no frame for
//! [`MAX_SILENT`] pictures in a row (or for [`Limits::silent_for`]), or no
//! whole picture within [`WHOLE_WITHIN`] frames of being asked, is left
//! too.
//!
//! Tests put a stand-in in the card's place through [`Cards`]
//! (`card_stand_in.rs`, and `mft.rs` for Media Foundation's protocol).
//! Nothing of that is public but the latter's script, which is OpenH264: a
//! program built from this crate has no way to name another card than the
//! system's own.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::codec::{MAX_BITRATE, MIN_BITRATE, checked_size};
use crate::foreign::Foreign;
use crate::headers::Stream;
use crate::{Decoder, Encode, I420, Picture, bgra_to_i420};

/// A graphics card's encoder for pictures of one size. Made, called and
/// let go on the `share-card` thread alone, so it need not be `Send`.
pub(crate) trait Card {
    /// As [`Encode::encode_i420`], at the rates of the moment (held to
    /// their ranges already); an empty `Vec` where no frame came. What
    /// comes back is not trusted: [`Guarded`] holds it to the stream.
    fn encode(
        &mut self,
        picture: &I420,
        keyframe: bool,
        fps: f32,
        bitrate_bps: u32,
    ) -> Result<Vec<u8>, String>;
}

/// Makes a card's encoder for a stream, pictures a second and bits a
/// second. Called on the `share-card` thread.
type Make = dyn Fn(Stream, f32, u32) -> Result<Box<dyn Card>, String> + Send + Sync;

/// A way to a graphics card's encoders, and what it is called.
#[derive(Clone)]
pub(crate) struct Cards {
    pub name: &'static str,
    pub make: Arc<Make>,
}

impl Cards {
    pub fn new(
        name: &'static str,
        make: impl Fn(Stream, f32, u32) -> Result<Box<dyn Card>, String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            name,
            make: Arc::new(make),
        }
    }

    /// This system's, if it has one this crate knows.
    pub fn system() -> Option<Self> {
        #[cfg(target_os = "linux")]
        return Some(Self::new("VA-API", |stream, fps, bitrate| {
            crate::vaapi::Vaapi::new(stream, fps, bitrate).map(|card| Box::new(card) as _)
        }));
        #[cfg(windows)]
        return Some(Self::new("Media Foundation", |stream, fps, bitrate| {
            crate::mf::open(stream, fps, bitrate).map(|card| Box::new(card) as _)
        }));
        #[cfg(not(any(target_os = "linux", windows)))]
        None
    }
}

/// Pictures in a row for which a card may hand back no frame. A card
/// that holds a bit rate leaves a picture out now and then, and one that
/// works on its own time is a picture or two late; neither is silent for
/// five.
pub(crate) const MAX_SILENT: u32 = 5;

/// Frames a card may hand back, after a whole picture was asked for,
/// before one of them is whole: those it had begun before (Media
/// Foundation's are followed 4 deep, `mft.rs`), those a forced one takes
/// to be asked for again, and some more.
pub(crate) const WHOLE_WITHIN: u32 = 10;

/// The `share-card` threads there may be at once: the encoder at work,
/// that of a trial, and those of a size before them that a driver is slow
/// to let go of. Beyond, the processor encodes until one has ended.
pub(crate) const MAX_THREADS: usize = 4;

/// How long a card is waited for.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    /// For its encoder to be made.
    pub made_within: Duration,
    /// For the answer to one picture.
    pub answer_within: Duration,
    /// For a frame, where two pictures or more brought none.
    pub silent_for: Duration,
    /// For the whole of a trial, from the moment its encoder is made: a
    /// card that answers each picture only just in time would hold up the
    /// first picture of a share for that many times as long.
    pub tried_within: Duration,
}

impl Limits {
    pub const USUAL: Limits = Limits {
        made_within: Duration::from_secs(3),
        answer_within: Duration::from_secs(1),
        silent_for: Duration::from_secs(2),
        tried_within: Duration::from_secs(4),
    };
}

/// Why there is no card's encoder.
#[derive(Debug)]
pub(crate) enum Refused {
    /// There is none for such pictures: nothing went wrong.
    None(String),
    /// It did what a working encoder does not: it is left.
    Left(String),
}

struct Job {
    picture: I420,
    keyframe: bool,
    fps: f32,
    bitrate: u32,
}

struct Answer {
    frame: Result<Vec<u8>, String>,
    /// The picture's memory, for the next one.
    back: I420,
}

/// Counts a `share-card` thread out when it ends, however it ends.
struct Leaving(Arc<AtomicUsize>);

impl Drop for Leaving {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A card's encoder on the `share-card` thread. Dropping this lets the
/// thread end by itself: nobody waits for it, since letting go of a
/// card's encoder is a call into its driver too.
struct Apart {
    jobs: SyncSender<Job>,
    answers: Receiver<Answer>,
    spare: Option<I420>,
    answer_within: Duration,
}

impl Apart {
    fn start(
        cards: &Cards,
        trust: &Trust,
        stream: Stream,
        fps: f32,
        bitrate: u32,
        limits: Limits,
    ) -> Result<Self, Refused> {
        if trust.threads.fetch_add(1, Ordering::SeqCst) >= MAX_THREADS {
            trust.threads.fetch_sub(1, Ordering::SeqCst);
            return Err(Refused::None(
                "the graphics card's encoders are still closing".into(),
            ));
        }
        let leaving = Leaving(trust.threads.clone());
        // One job and one answer at a time: neither queue ever holds more
        // than one, since each picture is answered before the next goes.
        let (jobs, todo) = sync_channel::<Job>(1);
        let (done, answers) = sync_channel::<Answer>(1);
        let (made, was_made) = sync_channel::<Result<(), String>>(1);
        let make = cards.make.clone();
        std::thread::Builder::new()
            .name("share-card".into())
            .spawn(move || {
                // Named first, so let go of last: a card's encoder that
                // is still being let go of counts.
                let _leaving = leaving;
                let mut card = match make(stream, fps, bitrate) {
                    Ok(card) => card,
                    Err(why) => {
                        let _ = made.send(Err(why));
                        return;
                    }
                };
                if made.send(Ok(())).is_err() {
                    return;
                }
                // Until whoever holds the other ends lets go of them.
                while let Ok(job) = todo.recv() {
                    let frame = card.encode(&job.picture, job.keyframe, job.fps, job.bitrate);
                    let answer = Answer {
                        frame,
                        back: job.picture,
                    };
                    if done.send(answer).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| Refused::None(format!("no thread for the card's encoder: {e}")))?;
        match was_made.recv_timeout(limits.made_within) {
            Ok(Ok(())) => Ok(Self {
                jobs,
                answers,
                spare: None,
                answer_within: limits.answer_within,
            }),
            Ok(Err(why)) => Err(Refused::None(why)),
            Err(RecvTimeoutError::Timeout) => Err(Refused::Left(format!(
                "it was not made within {} ms",
                limits.made_within.as_millis()
            ))),
            Err(RecvTimeoutError::Disconnected) => {
                Err(Refused::Left("it ended while it was made".into()))
            }
        }
    }

    fn encode(
        &mut self,
        picture: &I420,
        keyframe: bool,
        fps: f32,
        bitrate: u32,
    ) -> Result<Vec<u8>, String> {
        // A copy: the thread may never come back, and must not hold what
        // the share goes on with. Its memory comes back with the answer.
        let mut copy = self.spare.take().unwrap_or_default();
        copy.width = picture.width;
        copy.height = picture.height;
        copy.data.clear();
        copy.data.extend_from_slice(&picture.data);
        let job = Job {
            picture: copy,
            keyframe,
            fps,
            bitrate,
        };
        if self.jobs.try_send(job).is_err() {
            return Err("it takes no more pictures".into());
        }
        match self.answers.recv_timeout(self.answer_within) {
            Ok(Answer { frame, back }) => {
                self.spare = Some(back);
                frame
            }
            Err(RecvTimeoutError::Timeout) => Err(format!(
                "it did not come back from a picture within {} ms",
                self.answer_within.as_millis()
            )),
            Err(RecvTimeoutError::Disconnected) => Err("it ended".into()),
        }
    }
}

/// A card's encoder with everything of the list above around it but the
/// trial. What it does wrong is an `Err` from [`Encode::encode_i420`], the
/// end of it, and of the card in its [`Trust`].
pub(crate) struct Guarded {
    apart: Apart,
    foreign: Foreign,
    decoder: Decoder,
    trust: Arc<Trust>,
    name: &'static str,
    size: (u32, u32),
    fps: f32,
    bitrate: u32,
    /// Why it ended, once it did.
    ended: Option<String>,
    /// A whole picture was asked for and has not come, and how many
    /// frames came since.
    owed: bool,
    owed_for: u32,
    /// Pictures in a row that brought no frame, and since when.
    silent: u32,
    silent_since: Option<Instant>,
    silent_for: Duration,
}

impl Guarded {
    /// Sizes and rates are held to what every encoder is held to, so that
    /// OpenH264 can go on wherever a card stops.
    pub fn start(
        cards: &Cards,
        trust: &Arc<Trust>,
        (width, height): (u32, u32),
        fps: f32,
        bitrate_bps: u32,
        limits: Limits,
    ) -> Result<Self, Refused> {
        let fps = checked_size(width, height, fps).map_err(Refused::None)?;
        let bitrate = bitrate_bps.clamp(MIN_BITRATE, MAX_BITRATE);
        let decoder = Decoder::new().map_err(Refused::None)?;
        let stream = Stream { width, height };
        Ok(Self {
            apart: Apart::start(cards, trust, stream, fps, bitrate, limits)?,
            foreign: Foreign::new(stream),
            decoder,
            trust: trust.clone(),
            name: cards.name,
            size: (width, height),
            fps,
            bitrate,
            ended: None,
            owed: false,
            owed_for: 0,
            silent: 0,
            silent_since: None,
            silent_for: limits.silent_for,
        })
    }

    /// One picture: the frame as it is sent, or empty where none came;
    /// what this client's decoder makes of it is handed to `show`.
    fn encode_shown<R>(
        &mut self,
        picture: &I420,
        keyframe: bool,
        show: impl FnOnce(crate::Yuv<'_>) -> R,
    ) -> Result<(Vec<u8>, Option<R>), String> {
        self.owed |= keyframe;
        let raw = self
            .apart
            .encode(picture, keyframe, self.fps, self.bitrate)?;
        let frame = self.foreign.checked(&raw)?;
        if frame.bytes.is_empty() {
            self.silent += 1;
            let since = *self.silent_since.get_or_insert_with(Instant::now);
            if self.silent >= MAX_SILENT || (self.silent >= 2 && since.elapsed() >= self.silent_for)
            {
                return Err(format!(
                    "it handed back no frame for {} pictures",
                    self.silent
                ));
            }
            return Ok((Vec::new(), None));
        }
        (self.silent, self.silent_since) = (0, None);
        // What this client's own decoder does not make a picture of this
        // size of, nobody is sent.
        let shown = self
            .decoder
            .decode_with(&frame.bytes, |yuv| ((yuv.width, yuv.height), show(yuv)))
            .map_err(|why| format!("this client's decoder does not take its frame: {why}"))?;
        let shown = match shown {
            Some((size, shown)) if size == self.size => shown,
            Some(((w, h), _)) => return Err(format!("its frame is a picture of {w}x{h}")),
            None => return Err("its frame is no picture to this client's decoder".into()),
        };
        if frame.keyframe {
            (self.owed, self.owed_for) = (false, 0);
        } else if self.owed {
            self.owed_for += 1;
            if self.owed_for > WHOLE_WITHIN {
                return Err(format!(
                    "it made no whole picture within {WHOLE_WITHIN} frames of being asked"
                ));
            }
        }
        Ok((frame.bytes, Some(shown)))
    }
}

impl Encode for Guarded {
    fn size(&self) -> (u32, u32) {
        self.size
    }

    fn bitrate(&self) -> u32 {
        self.bitrate
    }

    fn fps(&self) -> f32 {
        self.fps
    }

    /// Goes to the card with the next picture, without a keyframe.
    fn set_bitrate(&mut self, bitrate_bps: u32) -> Result<(), String> {
        self.bitrate = bitrate_bps.clamp(MIN_BITRATE, MAX_BITRATE);
        Ok(())
    }

    /// Goes to the card with the next picture.
    fn set_fps(&mut self, fps: f32) -> Result<(), String> {
        if !fps.is_finite() {
            return Err("frame rate is not a number".into());
        }
        self.fps = fps.clamp(1.0, 60.0);
        Ok(())
    }

    fn encode_i420(&mut self, frame: &I420, keyframe: bool) -> Result<Vec<u8>, String> {
        // The caller's mistake, not the card's.
        if (frame.width, frame.height) != self.size {
            return Err(format!(
                "picture is {}x{}, the encoder takes {}x{}",
                frame.width, frame.height, self.size.0, self.size.1
            ));
        }
        if frame.planes().0.is_empty() {
            return Err("the picture's bytes do not match its size".into());
        }
        if let Some(why) = &self.ended {
            return Err(why.clone());
        }
        match self.encode_shown(frame, keyframe, |_| ()) {
            Ok((bytes, _)) => Ok(bytes),
            Err(why) => {
                self.trust.leave(&why);
                self.ended = Some(why.clone());
                Err(why)
            }
        }
    }

    fn hardware(&self) -> bool {
        true
    }

    fn name(&self) -> &'static str {
        self.name
    }

    fn owes_whole(&self) -> bool {
        self.owed
    }
}

/// What this process knows of its graphics card's encoder: that it was
/// left (it is not asked again until the program is started anew, so a
/// share does not go to and fro between card and processor), and the
/// sizes it proved itself at.
pub(crate) struct Trust {
    known: Mutex<Known>,
    /// The `share-card` threads there are.
    threads: Arc<AtomicUsize>,
}

struct Known {
    left: Option<String>,
    /// A size, and how far from what went in the worst block of its
    /// trial was shown ([`apart`]).
    proven: VecDeque<((u32, u32), u64)>,
}

/// Sizes remembered as proven; past these the oldest is tried again when
/// it comes back.
const MAX_PROVEN: usize = 32;

impl Trust {
    pub fn new() -> Self {
        Self {
            known: Mutex::new(Known {
                left: None,
                proven: VecDeque::new(),
            }),
            threads: Arc::default(),
        }
    }

    /// The process's own.
    pub fn global() -> Arc<Trust> {
        static GLOBAL: OnceLock<Arc<Trust>> = OnceLock::new();
        GLOBAL.get_or_init(|| Arc::new(Trust::new())).clone()
    }

    fn known(&self) -> std::sync::MutexGuard<'_, Known> {
        // Nothing panics while it is held; if something did, what is
        // known is still true.
        self.known.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Why the card was left, if it was.
    pub fn left(&self) -> Option<String> {
        self.known().left.clone()
    }

    /// The card is left, for good. The first reason is the one kept.
    pub fn leave(&self, why: &str) {
        let mut known = self.known();
        if known.left.is_none() {
            known.left = Some(why.chars().take(300).collect());
        }
    }

    /// Whether the card proved itself at this size, and how closely
    /// (the worst block of its trial, of 255).
    pub fn proven(&self, size: (u32, u32)) -> Option<u64> {
        let known = self.known();
        let found = known.proven.iter().find(|(proven, _)| *proven == size);
        found.map(|(_, worst)| *worst)
    }

    fn proved(&self, size: (u32, u32), worst: u64) {
        let mut known = self.known();
        if !known.proven.iter().any(|(proven, _)| *proven == size) {
            if known.proven.len() >= MAX_PROVEN {
                known.proven.pop_front();
            }
            known.proven.push_back((size, worst));
        }
    }
}

/// A card's encoder for a stream of this size, proven at it: by a trial
/// now, if this process has not seen one pass at this size. `Err`: why
/// the processor encodes instead. A card that is there and fails is left
/// in `trust`.
pub(crate) fn begin(
    cards: &Cards,
    trust: &Arc<Trust>,
    size: (u32, u32),
    fps: f32,
    bitrate: u32,
    limits: Limits,
) -> Result<Guarded, String> {
    if let Some(why) = trust.left() {
        return Err(format!("the graphics card's encoder was left ({why})"));
    }
    let leave = |why: String| {
        log::warn!("the graphics card's encoder is left for the processor: {why}");
        trust.leave(&why);
        format!("the graphics card's encoder was left ({why})")
    };
    let (width, height) = size;
    if trust.proven(size).is_none() {
        let at = Instant::now();
        match prove(cards, trust, size, fps, limits) {
            Ok(worst) => {
                trust.proved(size, worst);
                log::info!(
                    "the graphics card's encoder proved itself at {width}x{height} in {} ms \
                     (its worst block {worst} of 255 from what went in, {BLOCK_APART} allowed)",
                    at.elapsed().as_millis()
                );
            }
            Err(Refused::None(why)) => return Err(why),
            Err(Refused::Left(why)) => {
                return Err(leave(format!("at its trial of {width}x{height}: {why}")));
            }
        }
    }
    match Guarded::start(cards, trust, size, fps, bitrate, limits) {
        Ok(card) => Ok(card),
        Err(Refused::None(why)) => Err(why),
        Err(Refused::Left(why)) => Err(leave(why)),
    }
}

/// Frames of a trial that have to be what went in.
const TRIAL_FRAMES: u32 = 4;
/// The picture of a trial at which a whole one is asked for again.
const TRIAL_WHOLE_AT: u32 = 2;
/// Pictures a trial hands over at most: [`TRIAL_FRAMES`], and those a
/// card may be late or leave out.
const TRIAL_PICTURES: u32 = 12;

/// The bit rate of a trial: enough that a working encoder shows the
/// trial's pictures closely, whatever the share was asked for (12 bits a
/// second for each pixel: 25 Mbit/s at 1920 by 1080).
fn trial_bitrate(width: u32, height: u32) -> u32 {
    width
        .saturating_mul(height)
        .saturating_mul(12)
        .clamp(2_000_000, MAX_BITRATE)
}

/// The trial: an encoder of the card's, made for it alone, is handed
/// made-up pictures of the stream's size ([`pattern`]), one of them
/// asked for as a whole one. Each frame it hands back passes what every
/// frame passes ([`Guarded`]), and what this client's decoder shows of it
/// has to be one of the pictures handed over and not yet shown, in their
/// order ([`close`]). The encoder is let go afterwards, with whatever it
/// had not handed back: the stream begins with a fresh one. `Ok`: how far
/// from what went in the worst block was shown.
fn prove(
    cards: &Cards,
    trust: &Arc<Trust>,
    size: (u32, u32),
    fps: f32,
    limits: Limits,
) -> Result<u64, Refused> {
    let (width, height) = size;
    let bitrate = trial_bitrate(width, height);
    let mut card = Guarded::start(cards, trust, size, fps, bitrate, limits)?;
    let began = Instant::now();
    let mut waiting: VecDeque<u32> = VecDeque::new();
    let (mut proven, mut worst) = (0, 0);
    for step in 0..TRIAL_PICTURES {
        let picture = pattern(width, height, step);
        let data = bgra_to_i420(&picture.bgra, width, height).map_err(Refused::None)?;
        let handed = I420 {
            width,
            height,
            data,
        };
        let whole = step == 0 || step == TRIAL_WHOLE_AT;
        let (_, shown) = card
            .encode_shown(&handed, whole, |yuv| yuv.to_bgra())
            .map_err(Refused::Left)?;
        waiting.push_back(step);
        let Some(shown) = shown else { continue };
        let shown = shown.map_err(Refused::Left)?;
        // The oldest picture not shown yet, or, where the card left
        // that one out, the next.
        let mut found = false;
        while let Some(was) = waiting.pop_front() {
            let went_in = if was == step {
                None
            } else {
                Some(pattern(width, height, was))
            };
            if let Some(block) = close(went_in.as_ref().unwrap_or(&picture), &shown) {
                worst = worst.max(block);
                found = true;
                break;
            }
        }
        if !found {
            return Err(Refused::Left(
                "what its frames show is not what went in".into(),
            ));
        }
        proven += 1;
        if proven >= TRIAL_FRAMES && step > TRIAL_WHOLE_AT && !card.owes_whole() {
            return Ok(worst);
        }
        if began.elapsed() > limits.tried_within {
            return Err(Refused::Left(format!(
                "{proven} frames in {} ms",
                began.elapsed().as_millis()
            )));
        }
    }
    Err(Refused::Left(if card.owes_whole() {
        "it made no whole picture when asked".into()
    } else {
        format!("{proven} frames for {TRIAL_PICTURES} pictures")
    }))
}

/// A triangle wave over `period`, from 0 to 255 and back.
fn wave(at: u32, period: u32) -> u8 {
    let half = period / 2;
    let phase = at % period;
    let up = if phase < half { phase } else { period - phase };
    (up * 255 / half) as u8
}

/// A made-up picture for a trial: slopes of red, green and blue of
/// different lengths, which move with every `step` by more than a
/// macroblock. Smooth, so that an encoder that works shows it closely at
/// any size; coloured all over, so that swapped or misread colours show;
/// different everywhere from the picture before, so that a picture shown
/// late or twice does not pass for this one.
pub(crate) fn pattern(width: u32, height: u32, step: u32) -> Picture {
    let mut bgra = Vec::with_capacity(width as usize * height as usize * 4);
    let (red, green, blue): (Vec<u8>, Vec<u8>, Vec<u8>) = (
        (0..width).map(|x| wave(x * 2 + step * 96, 640)).collect(),
        (0..height).map(|y| wave(y * 2 + step * 80, 448)).collect(),
        (0..width + height)
            .map(|d| wave(d + step * 112, 512))
            .collect(),
    );
    for y in 0..height as usize {
        for x in 0..width as usize {
            bgra.extend_from_slice(&[blue[x + y], green[y], red[x], 255]);
        }
    }
    Picture {
        width,
        height,
        bgra,
    }
}

/// The most the colours of a block of 16 by 16 pixels may differ, on
/// average and of 255, between what went in and what is shown; and the
/// most they may over the whole picture. A working encoder stays far
/// below both on [`pattern`] at a trial's bit rate: OpenH264 is 4 from it
/// at its worst block (`card_stand_in.rs` prints it), and what Media
/// Foundation's own encoder is, the test in `mf.rs` prints
/// (`docs/testing.md` keeps both). An encoder whose picture is another,
/// the one before, upside down, has its colours swapped or rows of
/// something else at an edge is some 60 to 110 from it there.
pub(crate) const BLOCK_APART: u64 = 32;
const PICTURE_APART: u64 = 10;

/// The worst block of 16 by 16 and the whole picture: how far the
/// colours of `shown` are from those of `went_in`, on average, of 255.
/// `None` where they are not pictures of one size.
pub(crate) fn apart(went_in: &Picture, shown: &Picture) -> Option<(u64, u64)> {
    let (w, h) = (went_in.width as usize, went_in.height as usize);
    if (shown.width, shown.height) != (went_in.width, went_in.height)
        || w == 0
        || h == 0
        || went_in.bgra.len() != w * h * 4
        || shown.bgra.len() != w * h * 4
    {
        return None;
    }
    // Blocks of 16 by 16; what is left over at the right and at the
    // bottom belongs to the last of them, so that no block is a few
    // pixels of an edge alone.
    let (across, down) = ((w / 16).max(1), (h / 16).max(1));
    let mut sums = vec![0u64; across];
    let (mut worst, mut all) = (0u64, 0u64);
    let rows = went_in
        .bgra
        .chunks_exact(w * 4)
        .zip(shown.bgra.chunks_exact(w * 4));
    for (y, (a, b)) in rows.enumerate() {
        for (block, (a, b)) in a.chunks(64).zip(b.chunks(64)).enumerate() {
            sums[block.min(across - 1)] += a
                .as_chunks::<4>()
                .0
                .iter()
                .zip(b.as_chunks::<4>().0)
                .map(|(a, b)| {
                    u64::from(a[0].abs_diff(b[0]))
                        + u64::from(a[1].abs_diff(b[1]))
                        + u64::from(a[2].abs_diff(b[2]))
                })
                .sum::<u64>();
        }
        // The last row of a band of blocks: of 16 rows, or of what is
        // left where it is the last band.
        let band = (y / 16).min(down - 1);
        let last = if band == down - 1 {
            y == h - 1
        } else {
            y % 16 == 15
        };
        if last {
            let rows = if band == down - 1 { h - band * 16 } else { 16 } as u64;
            for (block, sum) in sums.iter_mut().enumerate() {
                let columns = if block == across - 1 {
                    w - block * 16
                } else {
                    16
                } as u64;
                worst = worst.max(*sum / (rows * columns * 3));
                all += *sum;
                *sum = 0;
            }
        }
    }
    Some((worst, all / (w as u64 * h as u64 * 3)))
}

/// Whether `shown` is `went_in`, as closely as a working encoder shows
/// it: then how far its worst block is from it.
fn close(went_in: &Picture, shown: &Picture) -> Option<u64> {
    let (block, picture) = apart(went_in, shown)?;
    (block <= BLOCK_APART && picture <= PICTURE_APART).then_some(block)
}
