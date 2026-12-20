//! A graphics card's encoder, kept where it can do no harm.
//!
//! A card's encoder is a driver nobody here has run. Whatever it does,
//! whoever watches is to see a correct picture, at worst one encoded on
//! the processor. Four things stand between a card and the person
//! watching, and [`crate::ScreenEncoder`] leaves the card for OpenH264 at
//! the first that fails:
//!
//! - **A thread of its own** (`share-card`, [`Apart`]). The card's
//!   encoder is made and called there, and the share waits for it only so
//!   long ([`Limits`]): a call into a driver that does not return holds
//!   up that thread and nothing else. It ends when its encoder is let go
//!   or, if it hangs, never; then the card is not asked again
//!   ([`Trust`]), so one such thread is the most there are.
//! - **A trial** ([`prove`]). Before a card encodes a size for the first
//!   time in this process, an encoder of it, made for the trial alone,
//!   is handed made-up pictures; what it makes of them is decoded by
//!   this client's own [`Decoder`] and compared with what went in.
//! - **A check of every frame** ([`Held`]) before it goes out: the
//!   stream this client sends, and nothing else.
//! - **This client's decoder** on every frame before it goes out: what
//!   it does not decode, nobody is sent.
//!
//! And an end to waiting: a card that hands back no frame for
//! [`MAX_SILENT`] pictures in a row (or for [`Limits::silent_for`]), or no
//! whole picture within [`WHOLE_WITHIN`] frames of being asked, is left
//! too.
//!
//! Tests hand [`crate::ScreenEncoder`] a stand-in for the card through
//! [`Maker`] (`stand_in.rs`). Nothing of that is public: a program built
//! from this crate has no way to name another card than Windows' own.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::held::{Held, Stream};
use crate::{Decoded, Decoder, Picture};

/// A graphics card's encoder for pictures of one size, as
/// [`crate::ScreenEncoder`] holds it. Made, called and let go on the
/// `share-card` thread alone, so it need not be `Send`.
pub(crate) trait Card {
    /// As [`crate::Encoder::encode`]; an empty `Vec` where no frame came.
    fn encode(&mut self, picture: &Picture, keyframe: bool) -> Result<Vec<u8>, String>;
    /// As [`crate::Encoder::set_bitrate`].
    fn set_bitrate(&mut self, bitrate_bps: u32);
}

/// Makes a card's encoder for a width, a height, pictures a second and
/// bits a second. Called on the `share-card` thread.
pub(crate) type Maker =
    Arc<dyn Fn(u32, u32, f32, u32) -> Result<Box<dyn Card>, String> + Send + Sync>;

/// Pictures in a row for which a card may hand back no frame. A card
/// that holds a bit rate leaves a picture out now and then, and one that
/// works on its own time is a picture or two late; neither is silent for
/// five.
pub(crate) const MAX_SILENT: u32 = 5;

/// Frames a card may hand back, after a whole picture was asked for,
/// before one of them is whole: those it had begun before (Media
/// Foundation's are held up to 8 deep, `encoder_mf.rs`), and one more.
pub(crate) const WHOLE_WITHIN: u32 = 10;

/// How long a card is waited for.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    /// For its encoder to be made.
    pub made_within: Duration,
    /// For the answer to one picture. Media Foundation's encoder waits
    /// 600 ms at most by itself (`encoder_mf.rs`); past this the driver
    /// has not come back from a call.
    pub answer_within: Duration,
    /// For a frame, where two pictures or more brought none.
    pub silent_for: Duration,
}

impl Limits {
    pub const USUAL: Limits = Limits {
        made_within: Duration::from_secs(3),
        answer_within: Duration::from_secs(1),
        silent_for: Duration::from_secs(2),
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

enum Job {
    Encode(Picture, bool),
    Bitrate(u32),
}

struct Answer {
    frame: Result<Vec<u8>, String>,
    /// The picture's memory, for the next one.
    back: Picture,
}

/// A card's encoder on the `share-card` thread. Dropping this lets the
/// thread end by itself: nobody waits for it, since letting go of a
/// card's encoder is a call into its driver too.
struct Apart {
    jobs: SyncSender<Job>,
    answers: Receiver<Answer>,
    spare: Option<Picture>,
    answer_within: Duration,
}

impl Apart {
    fn start(
        maker: &Maker,
        (width, height): (u32, u32),
        fps: f32,
        bitrate: u32,
        limits: Limits,
    ) -> Result<Self, Refused> {
        // One job and one answer at a time: neither queue ever holds more
        // than one, since each picture is answered before the next goes.
        let (jobs, todo) = sync_channel::<Job>(1);
        let (done, answers) = sync_channel::<Answer>(1);
        let (made, was_made) = sync_channel::<Result<(), String>>(1);
        let maker = maker.clone();
        std::thread::Builder::new()
            .name("share-card".into())
            .spawn(move || {
                let mut card = match maker(width, height, fps, bitrate) {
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
                    match job {
                        Job::Encode(picture, keyframe) => {
                            let frame = card.encode(&picture, keyframe);
                            let answer = Answer {
                                frame,
                                back: picture,
                            };
                            if done.send(answer).is_err() {
                                break;
                            }
                        }
                        Job::Bitrate(bitrate) => card.set_bitrate(bitrate),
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

    fn encode(&mut self, picture: &Picture, keyframe: bool) -> Result<Vec<u8>, String> {
        // A copy: the thread may never come back, and must not hold what
        // the share goes on with. Its memory comes back with the answer.
        let mut copy = self.spare.take().unwrap_or_else(|| Picture {
            width: 0,
            height: 0,
            bgra: Vec::new(),
        });
        copy.width = picture.width;
        copy.height = picture.height;
        copy.bgra.clear();
        copy.bgra.extend_from_slice(&picture.bgra);
        if self.jobs.try_send(Job::Encode(copy, keyframe)).is_err() {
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

    fn set_bitrate(&mut self, bitrate: u32) {
        // Never waited for: if it finds no room, the thread is stuck, and
        // the next picture finds that out.
        let _ = self.jobs.try_send(Job::Bitrate(bitrate));
    }
}

/// A card's encoder with everything of the list above around it but the
/// trial. An `Err` from [`Guarded::encode`] is the end of it.
pub(crate) struct Guarded {
    apart: Apart,
    held: Held,
    decoder: Decoder,
    size: (u32, u32),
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
    pub fn start(
        maker: &Maker,
        size: (u32, u32),
        fps: f32,
        bitrate: u32,
        limits: Limits,
    ) -> Result<Self, Refused> {
        let decoder = Decoder::new().map_err(Refused::None)?;
        Ok(Self {
            apart: Apart::start(maker, size, fps, bitrate, limits)?,
            held: Held::new(Stream {
                width: size.0,
                height: size.1,
            }),
            decoder,
            size,
            owed: false,
            owed_for: 0,
            silent: 0,
            silent_since: None,
            silent_for: limits.silent_for,
        })
    }

    /// Whether a whole picture was asked for and has not come yet.
    pub fn owes(&self) -> bool {
        self.owed
    }

    pub fn set_bitrate(&mut self, bitrate: u32) {
        self.apart.set_bitrate(bitrate);
    }

    /// One picture: the frame as it is sent, or empty where none came.
    pub fn encode(&mut self, picture: &Picture, keyframe: bool) -> Result<Vec<u8>, String> {
        self.encode_shown(picture, keyframe, None)
    }

    /// As [`Guarded::encode`]; with `shown`, what this client's decoder
    /// makes of the frame is left there, for the trial to look at.
    fn encode_shown(
        &mut self,
        picture: &Picture,
        keyframe: bool,
        shown: Option<&mut Option<Picture>>,
    ) -> Result<Vec<u8>, String> {
        self.owed |= keyframe;
        let raw = self.apart.encode(picture, keyframe)?;
        let frame = self.held.checked(&raw)?;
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
            return Ok(Vec::new());
        }
        (self.silent, self.silent_since) = (0, None);
        // What this client's own decoder does not make a picture of this
        // size of, nobody is sent.
        let refused = |why: String| format!("this client's decoder does not take its frame: {why}");
        let size = match shown {
            Some(shown) => {
                let picture = self.decoder.decode(&frame.bytes).map_err(refused)?;
                let size = picture.as_ref().map(|p| (p.width, p.height));
                *shown = picture;
                size
            }
            None => match self.decoder.decode_unseen(&frame.bytes).map_err(refused)? {
                Decoded::Nothing => None,
                // A decoder shows what it was told the size of: the
                // sequence parameter set is written here, at this size.
                _ => Some(self.size),
            },
        };
        match size {
            Some(size) if size == self.size => {}
            Some((w, h)) => return Err(format!("its frame is a picture of {w}x{h}")),
            None => return Err("its frame is no picture to this client's decoder".into()),
        }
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
        Ok(frame.bytes)
    }
}

/// What this process knows of its graphics card's encoder: that it was
/// left (it is not asked again until the program is started anew, so a
/// share does not go to and fro between card and processor), and the
/// sizes it proved itself at.
pub(crate) struct Trust(Mutex<Known>);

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
        Self(Mutex::new(Known {
            left: None,
            proven: VecDeque::new(),
        }))
    }

    /// The process's own.
    pub fn global() -> Arc<Trust> {
        static GLOBAL: OnceLock<Arc<Trust>> = OnceLock::new();
        GLOBAL.get_or_init(|| Arc::new(Trust::new())).clone()
    }

    fn known(&self) -> std::sync::MutexGuard<'_, Known> {
        // Nothing panics while it is held; if something did, what is
        // known is still true.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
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
    maker: &Maker,
    trust: &Trust,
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
        match prove(maker, size, fps, limits) {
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
    match Guarded::start(maker, size, fps, bitrate, limits) {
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
        .clamp(2_000_000, crate::BITRATE.1)
}

/// The trial: an encoder of the card's, made for it alone, is handed
/// made-up pictures of the stream's size ([`pattern`]), one of them
/// asked for as a whole one. Each frame it hands back passes what every
/// frame passes ([`Guarded`]), and what this client's decoder shows of it
/// has to be one of the pictures handed over and not yet shown, in their
/// order ([`close`]). The encoder is let go afterwards, with whatever it
/// had not handed back: the stream begins with a fresh one. `Ok`: how far
/// from what went in the worst block was shown.
fn prove(maker: &Maker, size: (u32, u32), fps: f32, limits: Limits) -> Result<u64, Refused> {
    let (width, height) = size;
    let mut card = Guarded::start(maker, size, fps, trial_bitrate(width, height), limits)?;
    let mut waiting: VecDeque<u32> = VecDeque::new();
    let (mut proven, mut worst) = (0, 0);
    for step in 0..TRIAL_PICTURES {
        let picture = pattern(width, height, step);
        let mut shown = None;
        let whole = step == 0 || step == TRIAL_WHOLE_AT;
        let frame = card
            .encode_shown(&picture, whole, Some(&mut shown))
            .map_err(Refused::Left)?;
        waiting.push_back(step);
        if frame.is_empty() {
            continue;
        }
        let Some(shown) = shown else {
            return Err(Refused::Left("its frame shows nothing".into()));
        };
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
        if proven >= TRIAL_FRAMES && step > TRIAL_WHOLE_AT && !card.owes() {
            return Ok(worst);
        }
    }
    Err(Refused::Left(if card.owes() {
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
/// at its worst block (`stand_in.rs` prints it), and what Media
/// Foundation's own encoder is, the test in `encoder_mf.rs` prints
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
