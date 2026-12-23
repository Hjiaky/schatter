//! A Media Foundation encoder (an MFT, `IMFTransform`) as far as it is not
//! Windows': what is handed to it, how its events are answered, and the
//! thread it runs on. `mf.rs` puts Windows under it; a stand-in made of
//! OpenH264 ([`stand_in`]) puts it through its paces anywhere.
//!
//! The protocol of an asynchronous MFT, which a hardware one is: it says
//! by an event (`METransformNeedInput`) each time it takes a picture, and
//! by another (`METransformHaveOutput`) each time it has one encoded; a
//! picture is handed in once for each of the first, and one is fetched
//! once for each of the second. A synchronous MFT is handed a picture and
//! asked for what it has until it says it needs more. [`Pump`] does
//! either, and holds what comes back to the stream (`foreign.rs`).
//!
//! Bounds: at most [`MAX_IN_FLIGHT`] pictures handed in and not yet back
//! (beyond, the oldest is taken to have been left out), [`MAX_READY`]
//! encoded and not yet handed on, [`MAX_EVENTS`] events for one picture;
//! every wait for an event ends ([`EVENT_PATIENCE`]). All of it runs on
//! the `share-card` thread (`card.rs`), which nobody waits for longer than
//! that: a driver that never returns from a call holds that thread and not
//! the share's. An MFT that gives nothing back is `card.rs`' to leave.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::I420;
use crate::card::Card;
use crate::foreign::Foreign;
use crate::headers::Stream;

/// How long the driver's events for one picture are waited for: less than
/// a card is waited for ([`crate::card::Limits`]), so that a driver that
/// falls silent ends in an `Err` and its encoder is closed.
pub(crate) const EVENT_PATIENCE: Duration = Duration::from_millis(700);
/// Pictures handed in and not yet given back.
pub(crate) const MAX_IN_FLIGHT: usize = 4;
/// Pictures encoded and not yet handed on.
pub(crate) const MAX_READY: usize = 2;
/// Pictures the MFT may say it takes before it is handed one.
const MAX_CREDITS: u32 = 8;
/// Events taken for one picture.
pub(crate) const MAX_EVENTS: u32 = 64;
/// Pictures asked of a synchronous MFT after one was handed in.
const MAX_OUTPUTS: u32 = 8;
/// Times an MFT may change its output's format in a stream.
const MAX_STREAM_CHANGES: u32 = 4;
/// Keyframes asked for in a row without one coming.
const MAX_KEYFRAME_TRIES: u32 = MAX_IN_FLIGHT as u32 + 2;

/// How the planes of a picture are laid out for the MFT, at the size of
/// whole macroblocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layout {
    /// Y, then U and V interleaved (what every hardware encoder takes).
    Nv12,
    /// Y, then U, then V (`MFVideoFormat_IYUV`).
    #[cfg_attr(not(windows), allow(dead_code))]
    I420,
}

/// The bytes of a picture of `wide × high` in either layout.
pub(crate) fn picture_len(wide: usize, high: usize) -> usize {
    wide * high + 2 * (wide / 2) * (high / 2)
}

/// `frame` laid out as `layout` at `wide × high` (even, at least its own
/// size) into `out`: the rows and columns beyond its edge repeat the
/// edge, so that nothing of what is cropped away costs bits or bleeds
/// into what is not.
pub(crate) fn lay_out(
    frame: &I420,
    wide: usize,
    high: usize,
    layout: Layout,
    out: &mut Vec<u8>,
) -> Result<(), String> {
    let (w, h) = (frame.width as usize, frame.height as usize);
    let odd = |n: usize| !n.is_multiple_of(2);
    if w == 0 || h == 0 || odd(w) || odd(h) || odd(wide) || odd(high) {
        return Err(format!(
            "cannot lay out a picture of {w}x{h} as {wide}x{high}"
        ));
    }
    if w > wide || h > high {
        return Err(format!("a picture of {w}x{h} is larger than {wide}x{high}"));
    }
    let (cw, ch) = (w / 2, h / 2);
    if frame.data.len() != w * h + 2 * cw * ch {
        return Err("the picture's bytes do not match its size".into());
    }
    let (y, chroma) = frame.data.split_at(w * h);
    let (u, v) = chroma.split_at(cw * ch);
    out.clear();
    out.reserve(picture_len(wide, high));
    for row in 0..high {
        let line = &y[row.min(h - 1) * w..][..w];
        out.extend_from_slice(line);
        out.resize(out.len() + (wide - w), line[w - 1]);
    }
    let (cwide, chigh) = (wide / 2, high / 2);
    match layout {
        Layout::Nv12 => {
            for row in 0..chigh {
                let from = row.min(ch - 1) * cw;
                let (u, v) = (&u[from..][..cw], &v[from..][..cw]);
                for x in 0..cwide {
                    let x = x.min(cw - 1);
                    out.extend_from_slice(&[u[x], v[x]]);
                }
            }
        }
        Layout::I420 => {
            for plane in [u, v] {
                for row in 0..chigh {
                    let line = &plane[row.min(ch - 1) * cw..][..cw];
                    out.extend_from_slice(line);
                    out.resize(out.len() + (cwide - cw), line[cw - 1]);
                }
            }
        }
    }
    Ok(())
}

/// The times pictures are handed in at, in Media Foundation's units of
/// 100 ns: each a frame's length after the one before, at the rate of the
/// moment. An encoder holds its bit rate by these.
#[derive(Debug, Default)]
pub(crate) struct Clock {
    at: i64,
}

impl Clock {
    /// The time and length of the next picture.
    pub fn next(&mut self, fps: f32) -> (i64, i64) {
        let length = frame_length(fps);
        let time = self.at;
        self.at = self.at.saturating_add(length);
        (time, length)
    }
}

/// A frame's length in 100 ns at `fps` (held to 1..=60).
pub(crate) fn frame_length(fps: f32) -> i64 {
    let fps = if fps.is_finite() {
        fps.clamp(1.0, 60.0)
    } else {
        30.0
    };
    (10_000_000.0 / f64::from(fps)).round() as i64
}

/// What an MFT says, as far as it matters here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Event {
    /// `METransformNeedInput`: it takes one more picture.
    NeedInput,
    /// `METransformHaveOutput`: it has one encoded.
    HaveOutput,
    /// `MEError` or an event with a failed status.
    Failed(String),
    /// Anything else (a marker, a drain that was not asked for).
    Other,
}

/// What asking an MFT for a picture gives.
#[derive(Debug)]
pub(crate) enum Output {
    /// One, with its time where it has one.
    Frame { bytes: Vec<u8>, time: Option<i64> },
    /// None: it needs more pictures first (`MF_E_TRANSFORM_NEED_MORE_INPUT`).
    NeedInput,
    /// Its output's format changed (`MF_E_TRANSFORM_STREAM_CHANGE`): it is
    /// to be set again, and asked again.
    StreamChange,
}

/// An MFT, by the calls [`Pump`] makes. Every call returns, an `Err` for
/// whatever went wrong; one that does not is why a card has a thread of its
/// own (`card.rs`).
pub(crate) trait Transform {
    /// Whether it says what it wants by events.
    fn asynchronous(&self) -> bool;

    /// The next event, waiting for it until `until`: `None` when the time
    /// ran out. Only for an asynchronous MFT.
    fn event(&mut self, until: Instant) -> Result<Option<Event>, String>;

    /// Hands in a picture laid out as agreed, forcing a keyframe if
    /// `keyframe`. `Ok(false)` when it takes none now
    /// (`MF_E_NOTACCEPTING`).
    fn input(
        &mut self,
        picture: &[u8],
        time: i64,
        length: i64,
        keyframe: bool,
    ) -> Result<bool, String>;

    /// Asks for one encoded picture.
    fn output(&mut self) -> Result<Output, String>;

    /// Sets the output's format again after [`Output::StreamChange`];
    /// the parameter sets it then says it has, if any.
    fn output_changed(&mut self) -> Result<Option<Vec<u8>>, String>;

    /// Changes the bit rate aimed for, without a keyframe.
    fn set_bitrate(&mut self, bitrate_bps: u32) -> Result<(), String>;
}

/// A picture handed in and not yet back.
#[derive(Debug, Clone, Copy)]
struct Pending {
    time: i64,
    keyframe: bool,
}

/// Drives a [`Transform`] one picture at a time, and holds what comes out
/// to the stream: which picture a frame is of, and whether a keyframe came
/// of the one that was forced, is read from frames that are what they are
/// to be. (By the same rule `card.rs` looks at them before they go out.)
pub(crate) struct Pump {
    foreign: Foreign,
    clock: Clock,
    /// Pictures an asynchronous MFT said it takes.
    credits: u32,
    in_flight: VecDeque<Pending>,
    ready: VecDeque<Vec<u8>>,
    /// A keyframe was asked for and did not come: the next picture is
    /// forced again.
    reforce: bool,
    /// Keyframes forced since the last that came.
    tries: u32,
    changes: u32,
    started: bool,
}

impl Pump {
    /// For pictures of `stream`'s size; `sets`: the parameter sets the MFT
    /// says it has before the first picture, if any.
    pub fn new(stream: Stream, sets: Option<&[u8]>) -> Result<Self, String> {
        let mut foreign = Foreign::new(stream);
        if let Some(sets) = sets {
            foreign.learn(sets)?;
        }
        Ok(Self {
            foreign,
            clock: Clock::default(),
            credits: 0,
            in_flight: VecDeque::with_capacity(MAX_IN_FLIGHT),
            ready: VecDeque::with_capacity(MAX_READY),
            reforce: false,
            tries: 0,
            changes: 0,
            started: false,
        })
    }

    /// Encodes one picture: the frame that is ready next, which is this
    /// picture's where the MFT gives it back in time and an earlier one's
    /// where it holds some; empty where none is ready. Waits until
    /// `patience` has passed at most.
    pub fn encode<T: Transform>(
        &mut self,
        t: &mut T,
        picture: &[u8],
        keyframe: bool,
        fps: f32,
        patience: Duration,
    ) -> Result<Vec<u8>, String> {
        let until = Instant::now() + patience;
        let mut events = 0u32;
        let asynchronous = t.asynchronous();
        while asynchronous && self.credits == 0 {
            if !self.step(t, until, &mut events)? {
                return Err("the encoder did not ask for a picture in time".into());
            }
        }
        if self.in_flight.len() >= MAX_IN_FLIGHT {
            // The oldest was left out (a rate held by leaving out
            // pictures): no longer waited for. Should it come after all,
            // it is taken for the oldest there is then.
            if let Some(left_out) = self.in_flight.pop_front()
                && left_out.keyframe
            {
                self.reforce = true;
            }
        }
        let key = keyframe || self.reforce || !self.started;
        if key {
            self.tries += 1;
            if self.tries > MAX_KEYFRAME_TRIES {
                return Err("the encoder makes no keyframe when asked for one".into());
            }
        }
        let (time, length) = self.clock.next(fps);
        let mut taken = t.input(picture, time, length, key)?;
        if !taken && !asynchronous {
            // A synchronous MFT that holds what it made first.
            self.drain(t)?;
            taken = t.input(picture, time, length, key)?;
        }
        if !taken {
            return Err("the encoder took no picture when it asked for one".into());
        }
        if asynchronous {
            self.credits -= 1;
        }
        self.reforce = false;
        self.started = true;
        self.in_flight.push_back(Pending {
            time,
            keyframe: key,
        });

        if asynchronous {
            // Until this picture is back; or, where the MFT wants the
            // next before it gives back this one, a little longer, then
            // without it.
            let grace = Duration::from_nanos(frame_length(fps).unsigned_abs() * 100).min(GRACE);
            let mut grace_until: Option<Instant> = None;
            while !self.in_flight.is_empty() {
                if self.credits == 0 {
                    if !self.step(t, until, &mut events)? {
                        return Err("the encoder did not give back a picture in time".into());
                    }
                    continue;
                }
                let end = *grace_until.get_or_insert_with(|| Instant::now() + grace);
                if !self.step(t, end.min(until), &mut events)? {
                    break;
                }
            }
        } else {
            self.drain(t)?;
        }
        Ok(self.ready.pop_front().unwrap_or_default())
    }

    /// Takes one event; `false` when none came before `until`.
    fn step<T: Transform>(
        &mut self,
        t: &mut T,
        until: Instant,
        events: &mut u32,
    ) -> Result<bool, String> {
        *events += 1;
        if *events > MAX_EVENTS {
            return Err("the encoder sends events without end".into());
        }
        match t.event(until)? {
            None => return Ok(false),
            Some(Event::NeedInput) => self.credits = (self.credits + 1).min(MAX_CREDITS),
            Some(Event::HaveOutput) => self.collect(t)?,
            Some(Event::Failed(why)) => return Err(format!("the encoder failed: {why}")),
            Some(Event::Other) => {}
        }
        Ok(true)
    }

    /// Fetches the picture an asynchronous MFT said it has.
    fn collect<T: Transform>(&mut self, t: &mut T) -> Result<(), String> {
        for _ in 0..2 {
            match t.output()? {
                Output::Frame { bytes, time } => return self.take(&bytes, time),
                Output::NeedInput => return Ok(()),
                Output::StreamChange => self.changed(t)?,
            }
        }
        Err("the encoder changes its format without end".into())
    }

    /// Fetches what a synchronous MFT has.
    fn drain<T: Transform>(&mut self, t: &mut T) -> Result<(), String> {
        for _ in 0..MAX_OUTPUTS {
            match t.output()? {
                Output::Frame { bytes, time } => self.take(&bytes, time)?,
                Output::NeedInput => return Ok(()),
                Output::StreamChange => self.changed(t)?,
            }
        }
        Err("the encoder gives back more than it was given".into())
    }

    fn changed<T: Transform>(&mut self, t: &mut T) -> Result<(), String> {
        self.changes += 1;
        if self.changes > MAX_STREAM_CHANGES {
            return Err("the encoder changes its format without end".into());
        }
        if let Some(sets) = t.output_changed()? {
            self.foreign.learn(&sets)?;
        }
        Ok(())
    }

    /// A picture the MFT gave back: held to the stream, matched with the
    /// one it was made of (by its time where it has the time of one, else
    /// the oldest), and made ready.
    fn take(&mut self, bytes: &[u8], time: Option<i64>) -> Result<(), String> {
        let frame = self.foreign.checked(bytes)?;
        if frame.bytes.is_empty() {
            return Ok(());
        }
        let at = time.and_then(|time| self.in_flight.iter().position(|p| p.time == time));
        // Those before the one it is were left out by the encoder.
        for _ in 0..at.unwrap_or(0) {
            if let Some(left_out) = self.in_flight.pop_front()
                && left_out.keyframe
            {
                self.reforce = true;
            }
        }
        let made_of = self
            .in_flight
            .pop_front()
            .ok_or("the encoder gave back more pictures than it was given")?;
        if frame.keyframe {
            self.tries = 0;
            self.reforce = false;
        } else if made_of.keyframe {
            self.reforce = true;
        }
        if self.ready.len() >= MAX_READY {
            return Err("the encoder gives back more than it was given".into());
        }
        self.ready.push_back(frame.bytes);
        Ok(())
    }
}

/// How long to wait at most, for a picture handed in, after the MFT asked
/// for the next one.
const GRACE: Duration = Duration::from_millis(20);

/// A [`Transform`] with its [`Pump`], as a graphics card's encoder: how it
/// takes its pictures, and what the bit rate was last told.
pub(crate) struct Pumped<T: Transform> {
    pub transform: T,
    pub pump: Pump,
    pub layout: Layout,
    /// Whole macroblocks: the size the pictures are laid out at.
    size: (usize, usize),
    told: u32,
    /// The picture as it is handed in; used again.
    laid: Vec<u8>,
}

impl<T: Transform> Pumped<T> {
    /// `sets`: the parameter sets the MFT says it has, if any; `bitrate`:
    /// what it was made with.
    pub fn new(
        transform: T,
        stream: Stream,
        sets: Option<&[u8]>,
        layout: Layout,
        bitrate: u32,
    ) -> Result<Self, String> {
        let (across, down) = stream.macroblocks();
        Ok(Self {
            transform,
            pump: Pump::new(stream, sets)?,
            layout,
            size: (across as usize * 16, down as usize * 16),
            told: bitrate,
            laid: Vec::new(),
        })
    }
}

impl<T: Transform> Card for Pumped<T> {
    fn encode(
        &mut self,
        picture: &I420,
        keyframe: bool,
        fps: f32,
        bitrate_bps: u32,
    ) -> Result<Vec<u8>, String> {
        if bitrate_bps != self.told {
            // One that is not taken is said and not tried again: the
            // share goes on at the rate the encoder has.
            if let Err(why) = self.transform.set_bitrate(bitrate_bps) {
                log::debug!("the graphics card keeps its bit rate: {why}");
            }
            self.told = bitrate_bps;
        }
        let (wide, high) = self.size;
        lay_out(picture, wide, high, self.layout, &mut self.laid)?;
        self.pump.encode(
            &mut self.transform,
            &self.laid,
            keyframe,
            fps,
            EVENT_PATIENCE,
        )
    }
}

/// An MFT made of OpenH264, which behaves as a script says: what the
/// encoder of Media Foundation is put through on a machine without one
/// (`tests/encoders.rs` and the tests below). It proves that the protocol
/// is followed as modelled here and that what comes back is held to the
/// stream; it proves nothing about Windows or a driver.
pub mod stand_in {
    use std::sync::Arc;

    use super::*;
    use crate::card::{Cards, Guarded, Limits, Refused, Trust};
    use crate::{Content, Encode, Encoder, nal};

    /// How the stand-in behaves; several may be given, separated by
    /// commas. Each `N` is a count of pictures.
    ///
    /// - `sync`: a synchronous MFT;
    /// - `lag`: gives each picture back after the next was handed in;
    /// - `need-first`: asks for the next picture before it gives back
    ///   this one;
    /// - `skip:N`: leaves out every Nth picture;
    /// - `own-keyframes:N`: makes a keyframe every N pictures unasked;
    /// - `no-keyframes`: makes none when asked (but the first);
    /// - `sets-once`: writes its parameter sets only in front of its
    ///   first keyframe, and says them beforehand;
    /// - `change-first`: changes its output's format at the first picture;
    /// - `retime`: gives the pictures back with other times;
    /// - `silent-after:N`: says nothing after N pictures;
    /// - `swallow-after:N`: takes pictures after N and gives none back;
    /// - `hang-after:N`: does not return from the N+1st picture;
    /// - `fail-after:N`: fails after N pictures;
    /// - `chatter`: sends events that mean nothing, without end;
    /// - `flood`: says it takes pictures many times over;
    /// - `main`: writes a parameter set of the main profile;
    /// - `length-prefixed`: gives back its NAL units behind their lengths
    ///   instead of start codes;
    /// - `more`: gives back each picture twice.
    pub fn media_foundation(
        width: u32,
        height: u32,
        fps: f32,
        bitrate_bps: u32,
        script: &'static str,
    ) -> Result<Box<dyn Encode + Send>, String> {
        // What is known of a card is this one's alone: tests that run at
        // once do not leave each other's.
        let trust = Arc::new(Trust::new());
        let cards = Cards::new("a stand-in for Media Foundation", move |stream, f, b| {
            made(stream, f, b, script).map(|card| Box::new(card) as _)
        });
        let size = (width, height);
        match Guarded::start(&cards, &trust, size, fps, bitrate_bps, Limits::USUAL) {
            Ok(card) => Ok(Box::new(card)),
            Err(Refused::None(why) | Refused::Left(why)) => Err(why),
        }
    }

    fn made(
        stream: Stream,
        fps: f32,
        bitrate: u32,
        script: &str,
    ) -> Result<Pumped<StandIn>, String> {
        let script = Script::read(script)?;
        let (across, down) = stream.macroblocks();
        let (wide, high) = (across * 16, down * 16);
        let encoder = Encoder::steady(wide, high, fps, bitrate, Content::Motion)?;
        let sets = if script.sets_once {
            // What it says beforehand: the sets of its first keyframe,
            // which it makes of a grey picture.
            let grey = I420 {
                width: wide,
                height: high,
                data: vec![128; picture_len(wide as usize, high as usize)],
            };
            let mut probe = Encoder::new(wide, high, fps, bitrate)?;
            let key = probe.encode_i420(&grey, true)?;
            let sets: Vec<u8> = nal::units(&key)
                .filter(|u| matches!(nal::unit_type(u), nal::NAL_SPS | nal::NAL_PPS))
                .flat_map(|u| [&[0, 0, 0, 1][..], u].concat())
                .collect();
            Some(sets)
        } else {
            None
        };
        let transform = StandIn {
            encoder,
            script,
            wide,
            high,
            events: VecDeque::from([Event::NeedInput]),
            outputs: VecDeque::new(),
            handed: 0,
            changed: false,
            sets_written: false,
        };
        Pumped::new(transform, stream, sets.as_deref(), Layout::Nv12, bitrate)
    }

    #[derive(Debug, Default)]
    struct Script {
        sync: bool,
        lag: bool,
        need_first: bool,
        skip: Option<u32>,
        own_keyframes: Option<u32>,
        no_keyframes: bool,
        sets_once: bool,
        change_first: bool,
        retime: bool,
        silent_after: Option<u32>,
        swallow_after: Option<u32>,
        hang_after: Option<u32>,
        fail_after: Option<u32>,
        chatter: bool,
        flood: bool,
        main: bool,
        length_prefixed: bool,
        more: bool,
    }

    impl Script {
        fn read(text: &str) -> Result<Self, String> {
            let mut script = Self::default();
            for word in text.split(',').map(str::trim).filter(|w| !w.is_empty()) {
                let (name, count) = match word.split_once(':') {
                    Some((name, n)) => (name, Some(n.parse::<u32>().map_err(|e| e.to_string())?)),
                    None => (word, None),
                };
                match (name, count) {
                    ("sync", None) => script.sync = true,
                    ("lag", None) => script.lag = true,
                    ("need-first", None) => script.need_first = true,
                    ("skip", Some(n)) if n > 1 => script.skip = Some(n),
                    ("own-keyframes", Some(n)) if n > 0 => script.own_keyframes = Some(n),
                    ("no-keyframes", None) => script.no_keyframes = true,
                    ("sets-once", None) => script.sets_once = true,
                    ("change-first", None) => script.change_first = true,
                    ("retime", None) => script.retime = true,
                    ("silent-after", n @ Some(_)) => script.silent_after = n,
                    ("swallow-after", n @ Some(_)) => script.swallow_after = n,
                    ("hang-after", n @ Some(_)) => script.hang_after = n,
                    ("fail-after", n @ Some(_)) => script.fail_after = n,
                    ("chatter", None) => script.chatter = true,
                    ("flood", None) => script.flood = true,
                    ("main", None) => script.main = true,
                    ("length-prefixed", None) => script.length_prefixed = true,
                    ("more", None) => script.more = true,
                    _ => return Err(format!("the stand-in does not know {word:?}")),
                }
            }
            Ok(script)
        }
    }

    struct StandIn {
        encoder: Encoder,
        script: Script,
        wide: u32,
        high: u32,
        events: VecDeque<Event>,
        outputs: VecDeque<(Vec<u8>, i64)>,
        handed: u32,
        changed: bool,
        sets_written: bool,
    }

    impl StandIn {
        /// What OpenH264 made, as the script has the MFT write it.
        fn written(&mut self, frame: Vec<u8>) -> Vec<u8> {
            let mut out = Vec::with_capacity(frame.len() + 8);
            // A delimiter in front, as Media Foundation's encoders write.
            out.extend_from_slice(&[0, 0, 0, 1, 0x09, 0xf0]);
            for unit in nal::units(&frame) {
                let kind = nal::unit_type(unit);
                if self.script.sets_once && matches!(kind, nal::NAL_SPS | nal::NAL_PPS) {
                    if self.sets_written {
                        continue;
                    }
                    if kind == nal::NAL_PPS {
                        self.sets_written = true;
                    }
                }
                let mut unit = unit.to_vec();
                if self.script.main && kind == nal::NAL_SPS {
                    unit[1] = 77;
                }
                if self.script.length_prefixed {
                    out.extend_from_slice(&(unit.len() as u32).to_be_bytes());
                } else {
                    out.extend_from_slice(&[0, 0, 0, 1]);
                }
                out.extend_from_slice(&unit);
            }
            if self.script.length_prefixed {
                out.drain(..6);
            }
            out
        }
    }

    impl Transform for StandIn {
        fn asynchronous(&self) -> bool {
            !self.script.sync
        }

        fn event(&mut self, until: Instant) -> Result<Option<Event>, String> {
            if self.script.chatter {
                return Ok(Some(Event::Other));
            }
            match self.events.pop_front() {
                Some(event) => Ok(Some(event)),
                None => {
                    // Nothing will come: the wait ends when it has to.
                    std::thread::sleep(until.saturating_duration_since(Instant::now()));
                    Ok(None)
                }
            }
        }

        fn input(
            &mut self,
            picture: &[u8],
            time: i64,
            _length: i64,
            keyframe: bool,
        ) -> Result<bool, String> {
            let (wide, high) = (self.wide as usize, self.high as usize);
            if picture.len() != picture_len(wide, high) {
                return Err("the stand-in was handed a picture of another size".into());
            }
            if self.script.hang_after.is_some_and(|n| self.handed >= n) {
                std::thread::sleep(Duration::from_secs(3600));
            }
            self.handed += 1;
            let n = self.handed;
            // NV12 to I420.
            let (y, uv) = picture.split_at(wide * high);
            let mut data = y.to_vec();
            data.extend(uv.iter().step_by(2));
            data.extend(uv.iter().skip(1).step_by(2));
            let frame = I420 {
                width: self.wide,
                height: self.high,
                data,
            };
            let own = self
                .script
                .own_keyframes
                .is_some_and(|k| n.is_multiple_of(k));
            let key = (keyframe && !self.script.no_keyframes) || own;
            let left_out = (self.script.skip.is_some_and(|k| n.is_multiple_of(k)) && !keyframe)
                || self.script.swallow_after.is_some_and(|k| n > k);
            if !left_out {
                let made = self.encoder.encode_i420(&frame, key)?;
                if !made.is_empty() {
                    let made = self.written(made);
                    let time = if self.script.retime { time + 7 } else { time };
                    if self.script.more {
                        self.outputs.push_back((made.clone(), time));
                    }
                    self.outputs.push_back((made, time));
                }
            }
            if self.script.silent_after.is_some_and(|k| n > k) {
                return Ok(true);
            }
            if self.script.fail_after.is_some_and(|k| n > k) {
                self.events
                    .push_back(Event::Failed("the stand-in was told to fail".into()));
                return Ok(true);
            }
            let ready = self
                .outputs
                .len()
                .saturating_sub(usize::from(self.script.lag));
            let outputs = std::iter::repeat_n(Event::HaveOutput, ready);
            if self.script.need_first {
                self.events.push_back(Event::NeedInput);
                self.events.extend(outputs);
            } else {
                self.events.extend(outputs);
                self.events.push_back(Event::NeedInput);
            }
            if self.script.flood {
                self.events.extend([Event::NeedInput, Event::NeedInput]);
            }
            Ok(true)
        }

        fn output(&mut self) -> Result<Output, String> {
            if self.script.change_first && !self.changed {
                self.changed = true;
                return Ok(Output::StreamChange);
            }
            Ok(match self.outputs.pop_front() {
                Some((bytes, time)) => Output::Frame {
                    bytes,
                    time: Some(time),
                },
                None => Output::NeedInput,
            })
        }

        fn output_changed(&mut self) -> Result<Option<Vec<u8>>, String> {
            Ok(None)
        }

        fn set_bitrate(&mut self, bitrate_bps: u32) -> Result<(), String> {
            self.encoder.set_bitrate(bitrate_bps)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Decoder, is_keyframe};

    fn picture(width: u32, height: u32, step: u32) -> I420 {
        let (w, h) = (width as usize, height as usize);
        let mut data = vec![0u8; w * h * 3 / 2];
        for (i, px) in data[..w * h].iter_mut().enumerate() {
            let (x, y) = (i % w, i / w);
            *px = if (x + step as usize * 3) % 40 < 20 {
                40 + (y % 7) as u8 * 20
            } else {
                200
            };
        }
        for px in &mut data[w * h..] {
            *px = 128;
        }
        I420 {
            width,
            height,
            data,
        }
    }

    #[test]
    fn a_picture_is_laid_out_to_whole_macroblocks() {
        // 4×2: Y 1..=8, U 101 102, V 201 202, in 6×4.
        let frame = I420 {
            width: 4,
            height: 2,
            data: vec![1, 2, 3, 4, 5, 6, 7, 8, 101, 102, 201, 202],
        };
        let mut out = Vec::new();
        lay_out(&frame, 6, 4, Layout::Nv12, &mut out).unwrap();
        assert_eq!(
            out,
            [
                1, 2, 3, 4, 4, 4, //
                5, 6, 7, 8, 8, 8, //
                5, 6, 7, 8, 8, 8, //
                5, 6, 7, 8, 8, 8, //
                101, 201, 102, 202, 102, 202, //
                101, 201, 102, 202, 102, 202,
            ]
        );
        lay_out(&frame, 6, 4, Layout::I420, &mut out).unwrap();
        assert_eq!(out.len(), picture_len(6, 4));
        assert_eq!(
            &out[24..],
            [101, 102, 102, 101, 102, 102, 201, 202, 202, 201, 202, 202]
        );
        // What cannot be is refused.
        assert!(lay_out(&frame, 2, 2, Layout::Nv12, &mut out).is_err());
        assert!(lay_out(&frame, 5, 4, Layout::Nv12, &mut out).is_err());
        let short = I420 {
            width: 4,
            height: 2,
            data: vec![0; 11],
        };
        assert!(lay_out(&short, 6, 4, Layout::Nv12, &mut out).is_err());
        let empty = I420 {
            width: 0,
            height: 0,
            data: Vec::new(),
        };
        assert!(lay_out(&empty, 16, 16, Layout::Nv12, &mut out).is_err());
    }

    #[test]
    fn pictures_are_timed_at_the_rate_of_the_moment() {
        let mut clock = Clock::default();
        assert_eq!(clock.next(60.0), (0, 166_667));
        assert_eq!(clock.next(30.0), (166_667, 333_333));
        assert_eq!(clock.next(1000.0).1, 166_667);
        assert_eq!(clock.next(0.0).1, 10_000_000);
        assert_eq!(clock.next(f32::NAN).1, 333_333);
        let mut late = Clock { at: i64::MAX - 1 };
        late.next(1.0);
        assert_eq!(late.next(1.0).0, i64::MAX);
    }

    /// Encodes `count` pictures through a stand-in with `script` and
    /// decodes every frame; the frames, in order, as (keyframe, bytes).
    fn run(
        script: &'static str,
        count: u32,
        keyframes_at: &[u32],
    ) -> Vec<Result<(bool, usize), String>> {
        let mut encoder = stand_in::media_foundation(322, 182, 30.0, 1_000_000, script).unwrap();
        assert!(encoder.hardware());
        let mut decoder = Decoder::new().unwrap();
        let mut out = Vec::new();
        for step in 0..count {
            match encoder.encode_i420(&picture(322, 182, step), keyframes_at.contains(&step)) {
                Ok(frame) if frame.is_empty() => {}
                Ok(frame) => {
                    let decoded = decoder.decode(&frame).unwrap().expect("a picture");
                    assert_eq!((decoded.width, decoded.height), (322, 182));
                    out.push(Ok((is_keyframe(&frame), frame.len())));
                }
                Err(why) => {
                    out.push(Err(why));
                    break;
                }
            }
        }
        out
    }

    fn keyframes(frames: &[Result<(bool, usize), String>]) -> usize {
        frames.iter().filter(|f| matches!(f, Ok((true, _)))).count()
    }

    #[test]
    fn the_stand_in_is_driven_as_a_hardware_mft() {
        for script in [
            "",
            "sync",
            "lag",
            "need-first",
            "sets-once",
            "change-first",
            "retime",
            "flood",
            "lag,need-first",
            "sync,sets-once",
        ] {
            let frames = run(script, 20, &[10]);
            assert!(frames.iter().all(Result::is_ok), "{script}: {frames:?}");
            assert!(frames.len() >= 18, "{script}: {} frames", frames.len());
            assert_eq!(keyframes(&frames), 2, "{script}: {frames:?}");
            assert!(matches!(frames[0], Ok((true, _))), "{script}: {frames:?}");
        }
    }

    #[test]
    fn what_the_encoder_leaves_out_or_adds_is_followed() {
        // Every third picture left out: the frames that come all decode.
        let frames = run("skip:3", 30, &[]);
        assert!(frames.iter().all(Result::is_ok), "{frames:?}");
        assert_eq!(frames.len(), 20);
        // A keyframe it makes unasked is passed on.
        let frames = run("own-keyframes:7", 20, &[]);
        assert!(frames.iter().all(Result::is_ok), "{frames:?}");
        assert_eq!(keyframes(&frames), 3);
    }

    #[test]
    fn an_encoder_that_misbehaves_is_closed_not_followed() {
        for (script, why) in [
            ("no-keyframes", "no keyframe"),
            ("fail-after:3", "failed"),
            ("chatter", "without end"),
            ("main", "baseline"),
            ("length-prefixed", "byte stream"),
            ("more", "more"),
        ] {
            let frames = run(script, 30, &[5, 6, 7, 8, 9, 10, 11, 12]);
            let last = frames.last().unwrap();
            assert!(
                matches!(last, Err(e) if e.contains(why)),
                "{script}: {frames:?}"
            );
        }
        // Once closed, it stays closed.
        let mut encoder =
            stand_in::media_foundation(64, 64, 30.0, 500_000, "fail-after:1").unwrap();
        let frame = picture(64, 64, 0);
        assert!(encoder.encode_i420(&frame, false).is_ok());
        assert!(encoder.encode_i420(&frame, false).is_err());
        assert!(encoder.encode_i420(&frame, false).is_err());
    }

    #[test]
    fn an_encoder_that_gives_nothing_back_is_closed() {
        let frames = run("swallow-after:3", 30, &[]);
        assert_eq!(frames.iter().filter(|f| f.is_ok()).count(), 3);
        let last = frames.last().unwrap();
        assert!(matches!(last, Err(e) if e.contains("no frame")), "{last:?}");
    }

    #[test]
    fn a_silent_encoder_ends_in_time() {
        let began = Instant::now();
        let frames = run("silent-after:2", 10, &[]);
        let last = frames.last().unwrap();
        // The pump's own wait, not the share's.
        assert!(matches!(last, Err(e) if e.contains("in time")), "{last:?}");
        assert!(began.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_hung_encoder_is_left_behind() {
        let frame = picture(64, 64, 0);
        let mut encoder =
            stand_in::media_foundation(64, 64, 30.0, 500_000, "hang-after:1").unwrap();
        assert!(encoder.encode_i420(&frame, false).is_ok());
        let began = Instant::now();
        let why = encoder.encode_i420(&frame, false).unwrap_err();
        assert!(why.contains("did not come back"), "{why}");
        assert!(began.elapsed() < Duration::from_secs(2));
        // Dropping it does not wait for the thread.
        let began = Instant::now();
        drop(encoder);
        assert!(began.elapsed() < Duration::from_millis(100));
    }
}
