//! The game thread, and the seam to the table.
//!
//! A game runs on a thread of its own: the window hands it input and is
//! handed the newest picture and a few events; it never waits for the
//! game. What a game sends is sealed (`seal.rs`) and given to a [`Link`];
//! what arrives from the table comes in through an [`Inlet`] and is
//! checked before the game sees it. A link is all that differs between
//! playing at one window and playing over a server: today [`Loopback`]
//! (every client in this process), later the relay of
//! `docs/design/games-proposal.md` §4.4, which only has to implement
//! [`Link::send`] with `table_send` and pass `table_data` to
//! [`Inlet::deliver`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use schatter_core::Identity;
use sha2::{Digest, Sha256};

use crate::blob::Blob;
use crate::runtime::{FRAME_AGAIN, FRAME_BEHIND, FRAME_YOUR_TURN, Game, Output};
use crate::seal::{self, Checker, Context, MAX_SEALED, Refused};
use crate::shapes::Shape;
use crate::sound::Sound;

/// Commands and messages waiting for the game thread, at most.
pub const QUEUE: usize = 256;
/// Events waiting for the window, at most; more are dropped, except the
/// end of the game (see [`Ending`]).
pub const EVENTS: usize = 64;
/// The thread's own pace, while the window does not ask for frames.
const FRAME: Duration = Duration::from_millis(16);
/// Frames the window asks for are at least this far apart: 240 a second
/// at most.
const ASKED_FRAME: Duration = Duration::from_millis(4);
/// The window asks for a frame each time it draws; while it did within
/// this long, the thread does not frame on its own. A window that is not
/// drawn stops asking, and the table goes on at the thread's pace.
const WINDOW_QUIET: Duration = Duration::from_millis(100);
/// Calls of a game's frame in one go, at most, while it says it is behind
/// its clock.
const CATCH_UP: usize = 8;
/// Seats at a table, at most.
pub const MAX_SEATS: usize = 16;

/// Where sealed messages go: to everyone at the table, this client
/// included, in the table's one order.
pub trait Link: Send + 'static {
    /// `from` is the identity that signed `sealed`. A relay leaves it out:
    /// the server knows who sends.
    fn send(&mut self, from: &str, sealed: Vec<u8>);
}

/// Hands what arrives from the table to a game thread. Cheap to clone;
/// never blocks.
#[derive(Clone)]
pub struct Inlet(SyncSender<Cmd>);

impl Inlet {
    /// Whether the game thread is gone.
    pub fn closed(&self) -> bool {
        matches!(
            self.0.try_send(Cmd::Input(Input {
                kind: 0,
                x: 0,
                y: 0,
                key: 0
            })),
            Err(TrySendError::Disconnected(_))
        )
    }

    /// `from` as the relay says. False when the message was not taken (too
    /// long, or the game's queue is full or gone): a full queue shows up
    /// later as a gap in the sender's numbers, and the game stops.
    pub fn deliver(&self, from: &str, sealed: Vec<u8>) -> bool {
        if sealed.len() > MAX_SEALED || from.len() > 128 {
            return false;
        }
        self.0
            .try_send(Cmd::Arrived {
                from: from.to_owned(),
                sealed,
            })
            .is_ok()
    }
}

/// Input from the window, in the game's units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Input {
    pub kind: i32,
    pub x: i32,
    pub y: i32,
    pub key: i32,
}

pub enum Cmd {
    Input(Input),
    Arrived {
        from: String,
        sealed: Vec<u8>,
    },
    /// The window is about to draw: a picture for now, if a game has one.
    Frame,
}

/// What the window draws.
#[derive(Debug)]
pub struct Picture {
    pub view: (i32, i32),
    pub shapes: Arc<Vec<Shape>>,
    /// Whose game this is drawn from, and whether it waits for them.
    pub seat: Option<u32>,
    pub your_turn: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Log {
        seat: Option<u32>,
        text: String,
    },
    /// The game says it is over, with a line to show.
    Finished(String),
    /// The game was stopped: it broke a rule, or the table did.
    Stopped(String),
    /// Something that arrived was not given to the game.
    Refused(String),
    /// A sound to be heard. At one window both seats' games compute the
    /// same table, and only the first is heard: not the one shown, which
    /// changes as a shot ends, and the two may end it a frame apart.
    Sound(Sound),
}

/// One table: the module, where it is played, who sits where, and which
/// seats this client plays (one over a server; two at one window; none
/// for someone who watches).
pub struct Setup {
    pub wasm: Arc<[u8]>,
    pub server: String,
    pub table: String,
    /// Identity keys (hex), in seat order.
    pub seats: Vec<String>,
    pub locals: Vec<(u32, Identity)>,
    /// The file an app may keep its blob in (`load`, `save`), or `None`
    /// for a module that keeps nothing: a built-in game, a watcher, a
    /// test. `docs/design/apps-proposal.md` §4.1.
    ///
    /// Only the instance of the first seat in `locals` may save; the others
    /// at one window load the same file and are refused a save (0), so
    /// that two instances in one thread never write one file. Someone who
    /// watches (no `locals`) gets no blob at all: `load` and `save` answer
    /// 0.
    pub blob: Option<std::path::PathBuf>,
}

/// The window's end of a running game.
pub struct GameHandle {
    inlet: Inlet,
    newest: Arc<Mutex<Option<Arc<Picture>>>>,
    events: Receiver<Event>,
    ending: Ending,
    stop: Arc<AtomicBool>,
}

/// How a game ended, kept aside from the other events: a crowd of
/// refusals or log lines that fills their queue must not take away the
/// line that says the game is over, or the window would show a game that
/// no longer moves and not say why. A game finishes once and stops once,
/// so this holds two at most.
#[derive(Clone, Default)]
struct Ending(Arc<Mutex<Vec<Event>>>);

impl Ending {
    fn keep(&self, event: Event) {
        if let Ok(mut ends) = self.0.lock()
            && ends.len() < 2
        {
            ends.push(event);
        }
    }

    fn take(&self) -> Vec<Event> {
        self.0
            .lock()
            .map(|mut ends| std::mem::take(&mut *ends))
            .unwrap_or_default()
    }
}

impl GameHandle {
    /// Starts the game thread. `link` is made with the thread's inlet, for
    /// links that bring messages back to it.
    pub fn spawn(setup: Setup, link: impl FnOnce(Inlet) -> Box<dyn Link>) -> GameHandle {
        let (tx, rx) = sync_channel(QUEUE);
        let (events_tx, events) = sync_channel(EVENTS);
        let inlet = Inlet(tx);
        let link = link(inlet.clone());
        let newest = Arc::new(Mutex::new(None));
        let ending = Ending::default();
        let stop = Arc::new(AtomicBool::new(false));
        let thread = Thread {
            setup,
            link,
            rx,
            events: events_tx,
            ending: ending.clone(),
            newest: newest.clone(),
            stop: stop.clone(),
        };
        let spawned = std::thread::Builder::new()
            .name("game".into())
            .spawn(move || thread.run());
        let handle = GameHandle {
            inlet,
            newest,
            events,
            ending,
            stop,
        };
        if spawned.is_err() {
            // The receiver went with the closure: the window sees a game
            // that never draws, and says so from its own checks.
            log::warn!("no thread for the game");
        }
        handle
    }

    pub fn inlet(&self) -> Inlet {
        self.inlet.clone()
    }

    /// Hands input to the game; dropped when its queue is full.
    pub fn input(&self, input: Input) {
        let _ = self.inlet.0.try_send(Cmd::Input(input));
    }

    /// The window is about to draw. A game that moves then draws a picture
    /// for this moment, so that every picture the window shows is as far
    /// on as the window is, and balls move evenly. Dropped when the queue
    /// is full; without it the game keeps its own pace.
    pub fn frame(&self) {
        let _ = self.inlet.0.try_send(Cmd::Frame);
    }

    pub fn newest(&self) -> Option<Arc<Picture>> {
        self.newest.lock().ok().and_then(|p| p.clone())
    }

    /// What happened since the last look: what fitted in the queue, then
    /// how the game ended, if it has.
    pub fn events(&self) -> Vec<Event> {
        let mut events: Vec<Event> = self.events.try_iter().collect();
        events.append(&mut self.ending.take());
        events
    }

    /// Whether the thread is still there.
    pub fn running(&self) -> bool {
        !self.inlet.closed()
    }
}

impl Drop for GameHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Plays a game at one window: `seats` seats (1 to 16), each with an
/// identity made for this game only, all on this thread, wired together by
/// a loopback. One seat is an app for one person, alone
/// (`docs/design/apps-proposal.md` §4.4); the games say which counts they
/// take, and are never asked for fewer.
pub fn hot_seat(wasm: Arc<[u8]>, seats: usize) -> Result<GameHandle, String> {
    let mut locals = Vec::new();
    for seat in 0..seats.clamp(1, MAX_SEATS) {
        let identity =
            Identity::generate(&format!("Player {}", seat + 1)).map_err(|e| e.to_string())?;
        locals.push((seat as u32, identity));
    }
    let first = locals.first().map_or("", |(_, i)| i.id());
    let table = hex::encode(Sha256::digest(first.as_bytes()))[..24].to_owned();
    let setup = Setup {
        blob: None,
        wasm,
        server: "hot-seat".into(),
        table,
        seats: locals.iter().map(|(_, i)| i.id().to_owned()).collect(),
        locals,
    };
    let hub = Loopback::new();
    let handle = GameHandle::spawn(setup, |_| Box::new(hub.link()));
    hub.attach(handle.inlet());
    Ok(handle)
}

/// Every client of a table in this process: what one sends, all get, in
/// the order the sends took the lock.
#[derive(Clone, Default)]
pub struct Loopback {
    inlets: Arc<Mutex<Vec<Inlet>>>,
}

impl Loopback {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn link(&self) -> LoopbackLink {
        LoopbackLink { hub: self.clone() }
    }

    pub fn attach(&self, inlet: Inlet) {
        if let Ok(mut inlets) = self.inlets.lock() {
            inlets.push(inlet);
        }
    }
}

pub struct LoopbackLink {
    hub: Loopback,
}

impl Link for LoopbackLink {
    fn send(&mut self, from: &str, sealed: Vec<u8>) {
        if let Ok(inlets) = self.hub.inlets.lock() {
            for inlet in inlets.iter() {
                inlet.deliver(from, sealed.clone());
            }
        }
    }
}

struct Seat {
    seat: Option<u32>,
    identity: Option<Identity>,
    game: Game,
    sent: u64,
    flags: i32,
    shapes: Option<Arc<Vec<Shape>>>,
    dirty: bool,
}

struct Thread {
    setup: Setup,
    link: Box<dyn Link>,
    rx: Receiver<Cmd>,
    events: SyncSender<Event>,
    ending: Ending,
    newest: Arc<Mutex<Option<Arc<Picture>>>>,
    stop: Arc<AtomicBool>,
}

impl Thread {
    fn event(&self, event: Event) {
        match event {
            Event::Finished(_) | Event::Stopped(_) => self.ending.keep(event),
            _ => {
                let _ = self.events.try_send(event);
            }
        }
    }

    fn run(mut self) {
        let seats = self.setup.seats.len();
        if seats == 0 || seats > MAX_SEATS || self.setup.locals.len() > seats {
            self.event(Event::Stopped("The game was not started: no seats.".into()));
            return;
        }
        let context = Context {
            server: self.setup.server.clone(),
            table: self.setup.table.clone(),
            module: hex::encode(Sha256::digest(&self.setup.wasm)),
        };
        let mut checker = Checker::new(context.clone(), self.setup.seats.clone());
        let mut players = Vec::new();
        let locals = std::mem::take(&mut self.setup.locals);
        let starts: Vec<(Option<u32>, Option<Identity>)> = if locals.is_empty() {
            vec![(None, None)]
        } else {
            locals
                .into_iter()
                .map(|(s, i)| (Some(s), Some(i)))
                .collect()
        };
        for (at, (seat, identity)) in starts.into_iter().enumerate() {
            // The blob is a person's: a seat of theirs loads it, only the
            // first saves it, and someone who watches has none.
            let blob = match (&self.setup.blob, seat) {
                (Some(path), Some(_)) => Some(Blob {
                    path: path.clone(),
                    save: at == 0,
                }),
                _ => None,
            };
            match Game::start_kept(
                &self.setup.wasm,
                seats as u32,
                seat,
                crate::runtime::Ends::default(),
                blob,
            ) {
                Ok(mut game) => players.push(Seat {
                    // Closed, the game ends inside the call it is in, if
                    // that calls the host, and is called no more: the
                    // thread does not outlive the window's game by more
                    // than a call.
                    game: {
                        game.halt_on(self.stop.clone());
                        game
                    },
                    seat,
                    identity,
                    sent: 0,
                    flags: 0,
                    shapes: None,
                    dirty: true,
                }),
                Err(why) => {
                    self.event(Event::Stopped(why));
                    return;
                }
            }
        }
        let started = Instant::now();
        let mut shown = 0usize;
        let mut last_frame = Instant::now() - FRAME;
        // When the window last asked for a frame, and whether it has since
        // the last one.
        let mut asked_at: Option<Instant> = None;
        let mut asked = false;
        let mut finished = false;
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return;
            }
            let busy = players
                .iter()
                .any(|p| p.dirty || p.flags & FRAME_AGAIN != 0);
            let since_asked = asked_at
                .map(|at| at.elapsed())
                .filter(|t| *t < WINDOW_QUIET);
            let wait = match (busy, since_asked) {
                (false, _) => Duration::from_millis(250),
                // The window's next frame is the game's; should it not
                // come, the thread goes on by itself.
                (true, Some(since)) if !asked => WINDOW_QUIET - since,
                (true, Some(_)) => ASKED_FRAME.saturating_sub(last_frame.elapsed()),
                (true, None) => FRAME.saturating_sub(last_frame.elapsed()),
            };
            let mut cmds = Vec::new();
            match self.rx.recv_timeout(wait) {
                Ok(cmd) => cmds.push(cmd),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            cmds.extend(self.rx.try_iter().take(QUEUE));
            let mut stopped: Option<String> = None;
            for cmd in cmds {
                if self.stop.load(Ordering::Relaxed) {
                    return;
                }
                match cmd {
                    Cmd::Frame => {
                        asked = true;
                        asked_at = Some(Instant::now());
                    }
                    Cmd::Input(input) if input.kind == 0 => {}
                    Cmd::Input(input) if input.kind == crate::input::LANGUAGE => {
                        // Every seat at this window reads the same language.
                        for (at, p) in players.iter_mut().enumerate() {
                            let out = p.game.input(input.kind, 0, 0, input.key);
                            p.dirty = true;
                            self.took(p, out, &context, &mut finished, at == 0);
                        }
                    }
                    Cmd::Input(input) => {
                        // At one window, input goes to the seat whose turn
                        // it is; otherwise to the one shown.
                        let to = players
                            .iter()
                            .position(|p| p.flags & FRAME_YOUR_TURN != 0)
                            .unwrap_or(shown);
                        if let Some(p) = players.get_mut(to) {
                            let out = p.game.input(input.kind, input.x, input.y, input.key);
                            p.dirty = true;
                            self.took(p, out, &context, &mut finished, to == 0);
                        }
                    }
                    Cmd::Arrived { from, sealed } => match checker.open(&from, &sealed) {
                        Ok((seat, data)) => {
                            for (at, p) in players.iter_mut().enumerate() {
                                let out = p.game.message(seat, data);
                                p.dirty = true;
                                self.took(p, out, &context, &mut finished, at == 0);
                            }
                        }
                        Err(gap @ Refused::Gap { .. }) => {
                            stopped = Some(format!("The game was stopped: {gap}."));
                        }
                        Err(other) => self.event(Event::Refused(other.to_string())),
                    },
                }
            }
            let led = asked_at.is_some_and(|at| at.elapsed() < WINDOW_QUIET);
            let due = if led {
                asked && last_frame.elapsed() >= ASKED_FRAME
            } else {
                last_frame.elapsed() >= FRAME
            };
            if due {
                asked = false;
                last_frame = Instant::now();
                let now_ms = started.elapsed().as_millis() as i64;
                for (at, p) in players.iter_mut().enumerate() {
                    if p.dirty || p.flags & FRAME_AGAIN != 0 {
                        p.dirty = false;
                        // A game behind its clock is called again at
                        // once, a few times: each call has its own fuel.
                        for _ in 0..CATCH_UP {
                            let out = p.game.frame(now_ms);
                            p.flags = out.flags;
                            let behind = out.flags & FRAME_BEHIND != 0;
                            self.took(p, out, &context, &mut finished, at == 0);
                            if !behind || p.game.dead().is_some() {
                                break;
                            }
                        }
                    }
                }
                if let Some(at) = players.iter().position(|p| p.flags & FRAME_YOUR_TURN != 0) {
                    shown = at;
                }
                if let Some(p) = players.get(shown)
                    && let Some(shapes) = &p.shapes
                {
                    let picture = Picture {
                        view: p.game.view(),
                        shapes: shapes.clone(),
                        seat: p.seat,
                        your_turn: p.flags & FRAME_YOUR_TURN != 0,
                    };
                    if let Ok(mut newest) = self.newest.lock() {
                        *newest = Some(Arc::new(picture));
                    }
                }
            }
            if self.stop.load(Ordering::Relaxed) {
                return;
            }
            if let Some(dead) = players.iter().find_map(|p| p.game.dead()) {
                stopped.get_or_insert_with(|| dead.to_owned());
            }
            if let Some(why) = stopped {
                self.event(Event::Stopped(why));
                return;
            }
        }
    }

    fn took(
        &mut self,
        p: &mut Seat,
        out: Output,
        context: &Context,
        finished: &mut bool,
        heard: bool,
    ) {
        if p.game.dead().is_some() {
            p.flags = 0;
        }
        if let Some(shapes) = out.shapes {
            p.shapes = Some(Arc::new(shapes));
        }
        for text in out.logs {
            self.event(Event::Log { seat: p.seat, text });
        }
        if heard {
            for sound in out.sounds {
                self.event(Event::Sound(sound));
            }
        }
        if let Some(text) = out.finished
            && !*finished
        {
            *finished = true;
            self.event(Event::Finished(text));
        }
        let Some(identity) = &p.identity else { return };
        for message in out.messages {
            p.sent = p.sent.saturating_add(1);
            let sealed = seal::seal(context, identity, p.sent, &message);
            self.link.send(identity.id(), sealed);
        }
    }
}
