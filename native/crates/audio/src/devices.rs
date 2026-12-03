//! The sound card, or what stands in for it.

use crate::{FRAME, Mixer, RATE, lock};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// The environment variable [`Backend::from_env`] reads.
const ENV: &str = "SCHATTER_AUDIO";
/// One frame of time.
const TICK: Duration = Duration::from_millis(20);
/// A timer that is this late gives up catching up and starts anew.
const TOO_LATE: Duration = Duration::from_secs(1);
/// How long [`Devices::open`] waits for the sound card to answer.
const OPEN_WAIT: Duration = Duration::from_secs(3);

/// Sound card threads that have not answered yet. While one hangs in a
/// sound server that does not answer, no other is started: one thread is
/// stuck, not one more for every call and every tone.
static OPENING: AtomicUsize = AtomicUsize::new(0);

/// Counts a card thread as opening until it is dropped.
struct Opening;

impl Opening {
    fn start() -> Self {
        OPENING.fetch_add(1, Ordering::SeqCst);
        Opening
    }
}

impl Drop for Opening {
    fn drop(&mut self) {
        OPENING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// For the tests: holds every card thread before it opens anything, as a
/// sound server that does not answer would.
#[cfg(test)]
static HOLD_CARD: AtomicBool = AtomicBool::new(false);
/// Ticks without a call from the sound card after which the timer drains
/// the mixer in its place: 100 ms.
const QUIET_TICKS: u32 = 5;
/// Captured frames that may wait for `on_frame`; beyond these, capture is
/// dropped rather than queued.
const CAPTURE_QUEUE: usize = 16;
/// Device sample rates that are taken.
const RATES: std::ops::RangeInclusive<u32> = 8_000..=384_000;
/// The most channels a device may have.
const MAX_CHANNELS: usize = 64;
/// Loudness of the test tone.
const TONE_AMPLITUDE: f64 = 0.3;
/// Blocks of 20 ms the output level looks back on: 200 ms.
const METER_BLOCKS: usize = 10;
/// Samples per channel the output takes from the mixer at a time.
const PULL: usize = 128;

/// Where sound comes from and goes to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Backend {
    /// The default input and output of the system.
    System,
    /// No sound card: capture is a sine of this many Hz, playback goes
    /// nowhere. For tests.
    Tone(f32),
    /// No sound card: nothing is captured, playback goes nowhere.
    Null,
}

impl Backend {
    /// From the environment variable `SCHATTER_AUDIO`: unset or `system`
    /// is [`System`](Self::System), `null` is [`Null`](Self::Null),
    /// `tone:440` is [`Tone(440.0)`](Self::Tone). Anything that cannot be
    /// read is [`System`](Self::System).
    pub fn from_env() -> Self {
        match std::env::var(ENV) {
            Ok(value) => Self::parse(Some(&value)),
            Err(_) => Self::parse(None),
        }
    }

    /// What [`from_env`](Self::from_env) makes of the variable's value.
    pub fn parse(value: Option<&str>) -> Self {
        let Some(value) = value else {
            return Backend::System;
        };
        let value = value.trim().to_ascii_lowercase();
        if value == "null" {
            return Backend::Null;
        }
        if let Some(hz) = value.strip_prefix("tone:")
            && let Ok(hz) = hz.trim().parse::<f32>()
            && hz.is_finite()
            && hz > 0.0
            && hz < RATE as f32 / 2.0
        {
            return Backend::Tone(hz);
        }
        Backend::System
    }
}

/// What takes the captured frames: exactly [`FRAME`] mono samples a call.
pub type OnFrame = Box<dyn FnMut(&[f32]) + Send>;

/// Whether one side of the sound card works.
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    /// It works; the name of the device.
    Ok(String),
    /// It does not; why.
    Missing(String),
}

/// The sound card: capture and playback. Dropping it stops both.
pub struct Devices {
    shared: Arc<Shared>,
    /// Threads that end when `shared.stop` is set.
    threads: Vec<JoinHandle<()>>,
    /// The thread that owns the streams of the sound card. It ends when
    /// `card_stop` is dropped.
    card: Option<JoinHandle<()>>,
    card_stop: Option<mpsc::Sender<()>>,
}

struct Shared {
    stop: AtomicBool,
    capture: AtomicBool,
    /// Whether what was played is taken out of what is captured.
    echo: AtomicBool,
    input: Mutex<Status>,
    output: Mutex<Status>,
    meter: Meter,
    /// Counts the calls of the sound card for output.
    output_calls: AtomicU64,
}

impl Devices {
    /// Opens capture and playback and returns at once, or after a few
    /// seconds at most should the sound card not answer. It never fails:
    /// what is missing is told by [`input`](Self::input) and
    /// [`output`](Self::output).
    ///
    /// `on_frame` gets exactly [`FRAME`] mono samples for every 20 ms of
    /// capture, from a thread of this crate's own. What `mixer` holds is
    /// played; without an output device it is drained in real time all the
    /// same.
    pub fn open(mixer: Mixer, on_frame: OnFrame, backend: Backend) -> Devices {
        Self::open_with(mixer, Some(on_frame), backend)
    }

    /// Opens playback only: what `mixer` holds is played, no microphone
    /// is opened. For tones outside a call.
    pub fn open_playback(mixer: Mixer, backend: Backend) -> Devices {
        Self::open_with(mixer, None, backend)
    }

    fn open_with(mixer: Mixer, on_frame: Option<OnFrame>, backend: Backend) -> Devices {
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            capture: AtomicBool::new(true),
            echo: AtomicBool::new(false),
            input: Mutex::new(Status::Missing("not open".into())),
            output: Mutex::new(Status::Missing("not open".into())),
            meter: Meter::new(),
            output_calls: AtomicU64::new(0),
        });
        let mut devices = Devices {
            shared: shared.clone(),
            threads: Vec::new(),
            card: None,
            card_stop: None,
        };
        // Echo cancellation, where it is wanted, before anyone sees a frame.
        let on_frame = on_frame.map(|mut on_frame| {
            let (shared, mixer) = (shared.clone(), mixer.clone());
            let mut was_on = false;
            let mut frame = [0f32; FRAME];
            let forget = crate::echo::ForgetHere;
            Box::new(move |pcm: &[f32]| {
                let _ = &forget;
                let on = shared.echo.load(Ordering::Relaxed) && pcm.len() == FRAME;
                if !on {
                    if was_on {
                        crate::echo::forget_here();
                    }
                    was_on = false;
                    on_frame(pcm);
                    return;
                }
                was_on = true;
                frame.copy_from_slice(pcm);
                crate::echo::process_here(&mixer, &mut frame);
                on_frame(&frame);
            }) as OnFrame
        });
        let watch = backend == Backend::System;
        let drains = {
            let shared = shared.clone();
            let mixer = mixer.clone();
            spawn("schatter-audio-drain", move || {
                drain(&shared, &mixer, watch)
            })
        };
        let drained = drains.is_some();
        devices.threads.extend(drains);
        match backend {
            Backend::Tone(hz) if on_frame.is_some() => {
                let on_frame = on_frame.unwrap_or_else(|| Box::new(|_: &[f32]| {}));
                let thread = {
                    let shared = shared.clone();
                    spawn("schatter-audio-tone", move || tone(&shared, hz, on_frame))
                };
                *lock(&shared.input) = match thread {
                    Some(_) => Status::Ok("test tone".into()),
                    None => Status::Missing("no thread for the test tone".into()),
                };
                *lock(&shared.output) = Status::Ok("test output (no sound)".into());
                devices.threads.extend(thread);
            }
            Backend::Tone(_) | Backend::Null => {
                drop(on_frame);
                *lock(&shared.input) = Status::Ok("null".into());
                *lock(&shared.output) = Status::Ok("null".into());
            }
            Backend::System => devices.open_card(mixer, on_frame),
        }
        if !drained && backend != Backend::System {
            *lock(&shared.output) = Status::Missing("no thread for the output".into());
        }
        devices
    }

    /// The system's default devices. Their streams live on a thread of
    /// their own: they may not be moved between threads on every system,
    /// and a sound server that hangs then holds up that thread only.
    fn open_card(&mut self, mixer: Mixer, on_frame: Option<OnFrame>) {
        let shared = &self.shared;
        if OPENING.load(Ordering::SeqCst) > 0 {
            let why = "the sound card does not answer";
            *lock(&shared.input) = Status::Missing(why.into());
            *lock(&shared.output) = Status::Missing(why.into());
            return;
        }
        *lock(&shared.input) = Status::Missing("still opening".into());
        *lock(&shared.output) = Status::Missing("still opening".into());
        let (frames, captured) = mpsc::sync_channel::<Vec<f32>>(CAPTURE_QUEUE);
        let delivers = on_frame.and_then(|on_frame| {
            let shared = shared.clone();
            spawn("schatter-audio-capture", move || {
                deliver(&shared, &captured, on_frame)
            })
        });
        let delivered = delivers.is_some();
        self.threads.extend(delivers);

        let (card_stop, stopped) = mpsc::channel::<()>();
        let (ready, is_ready) = mpsc::channel::<()>();
        let card = {
            let shared = shared.clone();
            let opening = Opening::start();
            spawn("schatter-audio-card", move || {
                #[cfg(test)]
                while HOLD_CARD.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_millis(10));
                }
                let frames = delivered.then_some(frames);
                let streams = catch_unwind(AssertUnwindSafe(|| card(&shared, mixer, frames)));
                drop(opening);
                if streams.is_err() {
                    let why = "the sound card's driver failed";
                    *lock(&shared.input) = Status::Missing(why.into());
                    *lock(&shared.output) = Status::Missing(why.into());
                }
                let _ = ready.send(());
                // Until the `Devices` are dropped.
                let _ = stopped.recv();
                let _ = catch_unwind(AssertUnwindSafe(move || drop(streams)));
            })
        };
        match card {
            Some(card) => {
                if is_ready.recv_timeout(OPEN_WAIT).is_ok() {
                    // Only a thread that answered is waited for at the end.
                    self.card = Some(card);
                } else {
                    log::warn!("the sound card did not answer in time");
                }
                self.card_stop = Some(card_stop);
            }
            None => {
                let why = "no thread for the sound card";
                *lock(&shared.input) = Status::Missing(why.into());
                *lock(&shared.output) = Status::Missing(why.into());
            }
        }
    }

    /// The names of the sound devices there are: see [`names`].
    pub fn names() -> (Vec<String>, Vec<String>) {
        names()
    }

    /// Whether there is a microphone. This can turn to `Missing` later,
    /// when the device fails or is taken away.
    pub fn input(&self) -> Status {
        lock(&self.shared.input).clone()
    }

    /// Whether there is something to play on. This can turn to `Missing`
    /// later, when the device fails or is taken away.
    pub fn output(&self) -> Status {
        lock(&self.shared.output).clone()
    }

    /// Takes what is played out of what is captured (WebRTC's AEC3), or
    /// stops. Starts off.
    pub fn set_echo_cancellation(&self, on: bool, mixer: &Mixer) {
        self.shared.echo.store(on, Ordering::Relaxed);
        mixer.keep_reference(on);
    }

    /// While false, `on_frame` is not called (muted). Starts true.
    pub fn set_capture(&self, on: bool) {
        self.shared.capture.store(on, Ordering::Relaxed);
    }

    /// RMS (0 to 1) of what was played during the last 200 ms or so, both
    /// channels together. This is what the mixer gave, whether or not a
    /// device made it heard.
    pub fn output_level(&self) -> f32 {
        self.shared.meter.level()
    }
}

impl Drop for Devices {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.card_stop = None;
        let me = thread::current().id();
        for thread in self.card.take().into_iter().chain(self.threads.drain(..)) {
            // Dropped from inside `on_frame`, this thread cannot wait for
            // itself; it ends on its own right after.
            if thread.thread().id() != me {
                let _ = thread.join();
            }
        }
    }
}

/// A thread with a name, or `None` when the system gives none.
fn spawn(name: &str, run: impl FnOnce() + Send + 'static) -> Option<JoinHandle<()>> {
    thread::Builder::new()
        .name(name.into())
        .spawn(run)
        .map_err(|e| log::warn!("no thread {name}: {e}"))
        .ok()
}

/// Counts frames of 20 ms against the clock. It does not drift: a tick
/// that comes late is followed by ticks that come early.
struct Ticker {
    start: Instant,
    ticks: u32,
}

impl Ticker {
    fn new() -> Self {
        Ticker {
            start: Instant::now(),
            ticks: 0,
        }
    }

    /// Sleeps until the next tick is due. False when it is time to stop.
    fn wait(&mut self, stop: &AtomicBool) -> bool {
        self.ticks = self.ticks.saturating_add(1);
        let now = Instant::now();
        let due = self.start + TICK * self.ticks;
        // Far behind (the machine slept), or counted to the end.
        if now.saturating_duration_since(due) > TOO_LATE || self.ticks == u32::MAX {
            self.start = now;
            self.ticks = 0;
        } else if let Some(left) = due.checked_duration_since(now) {
            thread::sleep(left);
        }
        !stop.load(Ordering::Relaxed)
    }
}

/// Takes from the mixer in real time what no sound card takes. With
/// `watch`, only while the sound card has not asked for a while: that
/// covers a machine without one and one whose device died.
fn drain(shared: &Shared, mixer: &Mixer, watch: bool) {
    let mut out = vec![0f32; FRAME * 2];
    let mut feed = MeterFeed::default();
    let mut ticker = Ticker::new();
    let (mut seen, mut quiet) = (0u64, 0u32);
    while ticker.wait(&shared.stop) {
        if watch {
            let calls = shared.output_calls.load(Ordering::Relaxed);
            if calls != seen {
                seen = calls;
                quiet = 0;
                continue;
            }
            quiet = quiet.saturating_add(1);
            if quiet < QUIET_TICKS {
                continue;
            }
        }
        mixer.mix(&mut out);
        feed.feed(&shared.meter, &out);
    }
}

/// The test tone as capture: one frame every 20 ms, the phase going on
/// from frame to frame, also while muted.
fn tone(shared: &Shared, hz: f32, mut on_frame: OnFrame) {
    let hz = if hz.is_finite() {
        hz.clamp(1.0, RATE as f32 / 2.0)
    } else {
        440.0
    };
    let step = std::f64::consts::TAU * hz as f64 / RATE as f64;
    let mut phase = 0f64;
    let mut frame = [0f32; FRAME];
    let mut ticker = Ticker::new();
    while ticker.wait(&shared.stop) {
        for sample in frame.iter_mut() {
            *sample = (TONE_AMPLITUDE * phase.sin()) as f32;
            phase += step;
            if phase >= std::f64::consts::TAU {
                phase -= std::f64::consts::TAU;
            }
        }
        if shared.capture.load(Ordering::Relaxed) {
            on_frame(&frame);
        }
    }
}

/// Hands captured frames to `on_frame`, away from the sound card's thread.
fn deliver(shared: &Shared, captured: &Receiver<Vec<f32>>, mut on_frame: OnFrame) {
    loop {
        let frame = captured.recv_timeout(TICK * 5);
        if shared.stop.load(Ordering::Relaxed) {
            return;
        }
        match frame {
            Ok(frame) => {
                if shared.capture.load(Ordering::Relaxed) && frame.len() == FRAME {
                    on_frame(&frame);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            // There is no input device, or it is gone for good.
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Opens the default devices and says in `shared` how that went. The
/// streams play until they are dropped.
fn card(
    shared: &Arc<Shared>,
    mixer: Mixer,
    frames: Option<SyncSender<Vec<f32>>>,
) -> (Option<cpal::Stream>, Option<cpal::Stream>) {
    let host = cpal::default_host();
    let output = match open_output(&host, shared, mixer) {
        Ok((stream, name)) => {
            *lock(&shared.output) = Status::Ok(name);
            Some(stream)
        }
        Err(why) => {
            log::info!("no sound output: {why}");
            *lock(&shared.output) = Status::Missing(why);
            None
        }
    };
    let input = match frames {
        Some(frames) => open_input(&host, shared, frames),
        None => Err("no thread for the capture".into()),
    };
    let input = match input {
        Ok((stream, name)) => {
            *lock(&shared.input) = Status::Ok(name);
            Some(stream)
        }
        Err(why) => {
            log::info!("no sound input: {why}");
            *lock(&shared.input) = Status::Missing(why);
            None
        }
    };
    (output, input)
}

/// Calls `$build::<T>` with the sample type `T` of a device's format.
macro_rules! for_format {
    ($format:expr, $build:ident($($argument:expr),*)) => {
        match $format {
            SampleFormat::I8 => $build::<i8>($($argument),*),
            SampleFormat::I16 => $build::<i16>($($argument),*),
            SampleFormat::I32 => $build::<i32>($($argument),*),
            SampleFormat::I64 => $build::<i64>($($argument),*),
            SampleFormat::U8 => $build::<u8>($($argument),*),
            SampleFormat::U16 => $build::<u16>($($argument),*),
            SampleFormat::U32 => $build::<u32>($($argument),*),
            SampleFormat::U64 => $build::<u64>($($argument),*),
            SampleFormat::F32 => $build::<f32>($($argument),*),
            SampleFormat::F64 => $build::<f64>($($argument),*),
            other => Err(format!("samples of the kind {other} are not known")),
        }
    };
}

/// The rate and channels of a device, if they are of this world.
fn sane(config: &cpal::StreamConfig) -> Result<(u32, usize), String> {
    let rate = config.sample_rate.0;
    let channels = config.channels as usize;
    if !RATES.contains(&rate) {
        return Err(format!("a sample rate of {rate} Hz"));
    }
    if channels == 0 || channels > MAX_CHANNELS {
        return Err(format!("{channels} channels"));
    }
    Ok((rate, channels))
}

fn open_output(
    host: &cpal::Host,
    shared: &Arc<Shared>,
    mixer: Mixer,
) -> Result<(cpal::Stream, String), String> {
    let device = chosen(host, false)
        .or_else(|| host.default_output_device())
        .ok_or_else(|| "no output device".to_string())?;
    let name = device.name().unwrap_or_else(|_| "output".into());
    let supported = device
        .default_output_config()
        .map_err(|e| format!("no output device: {e}"))?;
    let config = supported.config();
    let (rate, channels) = sane(&config)?;
    let pull = OutputPull::new(mixer, rate);
    let stream = for_format!(
        supported.sample_format(),
        build_output(&device, &config, channels, pull, shared)
    )?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, name))
}

fn build_output<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    mut pull: OutputPull,
    shared: &Arc<Shared>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let playing = shared.clone();
    let failing = shared.clone();
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                playing.output_calls.fetch_add(1, Ordering::Relaxed);
                pull.fill(data, channels, &playing.meter);
            },
            move |error| {
                // No more calls come after this; the timer takes over.
                log::warn!("sound output: {error}");
                *lock(&failing.output) = Status::Missing(error.to_string());
            },
            None,
        )
        .map_err(|e| e.to_string())
}

fn open_input(
    host: &cpal::Host,
    shared: &Arc<Shared>,
    frames: SyncSender<Vec<f32>>,
) -> Result<(cpal::Stream, String), String> {
    let device = chosen(host, true)
        .or_else(|| host.default_input_device())
        .ok_or_else(|| "no input device".to_string())?;
    let name = device.name().unwrap_or_else(|_| "input".into());
    let supported = device
        .default_input_config()
        .map_err(|e| format!("no input device: {e}"))?;
    let config = supported.config();
    let (rate, channels) = sane(&config)?;
    let push = CapturePush::new(frames, rate);
    let stream = for_format!(
        supported.sample_format(),
        build_input(&device, &config, channels, push, shared)
    )?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, name))
}

fn build_input<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    mut push: CapturePush,
    shared: &Arc<Shared>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let capturing = shared.clone();
    let failing = shared.clone();
    device
        .build_input_stream(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                if capturing.capture.load(Ordering::Relaxed) {
                    push.push(data, channels);
                } else {
                    push.reset();
                }
            },
            move |error| {
                log::warn!("sound input: {error}");
                *lock(&failing.input) = Status::Missing(error.to_string());
            },
            None,
        )
        .map_err(|e| e.to_string())
}

/// What the sound card asks for, taken from the mixer: 48 kHz stereo
/// turned into the device's rate (straight lines between samples), its
/// channels and its kind of sample.
struct OutputPull {
    mixer: Mixer,
    feed: MeterFeed,
    /// Samples of the mixer per sample of the device.
    step: f64,
    /// Where the next sample lies between `from` and `to`, 0 to 1.
    at: f64,
    from: [f32; 2],
    to: [f32; 2],
    /// Taken from the mixer and not yet used.
    block: Vec<f32>,
    used: usize,
}

impl OutputPull {
    fn new(mixer: Mixer, rate: u32) -> Self {
        OutputPull {
            mixer,
            feed: MeterFeed::default(),
            step: RATE as f64 / rate.max(1) as f64,
            at: 0.0,
            from: [0.0; 2],
            to: [0.0; 2],
            block: vec![0.0; PULL * 2],
            used: PULL,
        }
    }

    /// Fills `data`, frames of `channels` samples: mono gets the mean of
    /// left and right, more than two get silence beyond the second.
    fn fill<T>(&mut self, data: &mut [T], channels: usize, meter: &Meter)
    where
        T: Sample + FromSample<f32>,
    {
        for frame in data.chunks_mut(channels.max(1)) {
            let [left, right] = self.next(meter);
            match frame {
                [] => {}
                [only] => *only = T::from_sample((left + right) / 2.0),
                [first, second, rest @ ..] => {
                    *first = T::from_sample(left);
                    *second = T::from_sample(right);
                    rest.fill(T::EQUILIBRIUM);
                }
            }
        }
    }

    fn next(&mut self, meter: &Meter) -> [f32; 2] {
        let at = self.at as f32;
        let out = [
            self.from[0] + (self.to[0] - self.from[0]) * at,
            self.from[1] + (self.to[1] - self.from[1]) * at,
        ];
        self.at += self.step;
        // At most six times: the slowest device taken runs at 8 kHz.
        while self.at >= 1.0 {
            self.at -= 1.0;
            self.from = self.to;
            self.to = self.take(meter);
        }
        out
    }

    fn take(&mut self, meter: &Meter) -> [f32; 2] {
        if self.used >= PULL {
            self.mixer.mix(&mut self.block);
            self.feed.feed(meter, &self.block);
            self.used = 0;
        }
        let frame = match self.block.get(self.used * 2..self.used * 2 + 2) {
            Some([left, right]) => [*left, *right],
            _ => [0.0; 2],
        };
        self.used += 1;
        frame
    }
}

/// What the sound card captured, on its way out: any rate, channels and
/// kind of sample turned into mono frames of 20 ms at 48 kHz.
struct CapturePush {
    frames: SyncSender<Vec<f32>>,
    /// Samples of the device per sample at 48 kHz.
    step: f64,
    /// Where the next sample out lies between `last` and the next one in.
    at: f64,
    last: f32,
    frame: Vec<f32>,
}

impl CapturePush {
    fn new(frames: SyncSender<Vec<f32>>, rate: u32) -> Self {
        CapturePush {
            frames,
            step: rate as f64 / RATE as f64,
            at: 0.0,
            last: 0.0,
            frame: Vec::with_capacity(FRAME),
        }
    }

    /// Captured samples, frames of `channels`. The channels are averaged.
    fn push<T>(&mut self, data: &[T], channels: usize)
    where
        T: Sample,
        f32: FromSample<T>,
    {
        let channels = channels.max(1);
        for frame in data.chunks_exact(channels) {
            let sum: f32 = frame.iter().map(|s| f32::from_sample(*s)).sum();
            let sample = sum / channels as f32;
            let sample = if sample.is_finite() {
                sample.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            // At most six times: the slowest device taken runs at 8 kHz.
            while self.at < 1.0 {
                let between = self.last + (sample - self.last) * self.at as f32;
                self.emit(between);
                self.at += self.step;
            }
            self.at -= 1.0;
            self.last = sample;
        }
    }

    /// Muted: half a frame from before must not be glued to what comes
    /// after.
    fn reset(&mut self) {
        self.frame.clear();
        self.at = 0.0;
        self.last = 0.0;
    }

    fn emit(&mut self, sample: f32) {
        self.frame.push(sample);
        if self.frame.len() >= FRAME {
            let full = std::mem::replace(&mut self.frame, Vec::with_capacity(FRAME));
            // When `on_frame` does not keep up, capture is dropped.
            let _ = self.frames.try_send(full);
        }
    }
}

/// How loud the output was of late: the mean power of the last blocks of
/// 20 ms, written by whoever plays and read by anyone.
struct Meter {
    blocks: [AtomicU32; METER_BLOCKS],
    next: AtomicUsize,
}

impl Meter {
    fn new() -> Self {
        Meter {
            blocks: std::array::from_fn(|_| AtomicU32::new(0)),
            next: AtomicUsize::new(0),
        }
    }

    fn block(&self, power: f32) {
        let at = self.next.fetch_add(1, Ordering::Relaxed) % METER_BLOCKS;
        if let Some(block) = self.blocks.get(at) {
            block.store(power.to_bits(), Ordering::Relaxed);
        }
    }

    fn level(&self) -> f32 {
        let power: f32 = self
            .blocks
            .iter()
            .map(|block| f32::from_bits(block.load(Ordering::Relaxed)))
            .sum();
        let level = (power / METER_BLOCKS as f32).sqrt();
        if level.is_finite() {
            level.min(1.0)
        } else {
            0.0
        }
    }
}

/// One writer of a [`Meter`]: gathers samples into blocks of 20 ms.
#[derive(Default)]
struct MeterFeed {
    power: f32,
    samples: usize,
}

impl MeterFeed {
    /// Interleaved stereo at 48 kHz.
    fn feed(&mut self, meter: &Meter, pcm: &[f32]) {
        for sample in pcm {
            self.power += sample * sample;
            self.samples += 1;
            if self.samples >= FRAME * 2 {
                meter.block(self.power / self.samples as f32);
                self.power = 0.0;
                self.samples = 0;
            }
        }
    }
}

/// The devices chosen by name (input, output); empty is the default.
static WANTED: Mutex<(String, String)> = Mutex::new((String::new(), String::new()));

/// The devices to open from now on, by name; an empty name, or one no
/// device has, is the system's default.
pub fn choose(input: &str, output: &str) {
    *lock(&WANTED) = (
        input.chars().take(200).collect(),
        output.chars().take(200).collect(),
    );
}

fn chosen(host: &cpal::Host, input: bool) -> Option<cpal::Device> {
    let wanted = {
        let w = lock(&WANTED);
        if input { w.0.clone() } else { w.1.clone() }
    };
    if wanted.is_empty() {
        return None;
    }
    let devices = if input {
        host.input_devices().ok()?.collect::<Vec<_>>()
    } else {
        host.output_devices().ok()?.collect::<Vec<_>>()
    };
    devices
        .into_iter()
        .take(64)
        .find(|d| d.name().is_ok_and(|n| n == wanted))
}

/// The names of the devices there are (inputs, outputs), as last looked
/// at. Looking takes a sound system that may be slow, so it happens on a
/// thread of its own, at most every few seconds, and this returns at once.
pub fn names() -> (Vec<String>, Vec<String>) {
    use std::sync::OnceLock;
    struct Known {
        names: (Vec<String>, Vec<String>),
        looked: Option<Instant>,
        looking: bool,
    }
    static KNOWN: OnceLock<Arc<Mutex<Known>>> = OnceLock::new();
    let known = KNOWN
        .get_or_init(|| {
            Arc::new(Mutex::new(Known {
                names: (Vec::new(), Vec::new()),
                looked: None,
                looking: false,
            }))
        })
        .clone();
    let mut k = lock(&known);
    let due = k
        .looked
        .is_none_or(|at| at.elapsed() > Duration::from_secs(5));
    if due && !k.looking && Backend::from_env() == Backend::System {
        k.looking = true;
        let known = known.clone();
        spawn("schatter-audio-names", move || {
            let host = cpal::default_host();
            let list = |devices: Option<Vec<cpal::Device>>| -> Vec<String> {
                devices
                    .unwrap_or_default()
                    .into_iter()
                    .take(64)
                    .filter_map(|d| d.name().ok())
                    .map(|n| n.chars().take(200).collect())
                    .collect()
            };
            let found = catch_unwind(AssertUnwindSafe(|| {
                (
                    list(host.input_devices().ok().map(|d| d.collect())),
                    list(host.output_devices().ok().map(|d| d.collect())),
                )
            }))
            .unwrap_or_default();
            let mut k = lock(&known);
            k.names = found;
            k.looked = Some(Instant::now());
            k.looking = false;
        });
    }
    k.names.clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::purity;
    use crate::testing::{Tone, Voice, rms};

    /// Waits until `done` holds, for as long as a busy machine may need.
    fn eventually(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(20), "never: {what}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// What `on_frame` got.
    #[derive(Default)]
    struct Heard {
        pcm: Vec<f32>,
        frames: usize,
        wrong_size: usize,
    }

    fn listener() -> (Arc<Mutex<Heard>>, OnFrame) {
        let heard = Arc::new(Mutex::new(Heard::default()));
        let into = heard.clone();
        let on_frame = Box::new(move |pcm: &[f32]| {
            let mut heard = lock(&into);
            heard.frames += 1;
            if pcm.len() != FRAME {
                heard.wrong_size += 1;
            }
            heard.pcm.extend_from_slice(pcm);
        });
        (heard, on_frame)
    }

    #[test]
    fn devices_go_between_threads() {
        fn sendable<T: Send + Sync>() {}
        sendable::<Devices>();
    }

    #[test]
    fn the_environment_is_read() {
        assert_eq!(Backend::parse(None), Backend::System);
        assert_eq!(Backend::parse(Some("")), Backend::System);
        assert_eq!(Backend::parse(Some("system")), Backend::System);
        assert_eq!(Backend::parse(Some("null")), Backend::Null);
        assert_eq!(Backend::parse(Some(" NULL\n")), Backend::Null);
        assert_eq!(Backend::parse(Some("tone:440")), Backend::Tone(440.0));
        assert_eq!(Backend::parse(Some("tone:1000.5")), Backend::Tone(1000.5));
        assert_eq!(Backend::parse(Some("Tone: 440 ")), Backend::Tone(440.0));
        for unreadable in [
            "tone",
            "tone:",
            "tone:loud",
            "tone:nan",
            "tone:inf",
            "tone:-440",
            "tone:0",
            "tone:24000",
            "tone:1e30",
            "tone:440:2",
            "nul",
            "pulse",
            "\0",
            "tone:४४०",
        ] {
            assert_eq!(
                Backend::parse(Some(unreadable)),
                Backend::System,
                "{unreadable}"
            );
        }
        let long = "tone:".to_string() + &"9".repeat(100_000);
        assert_eq!(Backend::parse(Some(&long)), Backend::System);
        // Whatever the variable holds on this machine, it is read.
        let _ = Backend::from_env();
    }

    #[test]
    fn the_tone_is_captured_in_real_time() {
        let (heard, on_frame) = listener();
        let start = Instant::now();
        let devices = Devices::open(Mixer::new(), on_frame, Backend::Tone(440.0));
        assert_eq!(devices.input(), Status::Ok("test tone".into()));
        assert!(matches!(devices.output(), Status::Ok(_)));
        thread::sleep(Duration::from_millis(1500));
        // Counted against the time that really passed: late ticks are
        // caught up on, so a busy machine changes little.
        let (frames, seconds) = {
            let heard = lock(&heard);
            (heard.frames, start.elapsed().as_secs_f64())
        };
        let rate = frames as f64 / seconds;
        assert!(
            (40.0..=55.0).contains(&rate),
            "{frames} frames in {seconds} s"
        );
        drop(devices);

        let heard = lock(&heard);
        assert_eq!(heard.wrong_size, 0);
        assert_eq!(heard.pcm.len(), heard.frames * FRAME);
        // One sine without a break from frame to frame.
        assert!(
            purity(&heard.pcm, 440.0) > 0.98,
            "{}",
            purity(&heard.pcm, 440.0)
        );
        assert!(
            (0.20..0.22).contains(&rms(&heard.pcm)),
            "{}",
            rms(&heard.pcm)
        );
    }

    #[test]
    fn dropping_stops_the_capture() {
        let (heard, on_frame) = listener();
        let devices = Devices::open(Mixer::new(), on_frame, Backend::Tone(440.0));
        eventually("frames", || lock(&heard).frames > 2);
        drop(devices);
        let frames = lock(&heard).frames;
        thread::sleep(Duration::from_millis(200));
        assert_eq!(lock(&heard).frames, frames);
        // Its threads are gone, and with them their hold on the listener.
        assert_eq!(Arc::strong_count(&heard), 1);
    }

    #[test]
    fn muted_capture_is_not_delivered() {
        let (heard, on_frame) = listener();
        let devices = Devices::open(Mixer::new(), on_frame, Backend::Tone(440.0));
        eventually("frames", || lock(&heard).frames > 2);
        devices.set_capture(false);
        // A frame that was on its way may still land.
        thread::sleep(Duration::from_millis(100));
        let frames = lock(&heard).frames;
        thread::sleep(Duration::from_millis(400));
        assert_eq!(lock(&heard).frames, frames);
        devices.set_capture(true);
        eventually("frames again", || lock(&heard).frames > frames + 2);
    }

    #[test]
    fn muted_from_the_start_nothing_is_delivered() {
        // `set_capture` right after `open` may lose to the first tick by
        // one frame, never by more.
        let (heard, on_frame) = listener();
        let devices = Devices::open(Mixer::new(), on_frame, Backend::Tone(440.0));
        devices.set_capture(false);
        thread::sleep(Duration::from_millis(300));
        assert!(lock(&heard).frames <= 1);
    }

    /// Pushes a voice into the mixer in real time until `done`.
    fn speak_until(mixer: &Mixer, what: &str, mut done: impl FnMut() -> bool) {
        let mut voice = Voice::new(440.0);
        let start = Instant::now();
        let mut pushed = 0u32;
        eventually(what, || {
            while TICK * pushed <= start.elapsed() {
                mixer.push(1, &voice.frame(), true);
                pushed += 1;
            }
            done()
        });
    }

    #[test]
    fn what_is_played_shows_in_the_output_level() {
        let mixer = Mixer::new();
        let (_, on_frame) = listener();
        let devices = Devices::open(mixer.clone(), on_frame, Backend::Tone(440.0));
        assert_eq!(devices.output_level(), 0.0);
        speak_until(&mixer, "a level", || devices.output_level() > 0.1);
        assert!(devices.output_level() <= 0.3, "{}", devices.output_level());
        // The mixer is drained: nothing piles up.
        assert!(mixer.queued_ms(1) <= 200);
        eventually("silence", || devices.output_level() == 0.0);
        assert_eq!(mixer.queued_ms(1), 0);

        // Deafened, nothing is played, and the queue drains all the same.
        mixer.set_silent(true);
        let start = Instant::now();
        speak_until(&mixer, "a second of speech", || {
            assert_eq!(devices.output_level(), 0.0);
            start.elapsed() > Duration::from_secs(1)
        });
        eventually("drained", || mixer.queued_ms(1) == 0);
    }

    #[test]
    fn null_captures_nothing_and_drains() {
        let mixer = Mixer::new();
        let (heard, on_frame) = listener();
        let devices = Devices::open(mixer.clone(), on_frame, Backend::Null);
        assert!(matches!(devices.input(), Status::Ok(_)));
        assert!(matches!(devices.output(), Status::Ok(_)));
        // The callback is let go of at once.
        assert_eq!(Arc::strong_count(&heard), 1);
        speak_until(&mixer, "a level", || devices.output_level() > 0.1);
        eventually("drained", || mixer.queued_ms(1) == 0);
        devices.set_capture(true);
        assert_eq!(lock(&heard).frames, 0);
    }

    #[test]
    fn a_tone_that_is_no_frequency_does_not_panic() {
        for hz in [f32::NAN, f32::INFINITY, -1.0, 0.0, 1e30] {
            let (heard, on_frame) = listener();
            let devices = Devices::open(Mixer::new(), on_frame, Backend::Tone(hz));
            eventually("frames", || lock(&heard).frames > 1);
            drop(devices);
            let heard = lock(&heard);
            assert!(heard.pcm.iter().all(|s| s.is_finite() && s.abs() <= 0.31));
        }
    }

    /// The tests that open the system's sound card, one at a time: one of
    /// them holds the card threads.
    static SYSTEM: Mutex<()> = Mutex::new(());

    // fix-09: R13-9, a sound card that does not answer holds one thread.
    #[test]
    fn a_sound_card_that_does_not_answer_holds_one_thread_not_one_a_call() {
        let _one = lock(&SYSTEM);
        HOLD_CARD.store(true, Ordering::SeqCst);
        let first = Devices::open_playback(Mixer::new(), Backend::System);
        let started = Instant::now();
        for _ in 0..10 {
            let devices = Devices::open_playback(Mixer::new(), Backend::System);
            assert_eq!(
                devices.output(),
                Status::Missing("the sound card does not answer".into())
            );
        }
        // Said at once, not after waiting for each.
        assert!(started.elapsed() < OPEN_WAIT, "{:?}", started.elapsed());
        assert!(OPENING.load(Ordering::SeqCst) <= 1);
        drop(first);
        HOLD_CARD.store(false, Ordering::SeqCst);
        eventually("the card thread to answer", || {
            OPENING.load(Ordering::SeqCst) == 0
        });
    }

    #[test]
    fn the_system_without_a_sound_card_works() {
        let _one = lock(&SYSTEM);
        let mixer = Mixer::new();
        let (heard, on_frame) = listener();
        let start = Instant::now();
        let devices = Devices::open(mixer.clone(), on_frame, Backend::System);
        assert!(start.elapsed() < OPEN_WAIT + Duration::from_secs(5));
        let (input, output) = (devices.input(), devices.output());
        println!("input: {input:?}\noutput: {output:?}");
        // On a machine with a sound card this test plays a short tone and
        // listens; what it holds to depends on what is there.
        if std::env::var_os("SCHATTER_AUDIO_EXPECT_NONE").is_some() {
            assert!(matches!(input, Status::Missing(_)), "{input:?}");
            assert!(matches!(output, Status::Missing(_)), "{output:?}");
        }
        devices.set_capture(false);
        devices.set_capture(true);
        // With or without a device, the mixer is drained and metered.
        speak_until(&mixer, "a level", || devices.output_level() > 0.05);
        eventually("drained", || mixer.queued_ms(1) == 0);
        eventually("silence", || devices.output_level() == 0.0);
        if matches!(input, Status::Missing(_)) {
            assert_eq!(lock(&heard).frames, 0);
        }
        assert_eq!(lock(&heard).wrong_size, 0);
        drop(devices);
        // Open and close again and again: nothing is left behind.
        for _ in 0..3 {
            let (_, on_frame) = listener();
            drop(Devices::open(Mixer::new(), on_frame, Backend::System));
        }
    }

    /// What a device of `rate` and `channels` would be given for `rounds`
    /// frames of a voice at 440 Hz; the first channel of it.
    fn played<T>(rate: u32, channels: usize, rounds: usize) -> (Vec<f32>, Vec<Vec<f32>>)
    where
        T: Sample + FromSample<f32>,
        f32: FromSample<T>,
    {
        let mixer = Mixer::new();
        let meter = Meter::new();
        let mut pull = OutputPull::new(mixer.clone(), rate);
        let mut voice = Voice::new(440.0);
        let mut data = vec![T::EQUILIBRIUM; rate as usize / 50 * channels];
        let mut first = Vec::new();
        let mut others = vec![Vec::new(); channels.saturating_sub(1)];
        for _ in 0..rounds {
            mixer.push(1, &voice.frame(), true);
            pull.fill(&mut data, channels, &meter);
            for frame in data.chunks(channels) {
                first.push(f32::from_sample(frame[0]));
                for (other, sample) in others.iter_mut().zip(&frame[1..]) {
                    other.push(f32::from_sample(*sample));
                }
            }
        }
        assert!(meter.level() > 0.1, "the meter saw it: {}", meter.level());
        assert!(mixer.queued_ms(1) <= 200);
        (first, others)
    }

    /// The purity of a tone of 440 Hz in sound of another rate: read as
    /// 48 kHz, it sits at another frequency.
    fn purity_at(pcm: &[f32], rate: u32) -> f32 {
        let tail = &pcm[pcm.len() / 2..];
        purity(tail, 440.0 * RATE as f32 / rate as f32)
    }

    #[test]
    fn output_is_made_to_fit_the_device() {
        // The mixer's own rate passes through untouched.
        let (first, others) = played::<f32>(48_000, 2, 100);
        assert!(purity_at(&first, 48_000) > 0.9);
        assert!(purity_at(&others[0], 48_000) > 0.9);
        assert!((0.15..0.28).contains(&rms(&first[first.len() / 2..])));

        for rate in [8_000, 16_000, 22_050, 44_100, 96_000, 192_000] {
            let (first, others) = played::<i16>(rate, 2, 100);
            let (p, loud) = (purity_at(&first, rate), rms(&first[first.len() / 2..]));
            assert!(p > 0.85, "{rate}: {p}");
            assert!((0.13..0.28).contains(&loud), "{rate}: {loud}");
            assert!(purity_at(&others[0], rate) > 0.85);
        }

        // Mono, and more channels than two.
        let (mono, _) = played::<f32>(44_100, 1, 100);
        assert!(purity_at(&mono, 44_100) > 0.85);
        let (first, others) = played::<u16>(44_100, 6, 100);
        assert!(purity_at(&first, 44_100) > 0.85);
        assert!(purity_at(&others[0], 44_100) > 0.85);
        for beyond in &others[1..] {
            assert!(beyond.iter().all(|s| s.abs() < 1e-4));
        }
        let (first, _) = played::<u8>(44_100, 2, 100);
        assert!(purity_at(&first, 44_100) > 0.8);
    }

    #[test]
    fn output_buffers_of_any_size_are_filled() {
        let mixer = Mixer::new();
        let meter = Meter::new();
        let mut pull = OutputPull::new(mixer, 44_100);
        pull.fill::<f32>(&mut [], 2, &meter);
        pull.fill(&mut [9.0f32; 1], 2, &meter);
        pull.fill(&mut [9.0f32; 7], 2, &meter);
        pull.fill(&mut [9.0f32; 7], 0, &meter);
        let mut data = [9.0f32; 1001];
        pull.fill(&mut data, 3, &meter);
        assert!(data.iter().all(|s| *s == 0.0));
    }

    /// What `on_frame` would get from a device of `rate` and `channels`
    /// that hears 440 Hz, handed over in buffers of `buffer` frames.
    fn captured(rate: u32, channels: usize, buffer: usize) -> Vec<Vec<f32>> {
        let (frames, got) = mpsc::sync_channel(1000);
        let mut push = CapturePush::new(frames, rate);
        let mut at = 0u64;
        while at < rate as u64 {
            let data: Vec<i16> = (0..buffer)
                .flat_map(|_| {
                    let t = at as f64 / rate as f64;
                    at += 1;
                    let sample = 0.3 * (std::f64::consts::TAU * 440.0 * t).sin();
                    // Only one channel sounds; the others are silent.
                    let mut frame = vec![0i16; channels];
                    frame[0] = (sample * 32767.0) as i16;
                    frame
                })
                .collect();
            push.push(&data, channels);
        }
        drop(push);
        got.iter().collect()
    }

    #[test]
    fn capture_is_made_to_fit_the_frame() {
        for (rate, channels, buffer) in [
            (48_000, 1, 480),
            (48_000, 2, 441),
            (44_100, 2, 512),
            (44_100, 1, 1),
            (16_000, 1, 160),
            (8_000, 1, 333),
            (96_000, 2, 4096),
            (192_000, 8, 1000),
        ] {
            let frames = captured(rate, channels, buffer);
            // A second of sound and what the last buffer held beyond it:
            // fifty frames, give or take one.
            let samples = (rate as usize).div_ceil(buffer) * buffer;
            let whole = samples * RATE as usize / rate as usize / FRAME;
            assert!(frames.len() >= 49);
            assert!(
                (whole - 1..=whole).contains(&frames.len()),
                "{rate}: {}",
                frames.len()
            );
            assert!(frames.iter().all(|frame| frame.len() == FRAME));
            let pcm: Vec<f32> = frames.concat();
            let p = purity(&pcm, 440.0);
            assert!(p > 0.97, "{rate}/{channels}: {p}");
            let loud = rms(&pcm) * channels as f32;
            assert!((0.19..0.22).contains(&loud), "{rate}/{channels}: {loud}");
        }
    }

    #[test]
    fn capture_nobody_takes_is_dropped() {
        let (frames, got) = mpsc::sync_channel(CAPTURE_QUEUE);
        let mut push = CapturePush::new(frames, 48_000);
        let mut tone = Tone::new(440.0);
        for _ in 0..1000 {
            push.push(&tone.frame(), 1);
        }
        assert_eq!(got.try_iter().count(), CAPTURE_QUEUE);
        // Nobody there at all.
        drop(got);
        push.push(&tone.frame(), 1);
        push.push(&[f32::NAN; 100], 1);
        push.push(&[0.0f32; 7], 2);
        push.push(&[0.0f32; 7], 0);
        push.push::<f32>(&[], 2);
    }

    #[test]
    fn capture_and_mute_do_not_glue_frames() {
        let (frames, got) = mpsc::sync_channel(10);
        let mut push = CapturePush::new(frames, 48_000);
        push.push(&[0.5f32; FRAME - 1], 1);
        push.reset();
        push.push(&[0.25f32; FRAME], 1);
        let frame: Vec<f32> = got.try_recv().unwrap();
        assert!(frame[1..].iter().all(|s| *s == 0.25));
    }

    #[test]
    fn the_meter_looks_back_200_ms() {
        let meter = Meter::new();
        let mut feed = MeterFeed::default();
        assert_eq!(meter.level(), 0.0);
        let mut tone = Tone::new(440.0);
        for _ in 0..METER_BLOCKS {
            let stereo: Vec<f32> = tone.frame().into_iter().flat_map(|s| [s, s]).collect();
            feed.feed(&meter, &stereo);
        }
        assert!((0.20..0.22).contains(&meter.level()), "{}", meter.level());
        for _ in 0..METER_BLOCKS / 2 {
            feed.feed(&meter, &[0.0; FRAME * 2]);
        }
        assert!((0.14..0.16).contains(&meter.level()), "{}", meter.level());
        for _ in 0..METER_BLOCKS / 2 {
            feed.feed(&meter, &[0.0; FRAME * 2]);
        }
        assert_eq!(meter.level(), 0.0);
        feed.feed(&meter, &[f32::NAN; FRAME * 2]);
        assert_eq!(meter.level(), 0.0);
        feed.feed(&meter, &[1e30; FRAME * 2]);
        assert!(meter.level() <= 1.0);
    }

    #[test]
    fn the_ticker_keeps_time() {
        let stop = AtomicBool::new(false);
        let mut ticker = Ticker::new();
        let start = Instant::now();
        // A slow tick is made up for by the next ones.
        assert!(ticker.wait(&stop));
        thread::sleep(TICK * 3);
        for _ in 0..9 {
            assert!(ticker.wait(&stop));
        }
        let took = start.elapsed();
        assert!(took >= TICK * 10, "{took:?}");
        stop.store(true, Ordering::Relaxed);
        assert!(!ticker.wait(&stop));
    }
}
