//! One game module in its box: wasmi with fuel and limits, the imports a
//! game gets and nothing else, every export called with a fresh measure of
//! fuel. Whatever the module returns or asks for is checked before it is
//! used; a module that breaks a rule, traps or runs out of fuel is dead
//! from then on, and says why.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use wasmi::{
    Caller, CompilationMode, Config, EnforcedLimits, Engine, Extern, ExternType, Instance, Linker,
    Memory, Module, Store, StoreLimits, StoreLimitsBuilder, TrapCode, TypedFunc, ValType,
};

use crate::blob::{self, Blob};
use crate::shapes::{self, Shape};
use crate::sound::Sound;

/// The ends on a game (`docs/design/games-proposal.md` §5.4).
pub mod ends {
    /// A module larger than this is not compiled.
    pub const MODULE: usize = 2 * 1024 * 1024;
    /// Memory, all of it: 256 pages.
    pub const MEMORY: usize = 16 * 1024 * 1024;
    /// Fuel for one call. wasmi spends about one unit per instruction;
    /// what that is in time depends on the instructions and the machine.
    /// Measured in a release build: 20 million of pool's code take about
    /// 8 ms (its dearest frame, 40 ms of a break, takes 6.4 million), 20
    /// million of a tight loop about 25 ms (some 70 ms in a debug build).
    /// `tests/pool.rs` (`what_a_shot_costs`) and `tests/hostile.rs` print
    /// it again. A call that needs more is stopped, and the game with it.
    ///
    /// "An instruction" is one of WebAssembly, not of the source: a loop
    /// written in WAT that looks at a byte, counts lines and characters
    /// and copies it (some 27 instructions) costs 32 units a byte, and
    /// `load` and that parse of a 64 kB blob 2.4 million in all (1.7 ms in
    /// a release build). Code from Rust spends far more on a byte than
    /// its source suggests: the notepad, as built, starts with a page of
    /// 16 000 bytes for 9.1 million units (some 570 a byte; 5.8 ms in a
    /// release build, 13 ms in a debug one), most of a call's 20 million
    /// but within it. So `game_start`, where an app loads, gets the same
    /// fuel as any call; an app whose reading of a full blob costs more
    /// than some 300 units a byte does not start, and says so.
    /// `tests/hostile.rs` (`what_loading_a_blob_costs`) prints these.
    pub const FUEL: u64 = 20_000_000;
    /// What a call of an import costs in fuel, before what it reads or
    /// writes. A call into the host does far more than an instruction:
    /// uncharged, a call of `send` with 4 kB took as long as some 150
    /// units of a tight loop, `log` some 80. These costs are several times
    /// that, so that no loop of imports outlasts a loop of instructions.
    pub const IMPORT: u64 = 1_000;
    /// And for each byte an import reads, writes or draws.
    pub const IMPORT_BYTE: u64 = 4;
    /// `random` asks the system besides: uncharged, a call took as long as
    /// some 700 units of a tight loop.
    pub const RANDOM_CALL: u64 = 5_000;
    pub const SHAPES: usize = 10_000;
    /// Bytes of shapes read in one frame.
    pub const SHAPE_BYTES: usize = 1024 * 1024;
    pub const MESSAGE: usize = 4096;
    /// Messages a game may send: so many at once, so many a second.
    pub const MESSAGES_BURST: u32 = 10;
    pub const MESSAGES_PER_SECOND: u32 = 10;
    pub const LOG: usize = 256;
    pub const LOGS_BURST: u32 = 5;
    pub const LOGS_PER_SECOND: u32 = 5;
    pub const FINISH: usize = 256;
    pub const RANDOM: usize = 256;
    /// Sounds a game may ask for: so many at once, so many a second. A
    /// break in pool asks for one or two a frame for a second or so.
    pub const SOUNDS_BURST: u32 = 16;
    pub const SOUNDS_PER_SECOND: u32 = 60;
    /// The view a game declares, either way.
    pub const VIEW: i32 = 4096;
    /// The blob an app may keep (`load`, `save`), at most.
    pub const BLOB: usize = 64 * 1024;
    /// Saves an app may make: so many at once, then one every so many
    /// seconds.
    pub const SAVES_BURST: u32 = 2;
    pub const SAVE_EVERY_SECONDS: u32 = 5;
}

/// The ends that can be set per game; tests set them other than the
/// window does.
#[derive(Clone, Copy, Debug)]
pub struct Ends {
    pub fuel: u64,
    pub messages_burst: u32,
    pub messages_per_second: u32,
    /// Log lines, which go by the clock: a test that plays faster than
    /// people do would otherwise lose some, and not the same in every game.
    pub logs_burst: u32,
    pub logs_per_second: u32,
    /// Sounds, which go by the clock too.
    pub sounds_burst: u32,
    pub sounds_per_second: u32,
}

impl Default for Ends {
    fn default() -> Self {
        Self {
            fuel: ends::FUEL,
            messages_burst: ends::MESSAGES_BURST,
            messages_per_second: ends::MESSAGES_PER_SECOND,
            logs_burst: ends::LOGS_BURST,
            logs_per_second: ends::LOGS_PER_SECOND,
            sounds_burst: ends::SOUNDS_BURST,
            sounds_per_second: ends::SOUNDS_PER_SECOND,
        }
    }
}

/// The version of the interface this host speaks.
pub const ABI: i32 = 1;

/// Input as the host hands it to a game: kinds, and keys as numbers. The
/// pointer's kinds come with `x` and `y` in the game's units; a key with
/// `key`, and the wheel with `key` as steps (a notch each, away from the
/// person positive) and no place.
pub mod input {
    pub const MOVE: i32 = 1;
    pub const DOWN: i32 = 2;
    pub const UP: i32 = 3;
    pub const KEY: i32 = 4;
    /// A key let go of, for a game that goes by how long one is held.
    pub const KEY_UP: i32 = 5;
    pub const WHEEL: i32 = 6;
    /// The window's language, said once at the start: `key` 0 for
    /// English, 1 for German. Every seat at one window is told.
    pub const LANGUAGE: i32 = 7;
    /// One character as the person's keyboard made it: `key` is a Unicode
    /// scalar value, never a control character. For an app that takes
    /// text; a game leaves it aside.
    pub const TEXT: i32 = 8;
    pub const BACKSPACE: i32 = 8;
    pub const TAB: i32 = 9;
    pub const DELETE: i32 = 127;
    pub const ENTER: i32 = 13;
    pub const ESCAPE: i32 = 27;
    pub const SPACE: i32 = 32;
    pub const LEFT: i32 = 37;
    pub const UP_KEY: i32 = 38;
    pub const RIGHT: i32 = 39;
    pub const DOWN_KEY: i32 = 40;
}

/// Bits of what `game_frame` answers.
pub const FRAME_AGAIN: i32 = 1;
pub const FRAME_YOUR_TURN: i32 = 2;
/// The game simulated less than its clock asked: it may be called again
/// at once.
pub const FRAME_BEHIND: i32 = 4;

/// A token bucket on wall time: only the host's limits use it, never the
/// game's state.
#[derive(Debug)]
struct Bucket {
    tokens: f64,
    burst: f64,
    rate: f64,
    at: Instant,
}

impl Bucket {
    fn new(burst: u32, rate: u32) -> Self {
        Self {
            tokens: f64::from(burst),
            burst: f64::from(burst),
            rate: f64::from(rate),
            at: Instant::now(),
        }
    }

    /// `burst` at once, then one every `seconds`.
    fn every(burst: u32, seconds: u32) -> Self {
        Self {
            tokens: f64::from(burst),
            burst: f64::from(burst),
            rate: 1.0 / f64::from(seconds.max(1)),
            at: Instant::now(),
        }
    }

    fn take(&mut self) -> bool {
        let now = Instant::now();
        let gained = now.duration_since(self.at).as_secs_f64() * self.rate;
        self.tokens = (self.tokens + gained).min(self.burst);
        self.at = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// What the imports collect while a call runs.
struct State {
    limits: StoreLimits,
    drawing: bool,
    shapes: Vec<Shape>,
    shape_bytes: usize,
    drew: bool,
    outbox: Vec<Vec<u8>>,
    sends: Bucket,
    logs: Vec<String>,
    log_rate: Bucket,
    sounds: Vec<Sound>,
    sound_rate: Bucket,
    finished: Option<String>,
    /// Where this instance keeps its blob, and whether it may write it;
    /// `None` keeps nothing (`load` and `save` answer 0).
    blob: Option<Blob>,
    save_rate: Bucket,
    /// The rule the module broke inside an import, if it broke one.
    fault: Option<String>,
    /// Set when the game is closed: the call ends at its next import, and
    /// no other is made.
    halt: Option<Arc<AtomicBool>>,
}

impl State {
    fn halted(&self) -> bool {
        self.halt
            .as_ref()
            .is_some_and(|h| h.load(Ordering::Relaxed))
    }
}

/// What came out of one call.
#[derive(Debug, Default)]
pub struct Output {
    /// The new frame, when the call drew one.
    pub shapes: Option<Vec<Shape>>,
    /// Messages for the table, each at most [`ends::MESSAGE`] bytes.
    pub messages: Vec<Vec<u8>>,
    pub logs: Vec<String>,
    /// Sounds to be heard, at most [`ends::SOUNDS_BURST`] a call.
    pub sounds: Vec<Sound>,
    pub finished: Option<String>,
    /// What `game_frame` answered.
    pub flags: i32,
    pub fuel: u64,
}

struct Exports {
    memory: Memory,
    start: TypedFunc<(i32, i32), ()>,
    inbox: TypedFunc<(), i32>,
    message: TypedFunc<(i32, i32), ()>,
    input: TypedFunc<(i32, i32, i32, i32), ()>,
    frame: TypedFunc<i64, i32>,
}

/// A running game.
pub struct Game {
    store: Store<State>,
    exports: Exports,
    view: (i32, i32),
    dead: Option<String>,
    fuel: u64,
    /// The most fuel any one call took.
    pub most_fuel: u64,
}

fn config() -> Config {
    let mut config = Config::default();
    config
        .consume_fuel(true)
        // Translated before anything runs; the lazy modes are documented
        // as not deterministic.
        .compilation_mode(CompilationMode::Eager)
        .enforced_limits(EnforcedLimits::strict())
        // A game computes in integers: no floats, so no NaN bits that
        // differ between engines; nothing else beyond the core of 1.0
        // and what Rust emits for it. (SIMD, memory64 and threads are
        // not even compiled into this wasmi: its `simd` and `memory64`
        // features are off, and it has no threads.)
        .floats(false)
        .wasm_multi_memory(false)
        .wasm_tail_call(false)
        .wasm_custom_page_sizes(false)
        .wasm_wide_arithmetic(false)
        .allow_start_fn(false)
        .ignore_custom_sections(true)
        .set_max_recursion_depth(4096);
    config
}

/// The imports a game may have: module `schatter`, these names, these types.
const IMPORTS: [(&str, &[ValType], &[ValType]); 8] = [
    ("draw", &[ValType::I32, ValType::I32], &[]),
    ("send", &[ValType::I32, ValType::I32], &[ValType::I32]),
    ("log", &[ValType::I32, ValType::I32], &[]),
    ("finish", &[ValType::I32, ValType::I32], &[]),
    ("random", &[ValType::I32, ValType::I32], &[]),
    ("sound", &[ValType::I32, ValType::I32], &[]),
    ("load", &[ValType::I32, ValType::I32], &[ValType::I32]),
    ("save", &[ValType::I32, ValType::I32], &[ValType::I32]),
];

/// Copies `len` bytes at `ptr` out of the caller's memory, at most `max`.
fn read(caller: &Caller<'_, State>, ptr: i32, len: i32, max: usize) -> Result<Vec<u8>, String> {
    let memory = caller
        .get_export("memory")
        .and_then(Extern::into_memory)
        .ok_or("it has no memory")?;
    let (Ok(ptr), Ok(len)) = (usize::try_from(ptr), usize::try_from(len)) else {
        return Err("it pointed outside its memory".into());
    };
    if len > max {
        return Err(format!(
            "it handed over {len} bytes where {max} is the most"
        ));
    }
    let data = memory.data(caller);
    let end = ptr
        .checked_add(len)
        .ok_or("it pointed outside its memory")?;
    data.get(ptr..end)
        .map(<[u8]>::to_vec)
        .ok_or_else(|| "it pointed outside its memory".into())
}

/// Ends the call: the module broke a rule.
fn fault(caller: &mut Caller<'_, State>, why: String) -> wasmi::Error {
    let state = caller.data_mut();
    if state.fault.is_none() {
        state.fault = Some(why.clone());
    }
    wasmi::Error::new(why)
}

/// Takes `units` of fuel for the work of an import, before it is done.
/// What does not have them left is out of fuel, as if it had spent them
/// in instructions; a game that was closed meanwhile ends here too.
fn charge(caller: &mut Caller<'_, State>, units: u64) -> Result<(), wasmi::Error> {
    if caller.data().halted() {
        return Err(TrapCode::OutOfFuel.into());
    }
    let left = caller.get_fuel().unwrap_or(0);
    let Some(rest) = left.checked_sub(units) else {
        let _ = caller.set_fuel(0);
        return Err(TrapCode::OutOfFuel.into());
    };
    caller.set_fuel(rest)
}

/// What an import that handles `len` bytes (as the module says, at most
/// `max`) costs.
fn cost(len: i32, max: usize) -> u64 {
    let bytes = u64::try_from(len).unwrap_or(0).min(max as u64);
    ends::IMPORT + bytes * ends::IMPORT_BYTE
}

fn linker(engine: &Engine) -> Result<Linker<State>, wasmi::Error> {
    let mut linker = Linker::new(engine);
    linker.func_wrap(
        "schatter",
        "draw",
        |mut caller: Caller<'_, State>, ptr: i32, len: i32| -> Result<(), wasmi::Error> {
            charge(&mut caller, cost(len, ends::SHAPE_BYTES))?;
            if !caller.data().drawing {
                return Ok(());
            }
            let room = ends::SHAPE_BYTES.saturating_sub(caller.data().shape_bytes);
            let bytes = match read(&caller, ptr, len, room) {
                Ok(bytes) => bytes,
                Err(why) => return Err(fault(&mut caller, format!("drew wrongly: {why}"))),
            };
            let state = caller.data_mut();
            state.shape_bytes += bytes.len();
            state.drew = true;
            let room = ends::SHAPES.saturating_sub(state.shapes.len());
            if let Err(bad) = shapes::read(&bytes, &mut state.shapes, room) {
                return Err(fault(&mut caller, format!("drew wrongly: {bad}")));
            }
            Ok(())
        },
    )?;
    linker.func_wrap(
        "schatter",
        "send",
        |mut caller: Caller<'_, State>, ptr: i32, len: i32| -> Result<i32, wasmi::Error> {
            charge(&mut caller, cost(len, ends::MESSAGE))?;
            let bytes = match read(&caller, ptr, len, ends::MESSAGE) {
                Ok(bytes) => bytes,
                Err(why) => return Err(fault(&mut caller, format!("sent wrongly: {why}"))),
            };
            let state = caller.data_mut();
            if bytes.is_empty() || !state.sends.take() {
                return Ok(0);
            }
            state.outbox.push(bytes);
            Ok(1)
        },
    )?;
    linker.func_wrap(
        "schatter",
        "log",
        |mut caller: Caller<'_, State>, ptr: i32, len: i32| -> Result<(), wasmi::Error> {
            charge(&mut caller, cost(len, ends::LOG))?;
            let bytes = match read(&caller, ptr, len, ends::LOG) {
                Ok(bytes) => bytes,
                Err(why) => return Err(fault(&mut caller, format!("logged wrongly: {why}"))),
            };
            let state = caller.data_mut();
            if state.log_rate.take() {
                state.logs.push(printable(&bytes));
            }
            Ok(())
        },
    )?;
    linker.func_wrap(
        "schatter",
        "sound",
        |mut caller: Caller<'_, State>, kind: i32, volume: i32| -> Result<(), wasmi::Error> {
            charge(&mut caller, ends::IMPORT)?;
            // A kind there is not, or no volume, is nothing to hear; a
            // later host may have more kinds, so it is not a fault.
            let state = caller.data_mut();
            if let Some(sound) = Sound::asked(kind, volume)
                && state.sound_rate.take()
            {
                state.sounds.push(sound);
            }
            Ok(())
        },
    )?;
    linker.func_wrap(
        "schatter",
        "finish",
        |mut caller: Caller<'_, State>, ptr: i32, len: i32| -> Result<(), wasmi::Error> {
            charge(&mut caller, cost(len, ends::FINISH))?;
            let bytes = match read(&caller, ptr, len, ends::FINISH) {
                Ok(bytes) => bytes,
                Err(why) => return Err(fault(&mut caller, format!("ended wrongly: {why}"))),
            };
            let state = caller.data_mut();
            // The first word is the one that counts.
            state.finished.get_or_insert_with(|| printable(&bytes));
            Ok(())
        },
    )?;
    linker.func_wrap(
        "schatter",
        "random",
        |mut caller: Caller<'_, State>, ptr: i32, len: i32| -> Result<(), wasmi::Error> {
            charge(&mut caller, ends::RANDOM_CALL + cost(len, ends::RANDOM))?;
            let (Ok(at), Ok(n)) = (usize::try_from(ptr), usize::try_from(len)) else {
                return Err(fault(&mut caller, "asked for randomness wrongly".into()));
            };
            if n > ends::RANDOM {
                return Err(fault(&mut caller, "asked for too much randomness".into()));
            }
            let mut buf = vec![0u8; n];
            if getrandom::fill(&mut buf).is_err() {
                return Err(fault(&mut caller, "this machine has no randomness".into()));
            }
            let Some(memory) = caller.get_export("memory").and_then(Extern::into_memory) else {
                return Err(fault(&mut caller, "it has no memory".into()));
            };
            if memory.write(&mut caller, at, &buf).is_err() {
                return Err(fault(&mut caller, "it pointed outside its memory".into()));
            }
            Ok(())
        },
    )?;
    linker.func_wrap(
        "schatter",
        "load",
        |mut caller: Caller<'_, State>, ptr: i32, cap: i32| -> Result<i32, wasmi::Error> {
            // Paid for by what it may read, not by the room it gives: the
            // file is read whole before its length is known, so `load(0,
            // 0)` reads up to 64 kB too.
            charge(&mut caller, cost(i32::MAX, ends::BLOB))?;
            // Where it may be written is checked whatever is saved, so a
            // module's mistake shows the same with a blob and without:
            // `cap` bytes at `ptr`, as far as a blob can be long.
            let (Ok(at), Ok(cap)) = (usize::try_from(ptr), usize::try_from(cap)) else {
                return Err(fault(
                    &mut caller,
                    "loaded wrongly: it pointed outside its memory".into(),
                ));
            };
            let Some(memory) = caller.get_export("memory").and_then(Extern::into_memory) else {
                return Err(fault(
                    &mut caller,
                    "loaded wrongly: it has no memory".into(),
                ));
            };
            let room = cap.min(ends::BLOB);
            let inside = at
                .checked_add(room)
                .is_some_and(|end| end <= memory.data_size(&caller));
            if !inside {
                return Err(fault(
                    &mut caller,
                    "loaded wrongly: it pointed outside its memory".into(),
                ));
            }
            let Some(path) = caller.data().blob.as_ref().map(|b| b.path.clone()) else {
                return Ok(0);
            };
            let Some(bytes) = blob::read(&path) else {
                return Ok(0);
            };
            if bytes.len() > cap {
                return Ok(-1);
            }
            if memory.write(&mut caller, at, &bytes).is_err() {
                return Err(fault(
                    &mut caller,
                    "loaded wrongly: it pointed outside its memory".into(),
                ));
            }
            // At most `ends::BLOB`, so it fits.
            Ok(i32::try_from(bytes.len()).unwrap_or(0))
        },
    )?;
    linker.func_wrap(
        "schatter",
        "save",
        |mut caller: Caller<'_, State>, ptr: i32, len: i32| -> Result<i32, wasmi::Error> {
            charge(&mut caller, cost(len, ends::BLOB))?;
            let bytes = match read(&caller, ptr, len, ends::BLOB) {
                Ok(bytes) => bytes,
                Err(why) => return Err(fault(&mut caller, format!("saved wrongly: {why}"))),
            };
            let state = caller.data_mut();
            let Some(path) = state
                .blob
                .as_ref()
                .filter(|b| b.save)
                .map(|b| b.path.clone())
            else {
                return Ok(0);
            };
            if !state.save_rate.take() {
                return Ok(0);
            }
            Ok(i32::from(blob::write(&path, &bytes)))
        },
    )?;
    Ok(linker)
}

/// Whether `key` is a character that may be typed: a Unicode scalar
/// value, not a control character.
fn typed(key: i32) -> bool {
    u32::try_from(key)
        .ok()
        .and_then(char::from_u32)
        .is_some_and(|c| !c.is_control())
}

/// Why a game whose thread was told to stop is dead.
const CLOSED: &str = "The game was closed.";

/// A line of text from a game, for showing: no control characters.
fn printable(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

fn describe(error: &wasmi::Error, state: &State) -> String {
    if let Some(fault) = &state.fault {
        return format!("The game was stopped: it {fault}.");
    }
    match error.as_trap_code() {
        Some(wasmi::TrapCode::OutOfFuel) => {
            "The game was stopped: it worked too long without answering.".into()
        }
        Some(wasmi::TrapCode::StackOverflow) => "The game was stopped: it went too deep.".into(),
        Some(code) => format!("The game was stopped: it failed ({code})."),
        None => "The game was stopped: it failed.".into(),
    }
}

impl Game {
    /// Checks and compiles a module, and starts it: `seats` players, this
    /// client at seat `me` (or watching, with `None`).
    pub fn start(wasm: &[u8], seats: u32, me: Option<u32>) -> Result<Game, String> {
        Self::start_with(wasm, seats, me, Ends::default())
    }

    /// [`Game::start`] with other ends.
    pub fn start_with(
        wasm: &[u8],
        seats: u32,
        me: Option<u32>,
        ends: Ends,
    ) -> Result<Game, String> {
        Self::start_kept(wasm, seats, me, ends, None)
    }

    /// [`Game::start_with`] for an app that may keep a blob (`load`,
    /// `save`) where `blob` says. Without one, both answer 0.
    pub fn start_kept(
        wasm: &[u8],
        seats: u32,
        me: Option<u32>,
        ends: Ends,
        blob: Option<Blob>,
    ) -> Result<Game, String> {
        if wasm.len() > ends::MODULE {
            return Err("The game is too large.".into());
        }
        let engine = Engine::new(&config());
        let module =
            Module::new(&engine, wasm).map_err(|e| format!("The game cannot be run: {e}."))?;
        check_imports(&module)?;
        let state = State {
            limits: StoreLimitsBuilder::new()
                .memory_size(ends::MEMORY)
                .memories(1)
                .tables(1)
                .table_elements(10_000)
                .instances(1)
                .build(),
            drawing: false,
            shapes: Vec::new(),
            shape_bytes: 0,
            drew: false,
            outbox: Vec::new(),
            sends: Bucket::new(ends.messages_burst, ends.messages_per_second),
            logs: Vec::new(),
            log_rate: Bucket::new(ends.logs_burst, ends.logs_per_second),
            sounds: Vec::new(),
            sound_rate: Bucket::new(ends.sounds_burst, ends.sounds_per_second),
            finished: None,
            blob,
            save_rate: Bucket::every(ends::SAVES_BURST, ends::SAVE_EVERY_SECONDS),
            fault: None,
            halt: None,
        };
        let mut store = Store::new(&engine, state);
        store.limiter(|state| &mut state.limits);
        store
            .set_fuel(ends.fuel)
            .map_err(|_| "The game cannot be run.".to_owned())?;
        let linker = linker(&engine).map_err(|e| format!("The game cannot be run: {e}."))?;
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .map_err(|e| format!("The game cannot be run: {e}."))?;
        let exports = exports(&store, &instance)?;
        let mut game = Game {
            store,
            exports,
            view: (1, 1),
            dead: None,
            fuel: ends.fuel,
            most_fuel: 0,
        };
        let abi = game.call_abi(&instance)?;
        if abi != ABI {
            return Err(format!(
                "The game needs another version of Schatter (interface {abi})."
            ));
        }
        let view = game.call_view(&instance)?;
        let (w, h) = (view >> 16, view & 0xffff);
        if !(1..=ends::VIEW).contains(&w) || !(1..=ends::VIEW).contains(&h) {
            return Err("The game asked for a view that cannot be drawn.".into());
        }
        game.view = (w, h);
        let seats = i32::try_from(seats.min(16)).unwrap_or(0);
        let me = me.and_then(|m| i32::try_from(m).ok()).unwrap_or(-1);
        let start = game.exports.start;
        let out = game.call(|store| start.call(store, (seats, me)).map(|()| 0));
        if let Some(dead) = &game.dead {
            return Err(dead.clone());
        }
        drop(out);
        Ok(game)
    }

    fn call_abi(&mut self, instance: &Instance) -> Result<i32, String> {
        let f = instance
            .get_typed_func::<(), i32>(&self.store, "game_abi")
            .map_err(|_| "This is not a Schatter game.".to_owned())?;
        self.store.set_fuel(10_000).map_err(|e| e.to_string())?;
        f.call(&mut self.store, ())
            .map_err(|e| describe(&e, self.store.data()))
    }

    fn call_view(&mut self, instance: &Instance) -> Result<i32, String> {
        let f = instance
            .get_typed_func::<(), i32>(&self.store, "game_view")
            .map_err(|_| "This is not a Schatter game.".to_owned())?;
        self.store.set_fuel(10_000).map_err(|e| e.to_string())?;
        f.call(&mut self.store, ())
            .map_err(|e| describe(&e, self.store.data()))
    }

    /// The game's view, width and height in its units.
    pub fn view(&self) -> (i32, i32) {
        self.view
    }

    /// Ends the game when `halt` is set: a call that runs then ends at
    /// its next import (one that never calls one at the end of its fuel),
    /// and no other is made. For a thread whose game was closed.
    pub fn halt_on(&mut self, halt: Arc<AtomicBool>) {
        self.store.data_mut().halt = Some(halt);
    }

    /// Why the game stopped, if it did.
    pub fn dead(&self) -> Option<&str> {
        self.dead.as_deref()
    }

    /// Runs one export with a fresh measure of fuel, and takes what the
    /// imports collected.
    fn call(&mut self, f: impl FnOnce(&mut Store<State>) -> Result<i32, wasmi::Error>) -> Output {
        let mut out = Output::default();
        if self.store.data().halted() && self.dead.is_none() {
            self.dead = Some(CLOSED.into());
        }
        if self.dead.is_some() {
            return out;
        }
        if self.store.set_fuel(self.fuel).is_err() {
            self.dead = Some("The game was stopped: it could not be measured.".into());
            return out;
        }
        let result = f(&mut self.store);
        let left = self.store.get_fuel().unwrap_or(0);
        out.fuel = self.fuel.saturating_sub(left);
        self.most_fuel = self.most_fuel.max(out.fuel);
        let state = self.store.data_mut();
        match result {
            Ok(flags) => out.flags = flags,
            Err(_) if state.halted() => self.dead = Some(CLOSED.into()),
            Err(e) => self.dead = Some(describe(&e, state)),
        }
        if state.drawing && state.drew && self.dead.is_none() {
            out.shapes = Some(std::mem::take(&mut state.shapes));
        }
        state.drawing = false;
        state.drew = false;
        state.shapes.clear();
        state.shape_bytes = 0;
        if self.dead.is_none() {
            out.messages = std::mem::take(&mut state.outbox);
            out.logs = std::mem::take(&mut state.logs);
            out.sounds = std::mem::take(&mut state.sounds);
            out.finished = state.finished.take();
        } else {
            state.outbox.clear();
            state.logs.clear();
            state.sounds.clear();
        }
        out
    }

    /// Time passes: `now_ms` is for animation only.
    pub fn frame(&mut self, now_ms: i64) -> Output {
        self.store.data_mut().drawing = true;
        let frame = self.exports.frame;
        self.call(|store| frame.call(store, now_ms))
    }

    /// Input for the game. A typed character ([`input::TEXT`]) whose `key`
    /// is not a Unicode scalar value, or is a control character, is
    /// dropped before the module sees it.
    pub fn input(&mut self, kind: i32, x: i32, y: i32, key: i32) -> Output {
        if kind == input::TEXT && !typed(key) {
            return Output::default();
        }
        let input = self.exports.input;
        self.call(|store| input.call(store, (kind, x, y, key)).map(|()| 0))
    }

    /// A message from `seat`, already checked: signed, numbered, in the
    /// table's order.
    pub fn message(&mut self, seat: u32, bytes: &[u8]) -> Output {
        if self.dead.is_some() {
            return Output::default();
        }
        if bytes.len() > ends::MESSAGE {
            return Output::default();
        }
        // Where the game wants it: anywhere in its memory with room.
        let inbox = self.exports.inbox;
        let _ = self.store.set_fuel(10_000);
        let at = match inbox.call(&mut self.store, ()) {
            Ok(at) => at,
            Err(e) => {
                self.dead = Some(describe(&e, self.store.data()));
                return Output::default();
            }
        };
        let memory = self.exports.memory;
        let fits = usize::try_from(at)
            .ok()
            .and_then(|at| at.checked_add(ends::MESSAGE).map(|end| (at, end)))
            .filter(|(_, end)| *end <= memory.data_size(&self.store));
        let Some((at, _)) = fits else {
            self.dead = Some(
                "The game was stopped: it named a place for messages outside its memory.".into(),
            );
            return Output::default();
        };
        if memory.write(&mut self.store, at, bytes).is_err() {
            self.dead = Some("The game was stopped: its memory could not be written.".into());
            return Output::default();
        }
        let message = self.exports.message;
        let (seat, len) = (i32::try_from(seat).unwrap_or(i32::MAX), bytes.len() as i32);
        self.call(|store| message.call(store, (seat, len)).map(|()| 0))
    }
}

fn check_imports(module: &Module) -> Result<(), String> {
    for import in module.imports() {
        let (m, name) = (import.module(), import.name());
        let fits = m == "schatter"
            && match import.ty() {
                ExternType::Func(ty) => IMPORTS
                    .iter()
                    .any(|(n, p, r)| *n == name && ty.params() == *p && ty.results() == *r),
                _ => false,
            };
        if !fits {
            let shown: String = format!("{m}.{name}").chars().take(64).collect();
            return Err(format!(
                "The game cannot be run: it asks for {} which no game gets.",
                printable(shown.as_bytes())
            ));
        }
    }
    Ok(())
}

fn exports(store: &Store<State>, instance: &Instance) -> Result<Exports, String> {
    let missing = |what: &str| format!("This is not a Schatter game: it has no {what}.");
    Ok(Exports {
        memory: instance
            .get_memory(store, "memory")
            .ok_or_else(|| missing("memory"))?,
        start: instance
            .get_typed_func(store, "game_start")
            .map_err(|_| missing("game_start"))?,
        inbox: instance
            .get_typed_func(store, "game_inbox")
            .map_err(|_| missing("game_inbox"))?,
        message: instance
            .get_typed_func(store, "game_message")
            .map_err(|_| missing("game_message"))?,
        input: instance
            .get_typed_func(store, "game_input")
            .map_err(|_| missing("game_input"))?,
        frame: instance
            .get_typed_func(store, "game_frame")
            .map_err(|_| missing("game_frame"))?,
    })
}
